//  Saved rules, shared by the app and the network extension.

import Foundation

/// BSD name (`en0`), or `anyVPN`.
typealias InterfaceKey = String
/// Path of the `.app` bundle or of the executable.
typealias AppID = String

/// Stands for the first active VPN. `utunN` names change on every connection: a
/// rule must be able to target "the VPN" whatever its number.
let anyVPN: InterfaceKey = "vpn:any"

enum Kind: String, Codable, CaseIterable, Comparable {
    // The order is the preference for the last resort.
    case ethernet, wifi, usbTether, cellular, bluetooth, vpn, other

    static func < (a: Kind, b: Kind) -> Bool {
        allCases.firstIndex(of: a)! < allCases.firstIndex(of: b)!
    }
}

struct KnownInterface: Codable, Equatable {
    var key: InterfaceKey
    var label: String
    var kind: Kind
}

/// How connections are shared when an app has several interfaces.
enum Spread: String, Codable, CaseIterable {
    /// A given server is always reached through the same interface.
    case perServer
    /// Each new connection moves on to the next interface.
    case perConnection
    /// The first available interface in the list is used.
    case priority
}

struct AppRule: Codable, Equatable {
    var name = ""
    var interfaces: [InterfaceKey] = []
    var spread = Spread.perServer
    var fallback: InterfaceKey?
    var killSwitch = false
    var blocked = false

    /// No effect: the app follows the default network.
    var isDefault: Bool { !blocked && interfaces.isEmpty }
}

struct Config: Codable, Equatable {
    /// `nil`: let the system choose.
    var defaultInterface: InterfaceKey?
    var defaultFallback: InterfaceKey?
    var defaultKillSwitch = false
    var rules: [AppID: AppRule] = [:]
    /// Interfaces seen so far. The order also sets their color.
    var known: [KnownInterface] = []
}

// A missing field takes its default value: adding a setting in a future version
// must not make existing rules unreadable.
extension AppRule {
    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        name = try values.decodeIfPresent(String.self, forKey: .name) ?? ""
        interfaces = try values.decodeIfPresent([InterfaceKey].self, forKey: .interfaces) ?? []
        spread = try values.decodeIfPresent(Spread.self, forKey: .spread) ?? .perServer
        fallback = try values.decodeIfPresent(InterfaceKey.self, forKey: .fallback)
        killSwitch = try values.decodeIfPresent(Bool.self, forKey: .killSwitch) ?? false
        blocked = try values.decodeIfPresent(Bool.self, forKey: .blocked) ?? false
    }
}

extension Config {
    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        defaultInterface = try values.decodeIfPresent(InterfaceKey.self, forKey: .defaultInterface)
        defaultFallback = try values.decodeIfPresent(InterfaceKey.self, forKey: .defaultFallback)
        defaultKillSwitch = try values.decodeIfPresent(Bool.self, forKey: .defaultKillSwitch) ?? false
        rules = try values.decodeIfPresent([AppID: AppRule].self, forKey: .rules) ?? [:]
        known = try values.decodeIfPresent([KnownInterface].self, forKey: .known) ?? []
    }
}
