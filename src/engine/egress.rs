//! Sockets de sortie liées à une interface précise.

use std::{io, net::SocketAddr, num::NonZeroU32, time::Duration};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::{TcpSocket, TcpStream, UdpSocket};

fn open(v6: bool, kind: Type, protocol: Protocol, index: u32) -> io::Result<Socket> {
    let socket = Socket::new(if v6 { Domain::IPV6 } else { Domain::IPV4 }, kind, Some(protocol))?;
    bind(&socket, v6, NonZeroU32::new(index).ok_or(io::ErrorKind::InvalidInput)?)?;
    Ok(socket)
}

#[cfg(unix)]
fn bind(socket: &Socket, v6: bool, index: NonZeroU32) -> io::Result<()> {
    if v6 { socket.bind_device_by_index_v6(Some(index)) } else { socket.bind_device_by_index_v4(Some(index)) }
}

#[cfg(windows)]
fn bind(socket: &Socket, v6: bool, index: NonZeroU32) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, setsockopt,
    };
    // IPv4 attend l'index en ordre réseau, IPv6 en ordre machine.
    let (level, option, value) = if v6 {
        (IPPROTO_IPV6, IPV6_UNICAST_IF, index.get())
    } else {
        (IPPROTO_IP, IP_UNICAST_IF, index.get().to_be())
    };
    let status = unsafe {
        setsockopt(socket.as_raw_socket() as _, level, option, (&raw const value).cast(), size_of::<u32>() as i32)
    };
    if status == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

pub async fn tcp(dst: SocketAddr, index: u32) -> io::Result<TcpStream> {
    let socket = open(dst.is_ipv6(), Type::STREAM, Protocol::TCP, index)?;
    socket.set_nonblocking(true)?;
    let stream = TcpSocket::from_std_stream(socket.into()).connect(dst).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

pub async fn udp(dst: SocketAddr, index: u32) -> io::Result<UdpSocket> {
    let socket = open(dst.is_ipv6(), Type::DGRAM, Protocol::UDP, index)?;
    socket.set_nonblocking(true)?;
    let any: SocketAddr = if dst.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }.parse().unwrap();
    socket.bind(&any.into())?;
    let socket = UdpSocket::from_std(socket.into())?;
    socket.connect(dst).await?;
    Ok(socket)
}

/// Relaie un ping IPv4 et renvoie le message ICMP de réponse. Bloquant.
pub fn ping(dst: SocketAddr, index: u32, request: &[u8]) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut socket = open(false, Type::RAW, Protocol::ICMPV4, index)?;
    socket.connect(&dst.into())?;
    socket.send(request)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    let mut buf = [0u8; 2048];
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        socket.set_read_timeout(Some(left))?;
        let n = socket.read(&mut buf)?;
        let header = usize::from(buf[0] & 0xf) * 4;
        let Some(reply) = buf[..n].get(header..) else { continue };
        // Type 0 = réponse ; mêmes identifiant et numéro de séquence.
        if reply.len() >= 8 && reply[0] == 0 && reply[4..8] == request[4..8] {
            return Ok(reply.to_vec());
        }
    }
}
