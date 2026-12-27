//! Moteur privilégié.
//!
//! Le trafic sortant de l'hôte arrive dans une carte virtuelle. Pour chaque
//! nouvelle connexion, `gate` retrouve l'application et applique la politique ;
//! `proxy` rouvre ensuite la connexion depuis une socket liée à l'interface
//! retenue. Quand le moteur s'arrête, la carte et ses routes disparaissent.

mod egress;
mod gate;
mod packet;
mod proxy;
mod resolver;
mod routes;
mod state;

use std::{path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::mpsc,
    time::{Instant, timeout},
};

use crate::{
    ipc::{FromEngine, Session, ToEngine, line},
    netif::{self, TUN_V4, TUN_V6},
};
use state::Shared;

const MTU: u16 = 1500;
/// Minimum recommandé par la RFC 5382. Par défaut la pile couperait au bout de
/// 60 s les connexions calmes mais vivantes (SSH, WebSocket...).
const TCP_IDLE: Duration = Duration::from_secs(2 * 3600 + 4 * 60);
const TICK: Duration = Duration::from_secs(1);

pub fn run(session: &Path) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let result = runtime.block_on(serve(session));
    // Ne pas attendre les tâches bloquantes : la carte doit disparaître aussitôt.
    runtime.shutdown_background();
    result
}

async fn serve(session: &Path) -> Result<()> {
    let shared = Arc::new(Shared::default());
    let (failed_tx, mut failed) = mpsc::unbounded_channel::<anyhow::Error>();
    let started = Instant::now();
    let mut running = false;

    let watcher = shared.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            watcher.refresh_host().await;
        }
    });

    loop {
        // Si l'interface plante, les règles restent en vigueur et on la guette.
        match connect(session).await {
            Ok(link) => {
                if control(link, &shared, &failed_tx, &mut failed, &mut running).await? {
                    return Ok(());
                }
            }
            Err(e) if !running && started.elapsed() > Duration::from_secs(20) => return Err(e),
            Err(_) => {}
        }
        if let Ok(e) = failed.try_recv() {
            return Err(e);
        }
        tokio::time::sleep(TICK).await;
    }
}

async fn connect(path: &Path) -> Result<BufReader<TcpStream>> {
    let session = Session::read(path)?;
    let attempt = async {
        let mut link = BufReader::new(TcpStream::connect(("127.0.0.1", session.port)).await?);
        link.write_all(&line(&FromEngine::Hello { token: session.engine_token })).await?;
        let mut reply = String::new();
        link.read_line(&mut reply).await?;
        match serde_json::from_str(&reply)? {
            ToEngine::Hello { token } if token == session.gui_token => Ok(link),
            _ => bail!("interface non reconnue"),
        }
    };
    timeout(Duration::from_secs(3), attempt).await.context("interface muette")?
}

/// Sert l'interface jusqu'à sa déconnexion. `true` : arrêt demandé.
async fn control(
    link: BufReader<TcpStream>,
    shared: &Arc<Shared>,
    failed_tx: &mpsc::UnboundedSender<anyhow::Error>,
    failed: &mut mpsc::UnboundedReceiver<anyhow::Error>,
    running: &mut bool,
) -> Result<bool> {
    let (reader, mut writer) = tokio::io::split(link);
    let mut lines = BufReader::new(reader).lines();
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            received = lines.next_line() => {
                let Ok(Some(text)) = received else { return Ok(false) };
                match serde_json::from_str(&text) {
                    Ok(ToEngine::Config(config)) => {
                        shared.set_config(config);
                        if !*running {
                            if let Err(e) = start(shared, failed_tx.clone()).await {
                                let _ = writer.write_all(&line(&FromEngine::Fatal(format!("{e:#}")))).await;
                                return Err(e);
                            }
                            *running = true;
                        }
                    }
                    Ok(ToEngine::Shutdown) => return Ok(true),
                    Ok(ToEngine::Hello { .. }) | Err(_) => {}
                }
            }
            _ = tick.tick(), if *running => {
                if writer.write_all(&line(&FromEngine::Status(shared.status()))).await.is_err() {
                    return Ok(false);
                }
            }
            Some(e) = failed.recv() => {
                let _ = writer.write_all(&line(&FromEngine::Fatal(format!("{e:#}")))).await;
                return Err(e);
            }
        }
    }
}

async fn start(shared: &Arc<Shared>, failed: mpsc::UnboundedSender<anyhow::Error>) -> Result<()> {
    if netif::tun_exists() {
        bail!("un moteur NetPick est déjà actif");
    }
    // L'état de l'hôte doit être connu avant de détourner le premier paquet.
    shared.refresh_host().await;

    let builder = || {
        let builder = tun_rs::DeviceBuilder::new().ipv4(TUN_V4, 30u8, None).mtu(MTU);
        #[cfg(windows)]
        let builder = builder.name("NetPick").description("NetPick");
        builder
    };
    let device = match builder().ipv6(TUN_V6, 126u8).build_async() {
        Ok(device) => device,
        // IPv6 peut être désactivé sur l'hôte.
        Err(_) => builder().build_async().context("création de la carte virtuelle impossible")?,
    };
    let device = Arc::new(device);
    let tun = routes::Tun { name: device.name()?, index: device.if_index()? };

    let (to_device, mut from_stack) = mpsc::unbounded_channel::<Vec<u8>>();

    let writer = device.clone();
    tokio::spawn(async move {
        while let Some(packet) = from_stack.recv().await {
            // Un paquet perdu ici sera retransmis comme sur un vrai réseau.
            let _ = writer.send(&packet).await;
        }
    });
    relay(gate::Device { device, buf: vec![0; 65536] }, to_device, shared, failed)?;

    let route_tun = tun.clone();
    tokio::task::spawn_blocking(move || routes::capture(&route_tun))
        .await?
        .context("installation des routes impossible")?;
    shared.set_tun(tun);
    Ok(())
}

/// Branche la lecture de la carte sur le filtre, la pile IP et le relais. Les
/// paquets de retour sont envoyés à `to_device`.
fn relay(
    source: impl gate::PacketSource,
    to_device: mpsc::UnboundedSender<Vec<u8>>,
    shared: &Arc<Shared>,
    failed: mpsc::UnboundedSender<anyhow::Error>,
) -> Result<()> {
    let (to_stack, from_gate) = mpsc::channel::<Vec<u8>>(1024);
    let mut config = ipstack::IpStackConfig::default();
    config.mtu(MTU)?.udp_timeout(proxy::UDP_IDLE);
    let mut tcp = ipstack::TcpConfig::default();
    tcp.timeout = TCP_IDLE;
    tcp.options = Some(vec![ipstack::TcpOptions::MaximumSegmentSize(MTU - 60)]);
    config.with_tcp_config(tcp);
    let stack = ipstack::IpStack::new(config, gate::StackPort::new(from_gate, to_device.clone()));

    let (gate_shared, gate_failed) = (shared.clone(), failed.clone());
    tokio::spawn(async move {
        let _ = gate_failed.send(gate::pump(source, gate_shared, to_stack, to_device).await);
    });
    let stack_shared = shared.clone();
    tokio::spawn(async move {
        let _ = failed.send(proxy::accept(stack, stack_shared).await);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;

    use etherparse::{PacketBuilder, SlicedPacket, TcpHeaderSlice, TransportSlice};
    use tokio::io::AsyncReadExt;

    use super::*;
    use crate::{
        model::{AppRule, Config, Kind},
        netif::{Host, Iface},
    };

    impl gate::PacketSource for mpsc::UnboundedReceiver<Vec<u8>> {
        async fn next(&mut self) -> io::Result<Vec<u8>> {
            self.recv().await.ok_or(io::ErrorKind::BrokenPipe.into())
        }
    }

    const CLIENT: ([u8; 4], u16) = ([198, 18, 77, 1], 50_000);

    /// Moteur dont la seule interface de sortie est la boucle locale.
    struct Bench {
        shared: Arc<Shared>,
        to_engine: mpsc::UnboundedSender<Vec<u8>>,
        from_engine: mpsc::UnboundedReceiver<Vec<u8>>,
        _failed: mpsc::UnboundedReceiver<anyhow::Error>,
    }

    impl Bench {
        fn new(config: Config) -> Self {
            let index = netdev::get_interfaces().into_iter().find(|i| i.is_loopback()).unwrap().index;
            let loopback = Iface {
                key: "lo".into(),
                index,
                label: "lo".into(),
                kind: Kind::Other,
                online: true,
                ipv4: vec![[127, 0, 0, 1].into()],
                ipv6: vec![],
                v6_internet: false,
                rx_bytes: 0,
                tx_bytes: 0,
            };
            let shared = Arc::new(Shared::default());
            shared.set_host(Host { ifaces: vec![loopback], system_default: Some("lo".into()) });
            shared.set_config(config);
            let (to_engine, source) = mpsc::unbounded_channel();
            let (to_device, from_engine) = mpsc::unbounded_channel();
            let (failed, _failed) = mpsc::unbounded_channel();
            relay(source, to_device, &shared, failed).unwrap();
            Self { shared, to_engine, from_engine, _failed }
        }

        fn syn(&self, port: u16) {
            let mut packet = Vec::new();
            client(port, 1000).syn().write(&mut packet, &[]).unwrap();
            self.to_engine.send(packet).unwrap();
        }

        /// Prochain segment reçu par l'application : en-tête et contenu.
        async fn segment<R>(&mut self, read: impl Fn(&TcpHeaderSlice, &[u8]) -> Option<R>) -> R {
            loop {
                let packet = timeout(Duration::from_secs(5), self.from_engine.recv()).await.unwrap().unwrap();
                let Some(TransportSlice::Tcp(tcp)) = SlicedPacket::from_ip(&packet).unwrap().transport else {
                    continue;
                };
                let header = TcpHeaderSlice::from_slice(tcp.slice()).unwrap();
                if let Some(result) = read(&header, tcp.payload()) {
                    return result;
                }
            }
        }
    }

    fn client(port: u16, seq: u32) -> etherparse::PacketBuilderStep<etherparse::TcpHeader> {
        PacketBuilder::ipv4(CLIENT.0, [127, 0, 0, 1], 64).tcp(CLIENT.1, port, seq, 64_000)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_crosses_the_engine_and_is_counted() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut peer, _) = server.accept().await.unwrap();
            let mut request = [0u8; 4];
            peer.read_exact(&mut request).await.unwrap();
            assert_eq!(&request, b"ping");
            peer.write_all(b"pong!").await.unwrap();
            // Garder la connexion ouverte pendant la lecture des compteurs.
            tokio::time::sleep(Duration::from_secs(10)).await;
        });

        let mut bench = Bench::new(Config::default());
        bench.syn(port);
        let server_seq = bench.segment(|tcp, _| (tcp.syn() && tcp.ack()).then(|| tcp.sequence_number())).await;
        for payload in [&b""[..], b"ping"] {
            let mut packet = Vec::new();
            client(port, 1001).ack(server_seq + 1).write(&mut packet, payload).unwrap();
            bench.to_engine.send(packet).unwrap();
        }
        let answer = bench.segment(|_, data| (!data.is_empty()).then(|| data.to_vec())).await;
        assert_eq!(answer, b"pong!");

        let status = bench.shared.status();
        let link = &status.apps[0].links[0];
        assert_eq!((link.iface.as_str(), link.tx, link.rx, link.flows), ("lo", 4, 5, 1));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unidentified_connection_is_reset_when_a_kill_switch_exists() {
        let protected = AppRule { interfaces: vec!["vpn".into()], kill_switch: true, ..Default::default() };
        let mut bench = Bench::new(Config { rules: [("/A.app".into(), protected)].into(), ..Default::default() });
        bench.syn(9);
        assert!(bench.segment(|tcp, _| Some(tcp.rst())).await);
        assert_eq!(bench.shared.status().apps[0].blocked, 1);
    }
}
