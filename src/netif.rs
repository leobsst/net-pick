//! Interfaces réseau de l'hôte.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use netdev::interface::types::InterfaceType;

use crate::model::{IfaceKey, Kind};

/// Adresses de la carte virtuelle de NetPick (plage réservée aux bancs d'essai,
/// donc jamais routée sur Internet).
pub const TUN_V4: Ipv4Addr = Ipv4Addr::new(198, 18, 77, 1);
pub const TUN_V6: Ipv6Addr = Ipv6Addr::new(0xfd6e, 0x6574, 0x7069, 0x636b, 0, 0, 0, 1);

#[derive(Clone, Debug)]
pub struct Iface {
    pub key: IfaceKey,
    pub index: u32,
    pub label: String,
    pub kind: Kind,
    /// Possède une adresse utilisable et une sortie vers l'extérieur.
    pub online: bool,
    pub ipv4: Vec<Ipv4Addr>,
    pub ipv6: Vec<Ipv6Addr>,
    pub v6_internet: bool,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

impl Iface {
    pub fn supports(&self, v6: bool) -> bool {
        if v6 { self.v6_internet } else { !self.ipv4.is_empty() }
    }

    pub fn has_ip(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(ip) => self.ipv4.contains(&ip),
            IpAddr::V6(ip) => self.ipv6.contains(&ip),
        }
    }

    /// Ce qui compte pour le routage (les compteurs changent sans cesse).
    pub fn same_state(&self, other: &Self) -> bool {
        self.key == other.key
            && self.index == other.index
            && self.online == other.online
            && self.ipv4 == other.ipv4
            && self.v6_internet == other.v6_internet
    }
}

#[derive(Clone, Debug, Default)]
pub struct Host {
    pub ifaces: Vec<Iface>,
    pub system_default: Option<IfaceKey>,
}

fn kind_of(raw: &netdev::Interface) -> Kind {
    let text = format!("{} {}", raw.friendly_name.as_deref().unwrap_or(""), raw.description.as_deref().unwrap_or(""))
        .to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let named = |prefixes: &[&str]| !cfg!(windows) && prefixes.iter().any(|p| raw.name.starts_with(p));

    if says(&["iphone", "ipad", "android", "rndis", "remote ndis", "apple mobile device", "tethering"]) {
        return Kind::UsbTether;
    }
    if says(&["hyper-v", "virtualbox", "vmware", "docker"]) || named(&["bridge", "vmenet"]) {
        return Kind::Other;
    }
    if named(&["utun", "ipsec", "ppp", "tun", "tap"])
        || says(&[
            "vpn",
            "wireguard",
            "wintun",
            "openvpn",
            "tap-windows",
            "tailscale",
            "zerotier",
            "anyconnect",
            "fortinet",
        ])
    {
        return Kind::Vpn;
    }
    if says(&["bluetooth"]) {
        return Kind::Bluetooth;
    }
    match raw.if_type {
        InterfaceType::Wireless80211 => Kind::Wifi,
        InterfaceType::Wwan | InterfaceType::Wwanpp | InterfaceType::Wwanpp2 | InterfaceType::Wman => Kind::Cellular,
        InterfaceType::Tunnel | InterfaceType::Ppp | InterfaceType::ProprietaryVirtual => Kind::Vpn,
        InterfaceType::Ethernet
        | InterfaceType::Ethernet3Megabit
        | InterfaceType::FastEthernetT
        | InterfaceType::FastEthernetFx
        | InterfaceType::GigabitEthernet => Kind::Ethernet,
        _ => Kind::Other,
    }
}

fn is_global_v6(ip: &Ipv6Addr) -> bool {
    ip.segments()[0] & 0xe000 == 0x2000
}

fn is_ula(ip: &Ipv6Addr) -> bool {
    ip.segments()[0] & 0xfe00 == 0xfc00
}

pub fn tun_exists() -> bool {
    netdev::get_interfaces().iter().any(|i| i.ipv4.iter().any(|n| n.addr() == TUN_V4))
}

/// Interfaces ayant une adresse utilisable, sans la boucle locale ni notre TUN.
pub fn scan() -> Host {
    let raw = netdev::get_interfaces();
    let tun_index = raw.iter().find(|i| i.ipv4.iter().any(|n| n.addr() == TUN_V4)).map(|i| i.index);
    let default_index = default_route_index(&raw, tun_index);

    let mut ifaces = Vec::new();
    for i in &raw {
        if i.is_loopback() || !i.is_up() || Some(i.index) == tun_index {
            continue;
        }
        let ipv4: Vec<_> = i
            .ipv4
            .iter()
            .map(|n| n.addr())
            .filter(|a| !a.is_loopback() && !a.is_link_local() && !a.is_unspecified())
            .collect();
        let ipv6: Vec<_> = i.ipv6.iter().map(|n| n.addr()).filter(|a| is_global_v6(a) || is_ula(a)).collect();
        if ipv4.is_empty() && ipv6.is_empty() {
            continue;
        }
        let kind = kind_of(i);
        let vpn = kind == Kind::Vpn;
        let name = i.friendly_name.clone().filter(|n| !n.is_empty());
        let label = match name {
            Some(n) => n,
            None if vpn => format!("VPN ({})", i.name),
            None => i.name.clone(),
        };
        let stats = i.stats.as_ref();
        ifaces.push(Iface {
            key: i.name.clone(),
            index: i.index,
            label,
            kind,
            // Sans passerelle, une carte physique ne mène qu'au réseau local
            // (machines virtuelles, liaisons directes...).
            online: vpn || i.gateway.is_some() || Some(i.index) == default_index,
            // Une adresse ULA ne sort que par un VPN qui la traduit.
            v6_internet: ipv6.iter().any(|a| is_global_v6(a) || vpn),
            ipv4,
            ipv6,
            rx_bytes: stats.map_or(0, |s| s.rx_bytes),
            tx_bytes: stats.map_or(0, |s| s.tx_bytes),
        });
    }
    ifaces.sort_by(|a, b| (a.kind, &a.label).cmp(&(b.kind, &b.label)));
    let system_default = default_index.and_then(|d| ifaces.iter().find(|i| i.index == d)).map(|i| i.key.clone());
    Host { ifaces, system_default }
}

/// Route par défaut hors NetPick. Beaucoup de VPN posent `0.0.0.0/1` au lieu de
/// remplacer la route par défaut : elle est donc prioritaire.
#[cfg(target_os = "macos")]
fn default_route_index(raw: &[netdev::Interface], tun: Option<u32>) -> Option<u32> {
    let out = std::process::Command::new("/usr/sbin/netstat").args(["-rn", "-f", "inet"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fallback = None;
    for line in text.lines() {
        let cols: Vec<_> = line.split_whitespace().collect();
        let [dest, _, flags, netif, ..] = cols[..] else { continue };
        let Some(index) = raw.iter().find(|i| i.name == netif).map(|i| i.index) else { continue };
        // « I » : route propre à une interface, ignorée par les sockets ordinaires.
        if Some(index) == tun || flags.contains('I') {
            continue;
        }
        match dest {
            "0/1" => return Some(index),
            "default" => fallback = fallback.or(Some(index)),
            _ => {}
        }
    }
    fallback
}

#[cfg(windows)]
fn default_route_index(_raw: &[netdev::Interface], tun: Option<u32>) -> Option<u32> {
    use windows_sys::Win32::{NetworkManagement::IpHelper::*, Networking::WinSock::AF_INET};
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIpForwardTable2(AF_INET, &mut table) != 0 {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let best = rows
            .iter()
            .filter(|r| {
                r.DestinationPrefix.PrefixLength <= 1
                    && r.DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr == 0
                    && Some(r.InterfaceIndex) != tun
            })
            .min_by_key(|r| {
                let mut entry: MIB_IPINTERFACE_ROW = std::mem::zeroed();
                entry.Family = AF_INET;
                entry.InterfaceIndex = r.InterfaceIndex;
                let link = if GetIpInterfaceEntry(&mut entry) == 0 { entry.Metric } else { u32::MAX / 2 };
                (std::cmp::Reverse(r.DestinationPrefix.PrefixLength), u64::from(link) + u64::from(r.Metric))
            })
            .map(|r| r.InterfaceIndex);
        FreeMibTable(table as _);
        best
    }
}
