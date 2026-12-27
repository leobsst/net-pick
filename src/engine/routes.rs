//! Routes qui dirigent le trafic Internet vers la carte virtuelle.
//!
//! Elles sont plus précises que les `0.0.0.0/1` posées par les VPN, mais moins
//! que les routes des réseaux locaux, qui restent joignables directement. Elles
//! disparaissent avec la carte.

#[derive(Clone, Debug)]
pub struct Tun {
    #[cfg_attr(windows, allow(dead_code))]
    pub name: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub index: u32,
}

/// 224.0.0.0/3 (multicast) est volontairement laissé de côté.
const V4: [([u8; 4], u8); 4] = [([0, 0, 0, 0], 2), ([64, 0, 0, 0], 2), ([128, 0, 0, 0], 2), ([192, 0, 0, 0], 3)];

#[cfg(target_os = "macos")]
pub fn capture(tun: &Tun) -> std::io::Result<()> {
    let add = |family: &str, net: &str| -> std::io::Result<()> {
        let out = std::process::Command::new("/sbin/route")
            .args(["-n", "add", family, net, "-interface", &tun.name])
            .output()?;
        let text = String::from_utf8_lossy(&out.stderr) + String::from_utf8_lossy(&out.stdout);
        if text.contains("File exists") || (out.status.success() && !text.contains("not in table")) {
            return Ok(());
        }
        Err(std::io::Error::other(text.trim().to_owned()))
    };
    for (net, len) in V4 {
        add("-inet", &format!("{}/{len}", std::net::Ipv4Addr::from(net)))?;
    }
    // Sans IPv6 sur l'hôte, il n'y a rien à détourner.
    let _ = add("-inet6", "2000::/3");
    Ok(())
}

#[cfg(windows)]
pub fn capture(tun: &Tun) -> std::io::Result<()> {
    use windows_sys::Win32::{
        Foundation::{ERROR_OBJECT_ALREADY_EXISTS, NO_ERROR},
        NetworkManagement::IpHelper::{CreateIpForwardEntry2, InitializeIpForwardEntry, MIB_IPFORWARD_ROW2},
        Networking::WinSock::{AF_INET, AF_INET6},
    };
    let add = |fill: &dyn Fn(&mut MIB_IPFORWARD_ROW2)| unsafe {
        let mut row: MIB_IPFORWARD_ROW2 = std::mem::zeroed();
        InitializeIpForwardEntry(&mut row);
        row.InterfaceIndex = tun.index;
        row.Metric = 0;
        fill(&mut row);
        match CreateIpForwardEntry2(&row) {
            NO_ERROR | ERROR_OBJECT_ALREADY_EXISTS => Ok(()),
            code => Err(std::io::Error::from_raw_os_error(code as i32)),
        }
    };
    for (net, len) in V4 {
        add(&|row| {
            row.DestinationPrefix.PrefixLength = len;
            row.DestinationPrefix.Prefix.Ipv4.sin_family = AF_INET;
            row.DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes(net);
            row.NextHop.Ipv4.sin_family = AF_INET;
        })?;
    }
    let _ = add(&|row| {
        row.DestinationPrefix.PrefixLength = 3;
        row.DestinationPrefix.Prefix.Ipv6.sin6_family = AF_INET6;
        // SAFETY : tous les champs de l'union recouvrent les mêmes 16 octets.
        unsafe { row.DestinationPrefix.Prefix.Ipv6.sin6_addr.u.Byte[0] = 0x20 };
        row.NextHop.Ipv6.sin6_family = AF_INET6;
    });
    Ok(())
}
