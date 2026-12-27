//! Configuration persistée et types partagés entre l'interface et le moteur.

use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Nom BSD (`en0`) sur macOS, GUID de l'adaptateur sur Windows.
pub type IfaceKey = String;
/// Chemin du bundle `.app` ou de l'exécutable.
pub type AppId = String;

/// Désigne le premier VPN actif. Les noms `utunN` changent à chaque connexion
/// sur macOS : une règle doit pouvoir viser « le VPN » sans dépendre du numéro.
pub const ANY_VPN: &str = "vpn:any";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    // L'ordre sert de préférence pour le dernier recours.
    Ethernet,
    Wifi,
    UsbTether,
    Cellular,
    Bluetooth,
    Vpn,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Ethernet => "Ethernet",
            Kind::Wifi => "Wi-Fi",
            Kind::UsbTether => "Partage USB",
            Kind::Cellular => "Cellulaire",
            Kind::Bluetooth => "Bluetooth",
            Kind::Vpn => "VPN",
            Kind::Other => "Autre",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownIface {
    pub key: IfaceKey,
    pub label: String,
    pub kind: Kind,
}

/// Répartition des connexions quand une application a plusieurs interfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spread {
    /// Chaque nouvelle connexion passe à l'interface suivante.
    PerConnection,
    /// Un même serveur est toujours joint par la même interface.
    #[default]
    PerServer,
    /// La première interface disponible de la liste est utilisée.
    Priority,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRule {
    pub name: String,
    pub interfaces: Vec<IfaceKey>,
    pub spread: Spread,
    pub fallback: Option<IfaceKey>,
    pub kill_switch: bool,
    pub blocked: bool,
}

impl AppRule {
    pub fn is_default(&self) -> bool {
        !self.blocked && self.interfaces.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `None` : suivre la route par défaut du système.
    pub default_iface: Option<IfaceKey>,
    pub default_fallback: Option<IfaceKey>,
    pub default_kill_switch: bool,
    /// Laisser le moteur appliquer les règles après la fermeture de la fenêtre.
    pub keep_engine: bool,
    pub rules: BTreeMap<AppId, AppRule>,
    /// Interfaces déjà vues. L'ordre fixe aussi leur couleur.
    pub known: Vec<KnownIface>,
}

pub fn data_dir() -> Result<PathBuf> {
    let dir = dirs::config_dir().context("dossier de configuration introuvable")?.join("NetPick");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = data_dir()?.join("config.json");
        match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).with_context(|| format!("configuration illisible : {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        let dir = data_dir()?;
        let tmp = dir.join("config.json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, dir.join("config.json"))?;
        Ok(())
    }
}
