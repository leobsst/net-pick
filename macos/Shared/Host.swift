//  Network interfaces of the Mac.

import Foundation
import Network
import SystemConfiguration

struct Interface: Equatable {
    var key: InterfaceKey
    var index: UInt32
    var label: String
    var kind: Kind
    /// Has a usable address and a way out.
    var online: Bool
    var ipv4: [IPv4Address]
    var ipv6: [IPv6Address]
    var ipv6Internet: Bool
    var received: UInt64 = 0
    var sent: UInt64 = 0

    func supports(v6: Bool) -> Bool { v6 ? ipv6Internet : !ipv4.isEmpty }
}

struct Host: Equatable {
    var interfaces: [Interface] = []
    var systemDefault: InterfaceKey?

    /// Blocking, a few milliseconds, nearly all of it in `SystemNames`.
    static func scan(_ system: SystemNames = SystemNames()) -> Host {
        var found: [String: Interface] = [:]
        var head: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&head) == 0 else { return Host() }
        defer { freeifaddrs(head) }
        for entry in sequence(first: head, next: { $0?.pointee.ifa_next }).compactMap({ $0?.pointee }) {
            let flags = Int32(bitPattern: entry.ifa_flags)
            guard flags & IFF_UP != 0, flags & IFF_LOOPBACK == 0, let address = entry.ifa_addr else { continue }
            let name = String(cString: entry.ifa_name)
            var interface = found[name] ?? Interface(
                key: name, index: if_nametoindex(entry.ifa_name), label: name, kind: .other, online: false, ipv4: [],
                ipv6: [], ipv6Internet: false)
            switch Int32(address.pointee.sa_family) {
            case AF_LINK:
                if let data = entry.ifa_data?.assumingMemoryBound(to: if_data.self).pointee {
                    (interface.received, interface.sent) = (UInt64(data.ifi_ibytes), UInt64(data.ifi_obytes))
                }
            case AF_INET:
                let raw = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { $0.pointee.sin_addr }
                if let ip = IPv4Address(withUnsafeBytes(of: raw) { Data($0) }), !ip.isLinkLocal, ip != .any {
                    interface.ipv4.append(ip)
                }
            case AF_INET6:
                let raw = address.withMemoryRebound(to: sockaddr_in6.self, capacity: 1) { $0.pointee.sin6_addr }
                if let ip = IPv6Address(withUnsafeBytes(of: raw) { Data($0) }), ip.isGlobal || ip.isUniqueLocal {
                    interface.ipv6.append(ip)
                }
            default: break
            }
            found[name] = interface
        }

        let source = defaultSource()
        var host = Host()
        for var interface in found.values where !interface.ipv4.isEmpty || !interface.ipv6.isEmpty {
            let isDefault = source.map(interface.ipv4.contains) ?? false
            (interface.label, interface.kind) = system.describe(interface.key)
            // Without a gateway, a physical card only reaches the local network
            // (virtual machines, direct links…).
            interface.online = interface.kind == .vpn || isDefault || system.gateways.contains(interface.key)
            // A ULA address only gets out through a VPN that translates it.
            interface.ipv6Internet = interface.ipv6.contains { $0.isGlobal || interface.kind == .vpn }
            if isDefault { host.systemDefault = interface.key }
            host.interfaces.append(interface)
        }
        host.interfaces.sort { ($0.kind, $0.label, $0.key) < ($1.kind, $1.label, $1.key) }
        return host
    }

    /// Address the system would use to get out. "Connecting" a UDP socket consults
    /// the routing table without sending a packet; unlike the primary interface
    /// reported by macOS, it accounts for VPNs that add `0.0.0.0/1` instead of
    /// replacing the default route.
    private static func defaultSource() -> IPv4Address? {
        let fd = socket(AF_INET, SOCK_DGRAM, 0)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        var target = sockaddr_in(probeAddress, port: 9)
        var local = sockaddr_in()
        var size = socklen_t(MemoryLayout<sockaddr_in>.size)
        let done = withUnsafePointer(to: &target) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, size) == 0 }
        } && withUnsafeMutablePointer(to: &local) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &size) == 0 }
        }
        return done ? IPv4Address(withUnsafeBytes(of: local.sin_addr) { Data($0) }) : nil
    }

    /// Range reserved for documentation (RFC 5737): it follows the default route
    /// and matches no machine.
    static let probeAddress = IPv4Address("192.0.2.1")!
}

/// What System Settings knows about interfaces: name, type and gateway.
struct SystemNames {
    var gateways: Set<String> = []
    private var names: [String: (label: String, type: String)] = [:]
    private var services: [String: String] = [:]

    private static let kinds: [String: Kind] = [
        kSCNetworkInterfaceTypeIEEE80211 as String: .wifi,
        kSCNetworkInterfaceTypeWWAN as String: .cellular,
        kSCNetworkInterfaceTypeEthernet as String: .ethernet,
    ]

    init() {
        for interface in SCNetworkInterfaceCopyAll() as? [SCNetworkInterface] ?? [] {
            guard let bsd = SCNetworkInterfaceGetBSDName(interface) as String? else { continue }
            names[bsd] = (
                SCNetworkInterfaceGetLocalizedDisplayName(interface) as String? ?? bsd,
                SCNetworkInterfaceGetInterfaceType(interface) as String? ?? "")
        }
        guard let store = SCDynamicStoreCreate(nil, "NetPick" as CFString, nil, nil) else { return }
        let pattern = "State:/Network/Service/[^/]+/IPv4"
        let states = SCDynamicStoreCopyMultiple(store, nil, [pattern] as CFArray) as? [String: [String: Any]] ?? [:]
        for (path, state) in states {
            guard let bsd = state["InterfaceName"] as? String else { continue }
            if state["Router"] != nil { gateways.insert(bsd) }
            let service = path.split(separator: "/")[3]
            let setup = SCDynamicStoreCopyValue(store, "Setup:/Network/Service/\(service)" as CFString)
            services[bsd] = (setup as? [String: Any])?["UserDefinedName"] as? String
        }
    }

    func describe(_ bsd: String) -> (label: String, kind: Kind) {
        let known = names[bsd]
        let text = (known?.label ?? "").lowercased()
        let kind: Kind =
            if ["iphone", "ipad", "android", "rndis"].contains(where: text.contains) {
                .usbTether
            } else if ["utun", "ipsec", "ppp", "tun", "tap"].contains(where: bsd.hasPrefix) {
                .vpn
            } else if ["bridge", "vmenet"].contains(where: bsd.hasPrefix) {
                .other
            } else if text.contains("bluetooth") {
                .bluetooth
            } else {
                known.flatMap { Self.kinds[$0.type] } ?? (bsd.hasPrefix("en") ? .ethernet : .other)
            }
        let label = kind == .vpn ? services[bsd] ?? "VPN (\(bsd))" : known?.label ?? bsd
        return (label, kind)
    }
}

extension IPv6Address {
    var isGlobal: Bool { rawValue[0] & 0xe0 == 0x20 }
}

extension sockaddr_in {
    init(_ address: IPv4Address, port: UInt16) {
        self.init()
        sin_len = UInt8(MemoryLayout<Self>.size)
        sin_family = sa_family_t(AF_INET)
        sin_port = port.bigEndian
        sin_addr = address.rawValue.withUnsafeBytes { $0.loadUnaligned(as: in_addr.self) }
    }
}
