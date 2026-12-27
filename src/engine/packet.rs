//! Lecture minimale des paquets IP et fabrication des refus TCP.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use etherparse::PacketBuilder;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub tcp: bool,
    pub src: SocketAddr,
    pub dst: SocketAddr,
}

pub struct Opening {
    pub key: FlowKey,
    /// Numéro de séquence du SYN ; absent pour UDP.
    pub syn: Option<u32>,
}

/// Paquet susceptible d'ouvrir une connexion : SYN TCP ou datagramme UDP.
pub fn opening(p: &[u8]) -> Option<Opening> {
    let (proto, src, dst, body): (u8, IpAddr, IpAddr, &[u8]) = match p.first()? >> 4 {
        4 if p.len() >= 20 => {
            let fragment_offset = u16::from_be_bytes([p[6], p[7]]) & 0x1fff;
            if fragment_offset != 0 {
                return None;
            }
            let v4 = |at: usize| IpAddr::V4(Ipv4Addr::new(p[at], p[at + 1], p[at + 2], p[at + 3]));
            (p[9], v4(12), v4(16), p.get(usize::from(p[0] & 0xf) * 4..)?)
        }
        6 if p.len() >= 40 => {
            let v6 = |at: usize| IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&p[at..at + 16]).unwrap()));
            (p[6], v6(8), v6(24), &p[40..])
        }
        _ => return None,
    };
    let port = |at: usize| Some(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
    let key = |tcp| Some(FlowKey { tcp, src: SocketAddr::new(src, port(0)?), dst: SocketAddr::new(dst, port(2)?) });
    match proto {
        6 => {
            const SYN: u8 = 0x02;
            const ACK: u8 = 0x10;
            if body.get(13)? & (SYN | ACK) != SYN {
                return None;
            }
            let seq = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?);
            Some(Opening { key: key(true)?, syn: Some(seq) })
        }
        17 => Some(Opening { key: key(false)?, syn: None }),
        _ => None,
    }
}

/// Réponse « connexion refusée » : l'application échoue tout de suite au lieu
/// d'attendre un délai.
pub fn refusal(key: &FlowKey, syn: u32) -> Option<Vec<u8>> {
    let ip = match (key.dst.ip(), key.src.ip()) {
        (IpAddr::V4(from), IpAddr::V4(to)) => PacketBuilder::ipv4(from.octets(), to.octets(), 64),
        (IpAddr::V6(from), IpAddr::V6(to)) => PacketBuilder::ipv6(from.octets(), to.octets(), 64),
        _ => return None,
    };
    let tcp = ip.tcp(key.dst.port(), key.src.port(), 0, 0).rst().ack(syn.wrapping_add(1));
    let mut packet = Vec::with_capacity(tcp.size(0));
    tcp.write(&mut packet, &[]).ok()?;
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_syn_is_recognised_and_refused_with_a_matching_reset() {
        let mut syn = Vec::new();
        PacketBuilder::ipv4([198, 18, 77, 1], [1, 2, 3, 4], 64)
            .tcp(50000, 443, 41, 1024)
            .syn()
            .write(&mut syn, &[])
            .unwrap();
        let open = opening(&syn).unwrap();
        assert_eq!(open.key.dst, "1.2.3.4:443".parse().unwrap());
        assert_eq!(open.syn, Some(41));

        let reset = refusal(&open.key, 41).unwrap();
        // RST+ACK n'ouvre pas de connexion, et acquitte le SYN.
        assert!(opening(&reset).is_none());
        assert_eq!(&reset[12..20], [1, 2, 3, 4, 198, 18, 77, 1]);
        assert_eq!(&reset[28..32], 42u32.to_be_bytes());
        assert_eq!(reset[33] & 0x14, 0x14);
    }

    #[test]
    fn truncated_packets_are_ignored() {
        assert!(opening(&[]).is_none());
        assert!(opening(&[0x45; 20]).is_none());
        assert!(opening(&[0x60; 40]).is_none());
    }
}
