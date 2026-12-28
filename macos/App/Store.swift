//  App state: rules, measurements and preferences.

import AppKit
import Observation

/// Rates in bytes per second.
struct Rate {
    var received = 0.0
    var sent = 0.0
    var total: Double { received + sent }
}

struct AppActivity: Identifiable {
    struct Link: Identifiable {
        var interface: InterfaceKey
        var flows: Int
        /// `nil`: the app has no rule, its traffic isn't measured.
        var measured: (rate: Rate, received: UInt64, sent: UInt64)?
        var id: InterfaceKey { interface }
    }

    var id: AppID
    var name: String
    var links: [Link]
    var refused = 0

    var isActive: Bool { links.contains { $0.flows > 0 } }
    var rate: Rate? {
        let rates = links.compactMap(\.measured?.rate)
        return rates.isEmpty ? nil : rates.reduce(into: Rate()) {
            $0.received += $1.received
            $0.sent += $1.sent
        }
    }
}

private extension [AppActivity.Link] {
    /// A single line per interface.
    mutating func merge(_ link: AppActivity.Link) {
        if let index = firstIndex(where: { $0.interface == link.interface }) {
            self[index].flows += link.flows
        } else {
            append(link)
        }
    }
}

struct Measures {
    var host = Host()
    /// One value per second, the latest at the end.
    var history: [InterfaceKey: [Rate]] = [:]
    /// Number of measurements since launch.
    var ticks = 0
}

@MainActor @Observable
final class Store {
    /// 15 minutes at one measurement per second.
    private static let historyLength = 900

    let proxy = ProxyController()
    let preferences = Preferences()
    let updater = Updater()
    private(set) var config = Config()
    /// Latest measurements shown on screen.
    private(set) var measures = Measures()
    private(set) var activity: [AppID: AppActivity] = [:]
    private(set) var installed: [AppID] = []
    var page = Page.overview
    var chartRange = ChartRange.minute
    var selectedApp: AppID?
    var problem: String?

    /// With the window hidden, only per-interface rates are still collected, and
    /// nothing is redrawn.
    @ObservationIgnored var isWindowVisible = false
    @ObservationIgnored private var latest = Measures()
    @ObservationIgnored private var names = SystemNames()
    @ObservationIgnored private var direct: [DirectLink] = []
    @ObservationIgnored private var lastReport: (at: ContinuousClock.Instant, usage: UsageReport)?
    @ObservationIgnored private var lastScan: ContinuousClock.Instant?

    private static let file = URL.applicationSupportDirectory.appending(path: "NetPick/rules.json")

    init() {
        load()
        proxy.onExternalStop = { [preferences] in preferences.rulesActive = false }
    }

    // MARK: Rules

    func edit(_ change: (inout Config) -> Void) {
        var next = config
        change(&next)
        // A rule with no effect isn't worth keeping.
        next.rules = next.rules.filter { !$0.value.isDefault }
        guard next != config else { return }
        config = next
        save()
        Task { await proxy.push(next) }
    }

    func editRule(_ app: AppID, _ change: (inout AppRule) -> Void) {
        edit {
            var rule = $0.rules[app] ?? AppRule(name: name(of: app))
            change(&rule)
            $0.rules[app] = rule
        }
    }

    private func load() {
        do {
            config = try JSONDecoder().decode(Config.self, from: Data(contentsOf: Self.file))
        } catch CocoaError.fileReadNoSuchFile {
            return
        } catch {
            // Don't overwrite rules another version could read.
            let copy = Self.file.deletingLastPathComponent().appending(path: "rules-unreadable.json")
            try? Data(contentsOf: Self.file).write(to: copy)
            problem = String(localized: "Your saved rules can’t be read. A copy was kept in \(copy.path).")
        }
    }

    private func save() {
        do {
            let folder = Self.file.deletingLastPathComponent()
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            try encoder.encode(config).write(to: Self.file, options: .atomic)
        } catch {
            problem = String(localized: "Your rules couldn’t be saved: \(error.localizedDescription)")
        }
    }

    // MARK: Activation

    var isActive: Bool {
        get { proxy.isBusy }
        set {
            preferences.rulesActive = newValue
            newValue ? proxy.start(config) : proxy.stop()
        }
    }

    // MARK: Update

    /// The rules stop while the app is replaced. The new version turns them back
    /// on, from the user's last choice.
    func installUpdate() async {
        let wasActive = isActive
        await updater.install {
            if isActive { await proxy.stopAndWait() }
        } resume: {
            if wasActive { proxy.start(config) }
        }
    }

    // MARK: Measurements

    func run() async {
        if await proxy.isStillRunning() || preferences.rulesActive { isActive = true }
        Task { await updater.run(preferences) }
        Task { installed = await Task.detached { InstalledApps.list() }.value }
        while !Task.isCancelled {
            let known = isWindowVisible || latest.ticks.isMultiple(of: 10) ? nil : names
            let withSockets = isWindowVisible && latest.ticks.isMultiple(of: 2)
            let (host, names, links) = await Task.detached {
                let names = known ?? SystemNames()
                let host = Host.scan(names)
                return (host, names, withSockets ? SocketScanner.scan(host) : nil)
            }.value
            self.names = names
            if let links { direct = links }
            measure(host)
            if isWindowVisible {
                measures = latest
                mergeActivity(await proxy.usage() ?? [:])
            }
            try? await Task.sleep(for: .seconds(1))
        }
    }

    private func measure(_ next: Host) {
        let now = ContinuousClock.now
        let elapsed = lastScan.map { max((now - $0) / .seconds(1), 0.1) }
        let before = Dictionary(uniqueKeysWithValues: latest.host.interfaces.map { ($0.key, $0) })
        for interface in next.interfaces where latest.history[interface.key] == nil {
            latest.history[interface.key] = []
        }
        for key in latest.history.keys {
            // A rate is computed between two readings.
            guard let elapsed else { break }
            var rate = Rate()
            if let old = before[key], let new = next.interfaces.first(where: { $0.key == key }) {
                rate.received = Double(bytesMoved(from: old.received, to: new.received)) / elapsed
                rate.sent = Double(bytesMoved(from: old.sent, to: new.sent)) / elapsed
            }
            latest.history[key]!.append(rate)
            if latest.history[key]!.count > Self.historyLength { latest.history[key]!.removeFirst() }
        }
        (latest.host, lastScan) = (next, now)
        latest.ticks += 1
        rememberInterfaces()
    }

    /// An unplugged interface stays available and keeps its color.
    private func rememberInterfaces() {
        edit { config in
            for interface in latest.host.interfaces {
                let seen = KnownInterface(key: interface.key, label: interface.label, kind: interface.kind)
                if let index = config.known.firstIndex(where: { $0.key == seen.key }) {
                    config.known[index] = seen
                } else if let index = config.known.firstIndex(where: { isForgettable($0, in: config) }), seen.kind == .vpn {
                    // A VPN changes name on every connection: take the old one's
                    // place instead of running out of colors.
                    config.known[index] = seen
                } else {
                    config.known.append(seen)
                }
            }
        }
    }

    private func isForgettable(_ interface: KnownInterface, in config: Config) -> Bool {
        let used = config.rules.values.contains { $0.interfaces.contains(interface.key) || $0.fallback == interface.key }
        return interface.kind == .vpn && !used && ![config.defaultInterface, config.defaultFallback].contains(interface.key)
            && !latest.host.interfaces.contains { $0.key == interface.key }
    }

    private func mergeActivity(_ report: UsageReport) {
        let now = ContinuousClock.now
        let elapsed = lastReport.map { max((now - $0.at) / .seconds(1), 0.1) }
        var next: [AppID: AppActivity] = [:]
        for (id, usage) in report {
            let links = usage.links.sorted { $0.key < $1.key }.map { key, link in
                var rate = Rate()
                if let elapsed, let old = lastReport?.usage[id]?.links[key], link.received >= old.received, link.sent >= old.sent {
                    rate.received = Double(link.received - old.received) / elapsed
                    rate.sent = Double(link.sent - old.sent) / elapsed
                }
                return AppActivity.Link(
                    interface: key, flows: link.flows, measured: (rate, link.received, link.sent))
            }
            next[id] = AppActivity(id: id, name: usage.name, links: links, refused: usage.refused)
        }
        // A relayed app's traffic also shows in its sockets, but with the
        // original interface: the extension is right.
        for link in direct where report[link.app]?.links.values.contains(where: { $0.flows > 0 }) != true {
            next[link.app, default: AppActivity(id: link.app, name: link.name, links: [])].links
                .merge(AppActivity.Link(interface: link.interface, flows: link.flows))
        }
        (activity, lastReport) = (next, (now, report))
    }

    // MARK: Navigation

    func showRule(of app: AppID) { (selectedApp, page) = (app, .applications) }

    // MARK: Reading

    var host: Host { measures.host }

    func rate(of key: InterfaceKey) -> Rate { measures.history[key]?.last ?? Rate() }

    func isOnline(_ key: InterfaceKey) -> Bool {
        host.interfaces.contains { $0.online && (key == anyVPN ? $0.kind == .vpn : $0.key == key) }
    }

    func kind(of key: InterfaceKey) -> Kind {
        key == anyVPN ? .vpn : config.known.first { $0.key == key }?.kind ?? .other
    }

    func label(of key: InterfaceKey) -> String {
        key == anyVPN ? String(localized: "Any VPN") : config.known.first { $0.key == key }?.label ?? key
    }

    func name(of app: AppID) -> String {
        AppAppearance.of(app).name ?? config.rules[app]?.name ?? activity[app]?.name ?? AppIdentity(path: app).name
    }

    /// Interfaces offered in a rule. Old VPN names only stay if `keep` still
    /// uses them.
    func choices(keeping keep: [InterfaceKey] = []) -> [InterfaceKey] {
        let known = config.known.filter { $0.kind != .vpn || isOnline($0.key) }.sorted { $0.kind < $1.kind }.map(\.key)
        return known + [anyVPN] + keep.filter { $0 != anyVPN && !known.contains($0) }
    }
}

enum InstalledApps {
    static func list() -> [AppID] {
        let folders = [URL(filePath: "/Applications"), URL(filePath: "/System/Applications"), .homeDirectory.appending(path: "Applications")]
        return folders.flatMap { collect($0, depth: 1) }
    }

    private static func collect(_ folder: URL, depth: Int) -> [AppID] {
        let entries = try? FileManager.default.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: [.isDirectoryKey])
        return (entries ?? []).flatMap { entry -> [AppID] in
            // Not `skipsHiddenFiles`: Safari's shortcut is hidden.
            if entry.lastPathComponent.hasPrefix(".") { return [] }
            if entry.pathExtension == "app" { return [AppIdentity(url: entry).id] }
            let isFolder = (try? entry.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
            return depth > 0 && isFolder ? collect(entry, depth: depth - 1) : []
        }
    }
}

extension AppIdentity {
    init(url: URL) {
        let path = url.path(percentEncoded: false)
        self.init(path: path.hasSuffix("/") ? String(path.dropLast()) : path)
    }
}
