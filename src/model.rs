//! Saved configuration and types shared by the interface and the engine.

use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::i18n::texts;

/// BSD name (`en0`) on macOS, GUID of the adapter on Windows.
pub type IfaceKey = String;
/// Path of the `.app` bundle or of the executable.
pub type AppId = String;

/// Stands for the first active VPN. `utunN` names change on every connection on
/// macOS: a rule must be able to target "the VPN" whatever its number.
pub const ANY_VPN: &str = "vpn:any";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    // The order is the preference for the last resort.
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
            Kind::UsbTether => texts().usb_tethering,
            Kind::Cellular => texts().cellular,
            Kind::Bluetooth => "Bluetooth",
            Kind::Vpn => "VPN",
            Kind::Other => texts().other_kind,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownIface {
    pub key: IfaceKey,
    pub label: String,
    pub kind: Kind,
}

/// How connections are shared when an app has several interfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spread {
    /// Each new connection moves on to the next interface.
    PerConnection,
    /// A given server is always reached through the same interface.
    #[default]
    PerServer,
    /// The first available interface in the list is used.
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
    /// `None`: follow the system's default route.
    pub default_iface: Option<IfaceKey>,
    pub default_fallback: Option<IfaceKey>,
    pub default_kill_switch: bool,
    /// Let the engine apply the rules after the window is closed.
    pub keep_engine: bool,
    pub rules: BTreeMap<AppId, AppRule>,
    /// Interfaces seen so far. The order also sets their color.
    pub known: Vec<KnownIface>,
}

pub fn data_dir() -> Result<PathBuf> {
    let dir = dirs::config_dir().context(texts().no_config_folder)?.join("NetPick");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = data_dir()?.join("config.json");
        match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).with_context(|| (texts().unreadable_config)(&path.to_string_lossy()))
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
