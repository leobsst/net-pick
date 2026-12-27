//  Networks left to the system, with or without a rule: they can't be reached
//  through any interface but their own.

import Foundation
import Network

enum LocalNetworks {
    static let all: [(address: IPAddress, prefix: Int)] = [
        (IPv4Address("10.0.0.0")!, 8),
        (IPv4Address("172.16.0.0")!, 12),
        (IPv4Address("192.168.0.0")!, 16),
        (IPv4Address("169.254.0.0")!, 16),
        (IPv4Address("127.0.0.0")!, 8),
        (IPv4Address("100.64.0.0")!, 10),  // carriers and Tailscale
        (IPv4Address("192.0.2.0")!, 24),  // documentation, see Host.probeAddress
        (IPv4Address("224.0.0.0")!, 4),  // multicast
        (IPv4Address("255.255.255.255")!, 32),
        (IPv6Address("::1")!, 128),
        (IPv6Address("fc00::")!, 7),
        (IPv6Address("fe80::")!, 10),
        (IPv6Address("ff00::")!, 8),
    ]

    static func contains(_ address: IPAddress) -> Bool {
        let bytes = [UInt8](address.rawValue)
        return all.contains { network, prefix in
            let base = [UInt8](network.rawValue)
            guard base.count == bytes.count else { return false }
            return bytes.indices.allSatisfy { index in
                let bits = min(max(prefix - index * 8, 0), 8)
                let mask = UInt8(truncatingIfNeeded: 0xff00 >> bits)
                return (bytes[index] ^ base[index]) & mask == 0
            }
        }
    }
}
