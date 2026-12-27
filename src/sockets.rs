//! Table des sockets de l'hôte : qui possède quel port, et par quelle adresse.

use std::net::IpAddr;

#[derive(Clone, Copy, Debug)]
pub struct Sock {
    pub tcp: bool,
    pub local: IpAddr,
    pub port: u16,
    pub pid: u32,
    pub established: bool,
}

/// Sockets TCP et UDP visibles. Sans privilège, macOS ne montre que celles de
/// l'utilisateur courant.
#[cfg(target_os = "macos")]
pub fn scan() -> Vec<Sock> {
    use libproc::{
        bsd_info::BSDInfo,
        file_info::{ListFDs, ProcFDType, pidfdinfo},
        net_info::{SocketFDInfo, TcpSIState},
        proc_pid::{listpidinfo, pidinfo},
        processes::{ProcFilter, pids_by_type},
    };

    let mut socks = Vec::new();
    for pid in pids_by_type(ProcFilter::All).unwrap_or_default() {
        // Processus terminé ou protégé, socket refermée : on passe au suivant.
        let Ok(process) = pidinfo::<BSDInfo>(pid as i32, 0) else { continue };
        // Marge pour les fichiers ouverts entre les deux appels.
        let Ok(fds) = listpidinfo::<ListFDs>(pid as i32, process.pbi_nfiles as usize + 32) else { continue };
        for fd in fds.iter().filter(|fd| fd.proc_fdtype == ProcFDType::Socket as u32) {
            let Ok(socket) = pidfdinfo::<SocketFDInfo>(pid as i32, fd.proc_fd) else { continue };
            let Some((tcp, info, state)) = inet(&socket.psi) else { continue };
            let port = u16::from_be(info.insi_lport as u16);
            if port != 0 {
                let established = state == Some(TcpSIState::Established as i32);
                socks.push(Sock { tcp, local: local_addr(&info), port, pid, established });
            }
        }
    }
    socks
}

#[cfg(target_os = "macos")]
fn inet(socket: &libproc::net_info::SocketInfo) -> Option<(bool, libproc::net_info::InSockInfo, Option<i32>)> {
    use libproc::net_info::SocketInfoKind;
    // SAFETY : `soi_kind` indique le membre de l'union rempli par le noyau. Une
    // socket TCP en cours de fermeture peut n'être que de type `In`.
    match SocketInfoKind::from(socket.soi_kind) {
        SocketInfoKind::Tcp => {
            let tcp = unsafe { socket.soi_proto.pri_tcp };
            Some((true, tcp.tcpsi_ini, Some(tcp.tcpsi_state)))
        }
        SocketInfoKind::In if socket.soi_protocol == libc::IPPROTO_UDP => {
            Some((false, unsafe { socket.soi_proto.pri_in }, None))
        }
        _ => None,
    }
}

/// `insi_vflag` et non la famille de la socket : une socket IPv6 double pile qui
/// parle IPv4 (Java, Go...) range son adresse au format IPv4.
#[cfg(target_os = "macos")]
fn local_addr(info: &libproc::net_info::InSockInfo) -> IpAddr {
    use std::net::{Ipv4Addr, Ipv6Addr};
    const INI_IPV4: u8 = 0x1;
    // SAFETY : les deux membres sont de simples octets, toujours initialisés.
    if info.insi_vflag & INI_IPV4 != 0 {
        IpAddr::V4(Ipv4Addr::from(u32::from_be(unsafe { info.insi_laddr.ina_46.i46a_addr4.s_addr })))
    } else {
        IpAddr::V6(Ipv6Addr::from(unsafe { info.insi_laddr.ina_6.s6_addr }))
    }
}

#[cfg(windows)]
pub fn scan() -> Vec<Sock> {
    use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState, iterate_sockets_info};

    let families = AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6;
    let mut socks = Vec::new();
    let Ok(found) = iterate_sockets_info(families, ProtocolFlags::TCP | ProtocolFlags::UDP) else { return socks };
    for info in found.flatten() {
        let (tcp, established) = match &info.protocol_socket_info {
            ProtocolSocketInfo::Tcp(t) => (true, t.state == TcpState::Established),
            ProtocolSocketInfo::Udp(_) => (false, false),
        };
        // Une socket double pile affiche ses adresses IPv4 sous forme `::ffff:`.
        let local = info.local_addr().to_canonical();
        for &pid in &info.associated_pids {
            socks.push(Sock { tcp, local, port: info.local_port(), pid, established });
        }
    }
    socks
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, TcpListener};

    use socket2::{Domain, Socket, Type};

    /// Java et Go ouvrent des sockets IPv6 même pour parler IPv4. Mal lues,
    /// l'application serait inconnue et échapperait à sa règle.
    #[test]
    fn a_dual_stack_socket_is_listed_with_its_ipv4_address() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Socket::new(Domain::IPV6, Type::STREAM, None).unwrap();
        client.set_only_v6(false).unwrap();
        let mapped = SocketAddr::new("::ffff:127.0.0.1".parse().unwrap(), server.local_addr().unwrap().port());
        client.connect(&mapped.into()).unwrap();
        let port = client.local_addr().unwrap().as_socket().unwrap().port();

        let found = super::scan().into_iter().find(|s| s.tcp && s.port == port && s.pid == std::process::id());
        let found = found.expect("socket absente de la table");
        assert_eq!(found.local, "127.0.0.1".parse::<std::net::IpAddr>().unwrap());
        assert!(found.established);
    }
}
