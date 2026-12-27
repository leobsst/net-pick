//  Messages between the app and the network extension.

import Foundation

enum ProxyRequest: Codable {
    case config(Config)
    case usage
}

/// Traffic relayed by the extension since it started.
struct AppUsage: Codable, Equatable {
    struct Link: Codable, Equatable {
        var received: UInt64 = 0
        var sent: UInt64 = 0
        /// Current connections.
        var flows = 0
    }

    var name: String
    var links: [InterfaceKey: Link] = [:]
    /// Connections refused by a rule.
    var refused = 0
}

typealias UsageReport = [AppID: AppUsage]

enum Identifiers {
    static let proxy = "app.netpick.desktop.proxy"
    /// Key of the rules in the extension's start options.
    static let configOption = "config"
}
