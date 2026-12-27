//! Dialogue entre l'interface (non privilégiée) et le moteur (administrateur).
//!
//! L'interface écoute sur la boucle locale et décrit la session dans un fichier
//! lisible par le seul utilisateur. Chaque côté prouve qu'il a lu ce fichier
//! avec un jeton distinct : un autre compte de la machine ne peut ni piloter le
//! moteur ni se faire passer pour lui. Messages : un objet JSON par ligne.

use std::{fs, io::Write, path::Path};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::model::{AppId, Config, IfaceKey};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub port: u16,
    pub engine_token: String,
    pub gui_token: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToEngine {
    Hello { token: String },
    Config(Config),
    Shutdown,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum FromEngine {
    Hello { token: String },
    Status(Status),
    Fatal(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub apps: Vec<AppUsage>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppUsage {
    pub id: AppId,
    pub name: String,
    pub links: Vec<LinkUsage>,
    /// Connexions refusées par une règle depuis le démarrage du moteur.
    pub blocked: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LinkUsage {
    pub iface: IfaceKey,
    pub rx: u64,
    pub tx: u64,
    /// Octets par seconde.
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub flows: usize,
}

fn token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("aléa indisponible : {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Session {
    pub fn create(port: u16, path: &Path) -> Result<Self> {
        let session = Session { port, engine_token: token()?, gui_token: token()? };
        let tmp = path.with_extension("tmp");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&tmp)?.write_all(&serde_json::to_vec(&session)?)?;
        fs::rename(tmp, path)?;
        Ok(session)
    }

    pub fn read(path: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }
}

pub fn line<T: Serialize>(message: &T) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(message).expect("message sérialisable");
    bytes.push(b'\n');
    bytes
}
