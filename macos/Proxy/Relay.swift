//  What the TCP and UDP relays share.

import Foundation
import Network

/// NetworkExtension still has its own `NWEndpoint`, deprecated by Apple.
typealias NWEndpoint = Network.NWEndpoint

/// An app connection relayed by NetPick. Everything happens on
/// `RelayContext.queue`.
protocol Relay: AnyObject {
    func start()
    func cut()
    func isAllowed(by policy: Policy) -> Bool
}

struct RelayContext {
    var queue: DispatchQueue
    var ledger: Ledger
    var decide: (AppIdentity?, NWEndpoint.Host) -> Verdict
    /// Interface in the form the extension must report to macOS.
    var systemInterface: (InterfaceKey) -> nw_interface_t?
    var ended: (any Relay) -> Void
}

/// Outgoing interface of an open connection.
struct Route: Hashable {
    var key: InterfaceKey
    var index: UInt32
    var v6: Bool
    /// Made on a fallback because the wanted interface didn't respond.
    var degraded: Bool
}

/// Volumes and connections per app and per interface.
final class Ledger {
    private(set) var report: UsageReport = [:]

    func opened(_ app: AppIdentity?, _ key: InterfaceKey) { update(app, key) { $0.flows += 1 } }
    func closed(_ app: AppIdentity?, _ key: InterfaceKey) { update(app, key) { $0.flows -= 1 } }

    func moved(_ app: AppIdentity?, _ key: InterfaceKey, received: Int = 0, sent: Int = 0) {
        update(app, key) {
            $0.received += UInt64(received)
            $0.sent += UInt64(sent)
        }
    }

    func refuse(_ app: AppIdentity?) { entry(app) { $0.refused += 1 } }

    private func update(_ app: AppIdentity?, _ key: InterfaceKey, _ change: (inout AppUsage.Link) -> Void) {
        entry(app) { change(&$0.links[key, default: AppUsage.Link()]) }
    }

    private func entry(_ app: AppIdentity?, _ change: (inout AppUsage) -> Void) {
        change(&report[app?.id ?? "", default: AppUsage(name: app?.name ?? "Processus inconnu")])
    }
}

extension NWEndpoint.Host {
    /// Address, without the IPv6 detour of dual-stack sockets.
    var unmapped: Self {
        if case .ipv6(let ip) = self, let inner = ip.asIPv4 { .ipv4(inner) } else { self }
    }

    var isLocal: Bool {
        switch self {
        case .ipv4(let ip): LocalNetworks.contains(ip)
        case .ipv6(let ip): LocalNetworks.contains(ip)
        default: false
        }
    }

    var isIPv6: Bool { if case .ipv6 = self { true } else { false } }
}
