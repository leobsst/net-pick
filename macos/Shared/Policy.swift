//  Routing decision: pure functions, no system access.
//
//  A policy is a series of tiers. The first tier with an available interface is
//  "active"; the next ones are only used if the connection fails. With the kill
//  switch, the series stops before the interfaces the user didn't choose.

struct Exit: Equatable {
    var key: InterfaceKey
    var index: UInt32
    /// Belongs to the active tier (false for a fallback).
    var primary: Bool
}

enum Verdict: Equatable {
    /// No rule applies: NetPick leaves the connection alone.
    case system
    case use([Exit])
    /// No allowed interface is available, or the app is blocked.
    case block
    /// The active interface doesn't handle this address family. Refuse rather than
    /// go elsewhere: the app retries over IPv4 and nothing leaks.
    case refuse
}

struct Policy {
    var config: Config
    var host: Host

    func rule(for app: AppIdentity?) -> AppRule? {
        // A rule can target a specific executable rather than its app.
        app.flatMap { app in
            [app.executable, app.id].lazy.compactMap { config.rules[$0] }.first { !$0.isDefault }
        }
    }

    /// Process not found while an app is protected: the connection may be its own,
    /// better to refuse.
    private func isSuspect(_ app: AppIdentity?) -> Bool {
        app == nil && config.rules.values.contains { !$0.isDefault && ($0.killSwitch || $0.blocked) }
    }

    /// `seed` picks the starting interface when there are several.
    func decide(_ app: AppIdentity?, v6: Bool, seed: (Spread) -> Int) -> Verdict {
        if isSuspect(app) { return .block }
        let rule = rule(for: app)
        if rule == nil, config.defaultInterface == nil { return .system }

        var spread = Spread.priority
        var tiers: [[Interface]]
        if let rule {
            if rule.blocked { return .block }
            spread = rule.spread
            tiers = [rule.interfaces.compactMap(resolve), [rule.fallback.flatMap(resolve)].compactMap { $0 }]
            if !rule.killSwitch { tiers += defaultTiers }
        } else {
            tiers = defaultTiers
        }

        guard let first = tiers.firstIndex(where: { !$0.isEmpty }) else { return .block }
        let active = tiers[first].filter { $0.supports(v6: v6) }
        if active.isEmpty { return .refuse }
        let shift = seed(spread) % active.count
        let backups = tiers[(first + 1)...].joined().filter { $0.supports(v6: v6) }

        var exits: [Exit] = []
        for (interface, primary) in (active[shift...] + active[..<shift]).map({ ($0, true) }) + backups.map({ ($0, false) })
        where !exits.contains(where: { $0.index == interface.index }) {
            exits.append(Exit(key: interface.key, index: interface.index, primary: primary))
        }
        return .use(exits)
    }

    /// Does an open connection still comply after a change?
    /// `degraded`: made on a fallback because the active tier didn't respond.
    func allows(_ app: AppIdentity?, v6: Bool, index: UInt32, degraded: Bool) -> Bool {
        guard case .use(let exits) = decide(app, v6: v6, seed: { _ in 0 }) else { return false }
        return exits.contains { $0.index == index && ($0.primary || degraded) }
    }

    private func resolve(_ key: InterfaceKey) -> Interface? {
        host.interfaces.first { $0.online && (key == anyVPN ? $0.kind == .vpn : $0.key == key) }
    }

    private var defaultTiers: [[Interface]] {
        let main = (config.defaultInterface ?? host.systemDefault).flatMap(resolve)
        let fallback = config.defaultFallback.flatMap(resolve)
        var tiers = [[main].compactMap { $0 }, [fallback].compactMap { $0 }]
        // Without an imposed default interface, the general kill switch is moot.
        if config.defaultInterface == nil || !config.defaultKillSwitch {
            tiers.append(host.interfaces.filter(\.online).sorted { $0.kind < $1.kind })
        }
        return tiers
    }
}
