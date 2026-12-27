//! Retrouve l'application qui possède une connexion.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use tokio::sync::Mutex;

use super::packet::FlowKey;
use crate::{
    apps::{self, App},
    sockets::{self, Sock},
};

/// Un PID peut être réattribué : l'association n'est gardée que brièvement.
const PID_TTL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Table {
    scanned: Option<Instant>,
    ports: HashMap<(bool, u16), Vec<Sock>>,
}

#[derive(Default)]
pub struct Resolver {
    table: Mutex<Table>,
    pids: std::sync::Mutex<HashMap<u32, (Instant, Option<App>)>>,
}

impl Resolver {
    pub async fn lookup(&self, key: &FlowKey) -> Option<App> {
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            if let Some(pid) = self.owner(key).await {
                return self.app(pid).await;
            }
        }
        None
    }

    async fn owner(&self, key: &FlowKey) -> Option<u32> {
        let asked = Instant::now();
        let mut table = self.table.lock().await;
        // Un parcours commencé après notre demande voit forcément la socket :
        // les demandes simultanées se partagent ainsi un seul parcours.
        if table.scanned.is_none_or(|t| t < asked) {
            let scanned = Instant::now();
            let socks = tokio::task::spawn_blocking(sockets::scan).await.ok()?;
            table.ports.clear();
            for sock in socks {
                table.ports.entry((sock.tcp, sock.port)).or_default().push(sock);
            }
            table.scanned = Some(scanned);
        }
        let candidates = table.ports.get(&(key.tcp, key.src.port()))?;
        let exact = candidates.iter().find(|s| s.local == key.src.ip());
        // Une socket UDP non connectée n'a pas d'adresse locale précise.
        exact.or_else(|| candidates.iter().find(|s| s.local.is_unspecified())).map(|s| s.pid)
    }

    async fn app(&self, pid: u32) -> Option<App> {
        if let Some((at, app)) = self.pids.lock().unwrap().get(&pid)
            && at.elapsed() < PID_TTL
        {
            return app.clone();
        }
        let app = tokio::task::spawn_blocking(move || apps::from_pid(pid)).await.ok()?;
        let mut pids = self.pids.lock().unwrap();
        pids.retain(|_, (at, _)| at.elapsed() < PID_TTL);
        pids.insert(pid, (Instant::now(), app.clone()));
        app
    }
}
