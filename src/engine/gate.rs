//! Reads the virtual adapter and only lets allowed connections into the IP stack,
//! before the app even believes they are established.

use std::{
    collections::HashMap,
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::mpsc,
};

use super::{
    packet::{self, FlowKey, Opening},
    state::Shared,
};
use crate::{
    apps::App,
    i18n::texts,
    policy::{Exit, Verdict},
};

/// UDP packets held while the app is being identified.
const MAX_WAITING: usize = 32;
/// How long a UDP refusal lasts, so as not to examine every datagram again.
const REFUSAL_TTL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Admission {
    pub app: Option<App>,
    pub exits: Vec<Exit>,
}

enum Gate {
    Waiting(Vec<Vec<u8>>),
    Open(Admission),
    Refused(Instant),
}

#[derive(Default)]
pub struct Gates(Mutex<HashMap<FlowKey, Gate>>);

impl Gates {
    pub fn admission(&self, key: &FlowKey) -> Option<Admission> {
        match self.0.lock().unwrap().get(key) {
            Some(Gate::Open(admission)) => Some(admission.clone()),
            _ => None,
        }
    }

    pub fn close(&self, key: &FlowKey) {
        let mut gates = self.0.lock().unwrap();
        // A new connection may have reused the same ports in the meantime.
        if matches!(gates.get(key), Some(Gate::Open(_))) {
            gates.remove(key);
        }
    }
}

/// Where packets come from: the virtual adapter, or a channel in the tests.
pub trait PacketSource: Send + 'static {
    fn next(&mut self) -> impl Future<Output = io::Result<Vec<u8>>> + Send;
}

pub struct Device {
    pub device: Arc<tun_rs::AsyncDevice>,
    pub buf: Vec<u8>,
}

impl PacketSource for Device {
    async fn next(&mut self) -> io::Result<Vec<u8>> {
        let n = self.device.recv(&mut self.buf).await?;
        Ok(self.buf[..n].to_vec())
    }
}

pub async fn pump(
    mut source: impl PacketSource,
    shared: Arc<Shared>,
    to_stack: mpsc::Sender<Vec<u8>>,
    to_device: mpsc::UnboundedSender<Vec<u8>>,
) -> anyhow::Error {
    let mut swept = Instant::now();
    loop {
        let packet = match source.next().await {
            Ok(packet) => packet,
            Err(e) => return anyhow::Error::new(e).context(texts().adapter_lost),
        };

        if swept.elapsed() > REFUSAL_TTL {
            swept = Instant::now();
            shared.gates.0.lock().unwrap().retain(|_, g| !matches!(g, Gate::Refused(at) if at.elapsed() > REFUSAL_TTL));
        }

        let Some(open) = packet::opening(&packet) else {
            if to_stack.send(packet).await.is_err() {
                return anyhow::anyhow!(texts().stack_stopped);
            }
            continue;
        };
        let forward = {
            let mut gates = shared.gates.0.lock().unwrap();
            match gates.get_mut(&open.key) {
                Some(Gate::Waiting(waiting)) => {
                    if open.syn.is_none() && waiting.len() < MAX_WAITING {
                        waiting.push(packet);
                    }
                    continue;
                }
                Some(Gate::Refused(at)) if at.elapsed() < REFUSAL_TTL => continue,
                // Datagram of an exchange already let in.
                Some(Gate::Open(_)) if open.syn.is_none() => Some(packet),
                _ => {
                    gates.insert(open.key, Gate::Waiting(vec![packet]));
                    None
                }
            }
        };
        match forward {
            Some(packet) => {
                if to_stack.send(packet).await.is_err() {
                    return anyhow::anyhow!(texts().stack_stopped);
                }
            }
            None => {
                tokio::spawn(admit(shared.clone(), open, to_stack.clone(), to_device.clone()));
            }
        }
    }
}

async fn admit(
    shared: Arc<Shared>,
    open: Opening,
    to_stack: mpsc::Sender<Vec<u8>>,
    to_device: mpsc::UnboundedSender<Vec<u8>>,
) {
    let key = open.key;
    let app = shared.resolver.lookup(&key).await;
    let verdict = if app.is_none() && !shared.allows_unidentified() {
        Verdict::Block
    } else {
        shared.decide(app.as_ref(), key.dst.ip())
    };
    if verdict == Verdict::Block {
        shared.count_block(app.as_ref());
    }
    let waiting = {
        let mut gates = shared.gates.0.lock().unwrap();
        let next = match verdict {
            Verdict::Use(exits) => Some(Gate::Open(Admission { app, exits })),
            // A TCP refusal is immediate and complete: nothing to remember.
            Verdict::Block | Verdict::Refuse => open.syn.is_none().then(|| Gate::Refused(Instant::now())),
        };
        let admitted = matches!(next, Some(Gate::Open(_)));
        let previous = match next {
            Some(gate) => gates.insert(key, gate),
            None => gates.remove(&key),
        };
        match previous {
            Some(Gate::Waiting(waiting)) if admitted => waiting,
            _ => Vec::new(),
        }
    };
    if let (Some(syn), true) = (open.syn, waiting.is_empty()) {
        if let Some(reset) = packet::refusal(&key, syn) {
            let _ = to_device.send(reset);
        }
        return;
    }
    for packet in waiting {
        if to_stack.send(packet).await.is_err() {
            return;
        }
    }
}

/// Presents our channels to the IP stack as an adapter: a read or a write matches
/// a whole packet.
pub struct StackPort {
    rx: mpsc::Receiver<Vec<u8>>,
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl StackPort {
    pub fn new(rx: mpsc::Receiver<Vec<u8>>, tx: mpsc::UnboundedSender<Vec<u8>>) -> Self {
        Self { rx, tx }
    }
}

impl AsyncRead for StackPort {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.rx.poll_recv(cx).map(|packet| {
            if let Some(packet) = packet {
                let n = packet.len().min(buf.remaining());
                buf.put_slice(&packet[..n]);
            }
            Ok(())
        })
    }
}

impl AsyncWrite for StackPort {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, packet: &[u8]) -> Poll<io::Result<usize>> {
        let sent = self.tx.send(packet.to_vec());
        Poll::Ready(sent.map(|()| packet.len()).map_err(|_| io::ErrorKind::BrokenPipe.into()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
