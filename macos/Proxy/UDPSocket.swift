import Foundation
import Network

/// UDP socket bound to an interface, open to all peers.
final class UDPSocket {
    private let descriptor: Int32
    private let v6: Bool
    private let source: any DispatchSourceRead

    /// `interface` 0: left to the system. `receive` is called on `queue`.
    init?(interface: UInt32, v6: Bool, queue: DispatchQueue, receive: @escaping ([(Data, NWEndpoint)]) -> Void) {
        let descriptor = socket(v6 ? AF_INET6 : AF_INET, SOCK_DGRAM, 0)
        guard descriptor >= 0 else { return nil }
        var index = interface
        let bound = interface == 0 || setsockopt(
            descriptor, v6 ? IPPROTO_IPV6 : IPPROTO_IP, v6 ? IPV6_BOUND_IF : IP_BOUND_IF, &index,
            socklen_t(MemoryLayout.size(ofValue: index))) == 0
        // Never fall back to an unbound socket: that would be a leak.
        guard bound, fcntl(descriptor, F_SETFL, O_NONBLOCK) == 0 else {
            Darwin.close(descriptor)
            return nil
        }
        (self.descriptor, self.v6) = (descriptor, v6)
        source = DispatchSource.makeReadSource(fileDescriptor: descriptor, queue: queue)
        source.setEventHandler {
            let datagrams = Self.drain(descriptor)
            if !datagrams.isEmpty { receive(datagrams) }
        }
        source.setCancelHandler { Darwin.close(descriptor) }
        source.resume()
    }

    deinit { source.cancel() }

    func close() { source.cancel() }

    /// False if the interface can't reach this address.
    func send(_ data: Data, to host: NWEndpoint.Host, port: NWEndpoint.Port) -> Bool {
        guard !source.isCancelled, host.isIPv6 == v6, var address = sockaddr_storage(host, port: port.rawValue) else { return false }
        let size = socklen_t(address.ss_len)
        let sent = data.withUnsafeBytes { bytes in
            withUnsafePointer(to: &address) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    sendto(descriptor, bytes.baseAddress, bytes.count, 0, $0, size)
                }
            }
        }
        // Queue full or datagram too large: an ordinary loss in UDP.
        return sent >= 0 || ![ENETUNREACH, EHOSTUNREACH, ENETDOWN, EADDRNOTAVAIL].contains(errno)
    }

    private static func drain(_ descriptor: Int32) -> [(Data, NWEndpoint)] {
        var datagrams: [(Data, NWEndpoint)] = []
        var buffer = [UInt8](repeating: 0, count: 65536)
        // Limit: give the other connections a turn.
        while datagrams.count < 64 {
            var address = sockaddr_storage()
            var size = socklen_t(MemoryLayout.size(ofValue: address))
            let (length, peer) = withUnsafeMutablePointer(to: &address) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    (recvfrom(descriptor, &buffer, buffer.count, 0, $0, &size), NWEndpoint($0))
                }
            }
            guard length >= 0 else { break }
            if let peer { datagrams.append((Data(buffer.prefix(length)), peer)) }
        }
        return datagrams
    }
}

extension NWEndpoint.Host {
    init?(_ address: UnsafePointer<sockaddr>) {
        switch Int32(address.pointee.sa_family) {
        case AF_INET:
            let raw = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { $0.pointee.sin_addr }
            guard let ip = IPv4Address(withUnsafeBytes(of: raw) { Data($0) }) else { return nil }
            self = .ipv4(ip)
        case AF_INET6:
            let raw = address.withMemoryRebound(to: sockaddr_in6.self, capacity: 1) { $0.pointee.sin6_addr }
            guard let ip = IPv6Address(withUnsafeBytes(of: raw) { Data($0) }) else { return nil }
            self = .ipv6(ip)
        default: return nil
        }
    }
}

extension NWEndpoint {
    fileprivate init?(_ address: UnsafePointer<sockaddr>) {
        guard let host = Host(address) else { return nil }
        // The port is in the same place for both families.
        let port = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { UInt16(bigEndian: $0.pointee.sin_port) }
        self = .hostPort(host: host, port: Port(rawValue: port) ?? .any)
    }
}

extension sockaddr_storage {
    fileprivate init?(_ host: NWEndpoint.Host, port: UInt16) {
        self.init()
        switch host {
        case .ipv4(let ip):
            withUnsafeMutableBytes(of: &self) { $0.storeBytes(of: sockaddr_in(ip, port: port), as: sockaddr_in.self) }
        case .ipv6(let ip):
            var address = sockaddr_in6()
            address.sin6_len = UInt8(MemoryLayout<sockaddr_in6>.size)
            address.sin6_family = sa_family_t(AF_INET6)
            address.sin6_port = port.bigEndian
            address.sin6_addr = ip.rawValue.withUnsafeBytes { $0.loadUnaligned(as: in6_addr.self) }
            withUnsafeMutableBytes(of: &self) { $0.storeBytes(of: address, as: sockaddr_in6.self) }
        default: return nil
        }
    }
}
