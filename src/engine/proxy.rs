//! Relaie chaque connexion admise par l'interface retenue.

use std::{
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{Arc, atomic::Ordering::Relaxed},
    task::{Context, Poll},
    time::Duration,
};

use ipstack::{IpNumber, IpStack, IpStackStream, IpStackTcpStream, IpStackUdpStream, IpStackUnknownTransport};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf},
    net::TcpStream,
    sync::Semaphore,
    time::timeout,
};

use super::{
    egress,
    gate::Admission,
    packet::FlowKey,
    state::{Counter, Flow, Shared},
};
use crate::policy::Verdict;

pub const UDP_IDLE: Duration = Duration::from_secs(60);
/// Au-delà, on essaie l'interface suivante si la politique en autorise une.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub async fn accept(mut stack: IpStack, shared: Arc<Shared>) -> anyhow::Error {
    let pings = Arc::new(Semaphore::new(32));
    loop {
        match stack.accept().await {
            Ok(IpStackStream::Tcp(stream)) => {
                tokio::spawn(relay_tcp(stream, shared.clone()));
            }
            Ok(IpStackStream::Udp(stream)) => {
                tokio::spawn(relay_udp(stream, shared.clone()));
            }
            Ok(IpStackStream::UnknownTransport(packet)) => {
                if let Ok(permit) = pings.clone().try_acquire_owned() {
                    let shared = shared.clone();
                    tokio::spawn(async move {
                        relay_ping(packet, shared).await;
                        drop(permit);
                    });
                }
            }
            Ok(IpStackStream::UnknownNetwork(_)) => {}
            Err(e) => return anyhow::Error::new(e).context("la pile réseau s'est arrêtée"),
        }
    }
}

/// Libère l'autorisation quand la connexion se termine, quelle qu'en soit la cause.
struct Ticket {
    shared: Arc<Shared>,
    key: FlowKey,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.shared.gates.close(&self.key);
    }
}

fn redeem(shared: &Arc<Shared>, tcp: bool, src: SocketAddr, dst: SocketAddr) -> Option<(Ticket, Admission)> {
    let key = FlowKey { tcp, src, dst };
    // Sans autorisation (paquet d'une connexion antérieure au moteur), on ferme.
    let admission = shared.gates.admission(&key)?;
    Some((Ticket { shared: shared.clone(), key }, admission))
}

async fn relay_tcp(mut app_side: IpStackTcpStream, shared: Arc<Shared>) {
    let dst = app_side.peer_addr();
    let Some((_ticket, admission)) = redeem(&shared, true, app_side.local_addr(), dst) else { return };
    let mut connected = None;
    for exit in &admission.exits {
        if let Ok(Ok(stream)) = timeout(CONNECT_TIMEOUT, egress::tcp(dst, exit.index)).await {
            connected = Some((stream, exit));
            break;
        }
    }
    let Some((stream, exit)) = connected else { return };
    let flow = shared.open(admission.app, dst.is_ipv6(), exit);
    let mut net_side = Counted { stream, counter: flow.counter.clone() };
    tokio::select! {
        _ = tokio::io::copy_bidirectional_with_sizes(&mut app_side, &mut net_side, 32 * 1024, 32 * 1024) => {}
        _ = flow.cancel.notified() => {}
    }
    let _ = timeout(Duration::from_secs(2), app_side.shutdown()).await;
}

async fn relay_udp(mut app_side: IpStackUdpStream, shared: Arc<Shared>) {
    let dst = app_side.peer_addr();
    let Some((_ticket, admission)) = redeem(&shared, false, app_side.local_addr(), dst) else { return };
    // UDP ne signale pas l'échec : on retient la première sortie qui s'ouvre.
    let mut opened = None;
    for exit in &admission.exits {
        if let Ok(socket) = egress::udp(dst, exit.index).await {
            opened = Some((socket, exit));
            break;
        }
    }
    let Some((socket, exit)) = opened else { return };
    let flow: Flow = shared.open(admission.app, dst.is_ipv6(), exit);
    let (mut up, mut down) = (vec![0u8; 65536], vec![0u8; 65536]);
    loop {
        tokio::select! {
            read = app_side.read(&mut up) => match read {
                Ok(n) if n > 0 => {
                    if socket.send(&up[..n]).await.is_ok() {
                        flow.counter.tx.fetch_add(n as u64, Relaxed);
                    }
                }
                _ => break,
            },
            received = socket.recv(&mut down) => match received {
                Ok(n) => {
                    flow.counter.rx.fetch_add(n as u64, Relaxed);
                    if app_side.write_all(&down[..n]).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            },
            _ = flow.cancel.notified() => break,
            _ = tokio::time::sleep(UDP_IDLE) => break,
        }
    }
}

/// Un ping ne porte pas de port : impossible de savoir quelle application
/// l'envoie, il suit donc la politique par défaut.
async fn relay_ping(packet: IpStackUnknownTransport, shared: Arc<Shared>) {
    const ECHO_REQUEST: u8 = 8;
    let dst = packet.dst_addr();
    let request = packet.payload().to_vec();
    if dst.is_ipv6() || packet.ip_protocol() != IpNumber::ICMP || request.len() < 8 || request[0] != ECHO_REQUEST {
        return;
    }
    let Verdict::Use(exits) = shared.decide(None, dst) else { return };
    let index = exits[0].index;
    let reply = tokio::task::spawn_blocking(move || egress::ping(SocketAddr::new(dst, 0), index, &request)).await;
    if let Ok(Ok(reply)) = reply {
        let _ = packet.send(reply);
    }
}

/// Compte les octets échangés côté réseau.
struct Counted {
    stream: TcpStream,
    counter: Arc<Counter>,
}

impl AsyncRead for Counted {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.counter.rx.fetch_add((buf.filled().len() - before) as u64, Relaxed);
        polled
    }
}

impl AsyncWrite for Counted {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = polled {
            self.counter.tx.fetch_add(n as u64, Relaxed);
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
