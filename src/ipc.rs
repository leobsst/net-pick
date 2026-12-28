//! Exchanges between the interface (unprivileged) and the engine (administrator).
//!
//! The interface listens on the loopback and describes the session in a file only
//! the user can read. Each side proves it has read that file with its own token:
//! another account of the machine can neither control the engine nor pass itself
//! off as it. Messages: one JSON object per line.

use std::{fs, io::Write, path::Path};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    i18n::{self, Language},
    model::{AppId, Config, IfaceKey},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub port: u16,
    pub engine_token: String,
    pub gui_token: String,
    /// The engine may run under another account: it takes the user's language here.
    pub language: Language,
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
    /// Connections refused by a rule since the engine started.
    pub blocked: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LinkUsage {
    pub iface: IfaceKey,
    pub rx: u64,
    pub tx: u64,
    /// Bytes per second.
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub flows: usize,
}

fn token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers available: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Session {
    pub fn create(port: u16, path: &Path) -> Result<Self> {
        let session = Session { port, engine_token: token()?, gui_token: token()?, language: i18n::current() };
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
    let mut bytes = serde_json::to_vec(message).expect("serializable message");
    bytes.push(b'\n');
    bytes
}
