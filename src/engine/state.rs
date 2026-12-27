//! État partagé du moteur : politique, hôte, connexions et compteurs.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    net::IpAddr,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::Instant,
};

use tokio::sync::Notify;

use super::{gate::Gates, resolver::Resolver, routes};
use crate::{
    apps::App,
    ipc::{AppUsage, LinkUsage, Status},
    model::{AppId, Config, IfaceKey, Spread},
    netif::{self, Host},
    policy::{Net, Verdict},
};

#[derive(Default)]
struct Policy {
    config: Config,
    host: Host,
}

#[derive(Default)]
pub struct Counter {
    pub rx: AtomicU64,
    pub tx: AtomicU64,
    flows: AtomicUsize,
}

struct Usage {
    counter: Arc<Counter>,
    last: (u64, u64),
}

#[derive(Default)]
struct AppStats {
    name: String,
    links: HashMap<IfaceKey, Usage>,
    blocked: u64,
}

struct Active {
    app: Option<App>,
    v6: bool,
    index: u32,
    degraded: bool,
    cancel: Arc<Notify>,
}

#[derive(Default)]
pub struct Shared {
    policy: RwLock<Policy>,
    pub resolver: Resolver,
    pub gates: Gates,
    rotation: AtomicUsize,
    next_id: AtomicU64,
    active: Mutex<HashMap<u64, Active>>,
    stats: Mutex<Stats>,
    tun: Mutex<Option<routes::Tun>>,
}

#[derive(Default)]
struct Stats {
    apps: HashMap<AppId, AppStats>,
    sampled: Option<Instant>,
}

/// Connexion en cours ; se retire des registres quand elle est abandonnée.
pub struct Flow {
    shared: Arc<Shared>,
    id: u64,
    pub counter: Arc<Counter>,
    pub cancel: Arc<Notify>,
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.counter.flows.fetch_sub(1, Relaxed);
        self.shared.active.lock().unwrap().remove(&self.id);
    }
}

impl Shared {
    pub fn set_tun(&self, tun: routes::Tun) {
        *self.tun.lock().unwrap() = Some(tun);
    }

    pub fn set_config(&self, config: Config) {
        {
            let mut policy = self.policy.write().unwrap();
            if policy.config == config {
                return;
            }
            policy.config = config;
        }
        self.cut_invalid();
    }

    #[cfg(test)]
    pub fn set_host(&self, host: Host) {
        self.policy.write().unwrap().host = host;
    }

    pub async fn refresh_host(&self) {
        let Ok(host) = tokio::task::spawn_blocking(netif::scan).await else { return };
        {
            let mut policy = self.policy.write().unwrap();
            let old = &policy.host;
            let same = old.system_default == host.system_default
                && old.ifaces.len() == host.ifaces.len()
                && old.ifaces.iter().zip(&host.ifaces).all(|(a, b)| a.same_state(b));
            if same {
                return;
            }
            policy.host = host;
        }
        self.cut_invalid();
        // Un changement de réseau peut avoir emporté nos routes.
        let tun = self.tun.lock().unwrap().clone();
        if let Some(tun) = tun {
            let _ = tokio::task::spawn_blocking(move || routes::capture(&tun)).await;
        }
    }

    pub fn decide(&self, app: Option<&App>, dst: IpAddr) -> Verdict {
        self.with_net(|net| {
            net.decide(app, dst.is_ipv6(), |spread| match spread {
                Spread::PerConnection => self.rotation.fetch_add(1, Relaxed),
                Spread::PerServer => {
                    let mut hasher = DefaultHasher::new();
                    dst.hash(&mut hasher);
                    hasher.finish() as usize
                }
                Spread::Priority => 0,
            })
        })
    }

    pub fn allows_unidentified(&self) -> bool {
        self.with_net(|net| net.allows_unidentified())
    }

    fn with_net<R>(&self, f: impl FnOnce(Net) -> R) -> R {
        let policy = self.policy.read().unwrap();
        f(Net {
            config: &policy.config,
            ifaces: &policy.host.ifaces,
            system_default: policy.host.system_default.as_deref(),
        })
    }

    /// Ferme les connexions que la politique n'autorise plus, pour que les
    /// applications se reconnectent par la bonne interface.
    fn cut_invalid(&self) {
        let active = self.active.lock().unwrap();
        self.with_net(|net| {
            for flow in active.values() {
                if !net.still_valid(flow.app.as_ref(), flow.v6, flow.index, flow.degraded) {
                    flow.cancel.notify_one();
                }
            }
        });
    }

    /// Identifiant et nom sous lesquels compter le trafic.
    fn label(&self, app: Option<&App>) -> (AppId, String) {
        let Some(app) = app else { return ("?".into(), "Processus inconnu".into()) };
        self.with_net(|net| match net.rule_for(Some(app)) {
            Some((id, rule)) if id != app.id => (id.to_owned(), rule.name.clone()),
            _ => (app.id.clone(), app.name.clone()),
        })
    }

    pub fn open(self: &Arc<Self>, app: Option<App>, v6: bool, exit: &crate::policy::Exit) -> Flow {
        let (id, name) = self.label(app.as_ref());
        let counter = {
            let mut stats = self.stats.lock().unwrap();
            let entry = stats.apps.entry(id).or_default();
            entry.name = name;
            let usage =
                entry.links.entry(exit.key.clone()).or_insert_with(|| Usage { counter: Arc::default(), last: (0, 0) });
            usage.counter.clone()
        };
        counter.flows.fetch_add(1, Relaxed);
        let flow =
            Flow { shared: self.clone(), id: self.next_id.fetch_add(1, Relaxed), counter, cancel: Arc::default() };
        let active = Active { app, v6, index: exit.index, degraded: !exit.primary, cancel: flow.cancel.clone() };
        // La politique a pu changer pendant la connexion : on revérifie une fois
        // inscrit, sinon `cut_invalid` aurait pu manquer ce flux.
        let valid = {
            let mut registry = self.active.lock().unwrap();
            let valid = self.with_net(|net| net.still_valid(active.app.as_ref(), v6, active.index, active.degraded));
            registry.insert(flow.id, active);
            valid
        };
        if !valid {
            flow.cancel.notify_one();
        }
        flow
    }

    pub fn count_block(&self, app: Option<&App>) {
        let (id, name) = self.label(app);
        let mut stats = self.stats.lock().unwrap();
        let entry = stats.apps.entry(id).or_default();
        entry.name = name;
        entry.blocked += 1;
    }

    pub fn status(&self) -> Status {
        let mut stats = self.stats.lock().unwrap();
        let now = Instant::now();
        let elapsed = stats.sampled.map_or(1.0, |t| (now - t).as_secs_f64().max(0.1));
        stats.sampled = Some(now);
        let apps = stats
            .apps
            .iter_mut()
            .map(|(id, app)| AppUsage {
                id: id.clone(),
                name: app.name.clone(),
                blocked: app.blocked,
                links: app
                    .links
                    .iter_mut()
                    .map(|(iface, usage)| {
                        let (rx, tx) = (usage.counter.rx.load(Relaxed), usage.counter.tx.load(Relaxed));
                        let last = std::mem::replace(&mut usage.last, (rx, tx));
                        LinkUsage {
                            iface: iface.clone(),
                            rx,
                            tx,
                            rx_rate: (rx - last.0) as f64 / elapsed,
                            tx_rate: (tx - last.1) as f64 / elapsed,
                            flows: usage.counter.flows.load(Relaxed),
                        }
                    })
                    .collect(),
            })
            .collect();
        Status { apps }
    }
}
