//! Mesures affichées par l'interface : débits, historique et usages directs.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::Instant,
};

use crate::{
    apps::{self, App},
    ipc::{AppUsage, LinkUsage, Status},
    model::{AppId, IfaceKey},
    netif::{self, Host},
    sockets,
};

/// 15 minutes à raison d'une mesure par seconde.
pub const HISTORY: usize = 900;

/// Débits en octets par seconde.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rate {
    pub rx: f32,
    pub tx: f32,
}

pub struct Sample {
    at: Instant,
    pub host: Host,
    /// Connexions qui passent directement par une interface (réseau local, ou
    /// tout le trafic quand le moteur est arrêté).
    direct: Option<Vec<(App, IfaceKey, usize)>>,
}

/// Bloquant : à appeler hors du fil d'interface.
pub fn sample(with_sockets: bool) -> Sample {
    let host = netif::scan();
    let direct = with_sockets.then(|| {
        let own = std::env::current_exe().ok().map(|p| apps::from_path(&p).exe);
        let mut names: HashMap<u32, Option<App>> = HashMap::new();
        let mut found: HashMap<(AppId, IfaceKey), (App, usize)> = HashMap::new();
        for sock in sockets::scan().into_iter().filter(|s| s.established) {
            let Some(iface) = host.ifaces.iter().find(|i| i.has_ip(sock.local)) else { continue };
            let app = names.entry(sock.pid).or_insert_with(|| apps::from_pid(sock.pid));
            // Les sockets du moteur portent le trafic des autres applications.
            let Some(app) = app.as_ref().filter(|a| Some(&a.exe) != own.as_ref()) else { continue };
            found.entry((app.id.clone(), iface.key.clone())).or_insert_with(|| (app.clone(), 0)).1 += 1;
        }
        found.into_iter().map(|((_, key), (app, n))| (app, key, n)).collect()
    });
    Sample { at: Instant::now(), host, direct }
}

#[derive(Default)]
pub struct Monitor {
    pub host: Host,
    pub history: HashMap<IfaceKey, VecDeque<Rate>>,
    pub usage: BTreeMap<AppId, AppUsage>,
    direct: Vec<(App, IfaceKey, usize)>,
    counters: HashMap<IfaceKey, (u64, u64)>,
    sampled: Option<Instant>,
}

/// macOS expose des compteurs 32 bits qui repassent à zéro tous les 4 Gio.
fn delta(now: u64, before: u64) -> u64 {
    const WRAP: u64 = 1 << 32;
    match now.checked_sub(before) {
        Some(d) => d,
        // Un retour à zéro plausible laisse un petit écart ; sinon l'interface
        // a été réinitialisée et l'écart n'a pas de sens.
        None if before < WRAP => Some(now + WRAP - before).filter(|d| *d < WRAP / 2).unwrap_or(0),
        None => 0,
    }
}

impl Monitor {
    pub fn ingest(&mut self, sample: Sample) {
        let elapsed = self.sampled.map(|t| (sample.at - t).as_secs_f32().max(0.1));
        self.sampled = Some(sample.at);
        for iface in &sample.host.ifaces {
            self.history.entry(iface.key.clone()).or_default();
        }
        for (key, history) in &mut self.history {
            let mut rate = Rate::default();
            match sample.host.ifaces.iter().find(|i| i.key == *key) {
                Some(iface) => {
                    let now = (iface.rx_bytes, iface.tx_bytes);
                    if let (Some(before), Some(dt)) = (self.counters.insert(key.clone(), now), elapsed) {
                        rate.rx = delta(now.0, before.0) as f32 / dt;
                        rate.tx = delta(now.1, before.1) as f32 / dt;
                    }
                }
                None => {
                    self.counters.remove(key);
                }
            }
            if history.len() == HISTORY {
                history.pop_front();
            }
            history.push_back(rate);
        }
        if let Some(direct) = sample.direct {
            self.direct = direct;
        }
        self.host = sample.host;
    }

    /// Fusionne ce que relaie le moteur et les connexions directes.
    pub fn merge(&mut self, status: Status) {
        self.usage = status.apps.into_iter().map(|a| (a.id.clone(), a)).collect();
        for (app, key, flows) in &self.direct {
            let entry = self.usage.entry(app.id.clone()).or_insert_with(|| AppUsage {
                id: app.id.clone(),
                name: app.name.clone(),
                ..Default::default()
            });
            match entry.links.iter_mut().find(|l| l.iface == *key) {
                Some(link) => link.flows += flows,
                None => entry.links.push(LinkUsage { iface: key.clone(), flows: *flows, ..Default::default() }),
            }
        }
        for app in self.usage.values_mut() {
            app.links.sort_by(|a, b| a.iface.cmp(&b.iface));
        }
    }

    pub fn rate(&self, key: &str) -> Rate {
        self.history.get(key).and_then(|h| h.back()).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::delta;

    #[test]
    fn counters_survive_a_32_bit_wrap_but_not_a_reset() {
        assert_eq!(delta(1500, 1000), 500);
        assert_eq!(delta(100, (1 << 32) - 50), 150);
        assert_eq!(delta(0, 1_000_000), 0);
        assert_eq!(delta(10, 1 << 40), 0);
    }
}
