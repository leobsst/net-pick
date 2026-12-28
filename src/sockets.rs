//! Table of the host's sockets: who owns which port, and through which address.

use std::net::IpAddr;

#[derive(Clone, Copy, Debug)]
pub struct Sock {
    pub tcp: bool,
    pub local: IpAddr,
    pub port: u16,
    pub pid: u32,
    pub established: bool,
}

/// Visible TCP and UDP sockets. Without privileges, macOS only shows those of the
/// current user.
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
        // Process ended or protected, socket closed: move on to the next one.
        let Ok(process) = pidinfo::<BSDInfo>(pid as i32, 0) else { continue };
        // Margin for the files opened between the two calls.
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
    // SAFETY: `soi_kind` tells which member of the union the kernel filled. A TCP
    // socket being closed may only be of the `In` kind.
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

/// `insi_vflag`, not the socket family: a dual-stack IPv6 socket that speaks IPv4
/// (Java, Go...) stores its address in IPv4 form.
#[cfg(target_os = "macos")]
fn local_addr(info: &libproc::net_info::InSockInfo) -> IpAddr {
    use std::net::{Ipv4Addr, Ipv6Addr};
    const INI_IPV4: u8 = 0x1;
    // SAFETY: both members are plain bytes, always initialized.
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
        // A dual-stack socket shows its IPv4 addresses in `::ffff:` form.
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

    /// Java and Go open IPv6 sockets even to speak IPv4. If they were misread, the
    /// app would be unknown and escape its rule.
    #[test]
    fn a_dual_stack_socket_is_listed_with_its_ipv4_address() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Socket::new(Domain::IPV6, Type::STREAM, None).unwrap();
        client.set_only_v6(false).unwrap();
        let mapped = SocketAddr::new("::ffff:127.0.0.1".parse().unwrap(), server.local_addr().unwrap().port());
        client.connect(&mapped.into()).unwrap();
        let port = client.local_addr().unwrap().as_socket().unwrap().port();

        let found = super::scan().into_iter().find(|s| s.tcp && s.port == port && s.pid == std::process::id());
        let found = found.expect("socket missing from the table");
        assert_eq!(found.local, "127.0.0.1".parse::<std::net::IpAddr>().unwrap());
        assert!(found.established);
    }
}
