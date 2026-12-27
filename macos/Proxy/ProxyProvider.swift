//  Network extension: macOS hands it every new connection along with the app it
//  comes from. Those covered by a rule are reopened through the chosen interface;
//  the others stay with the system.

import Network
import NetworkExtension
import OSLog
import SystemConfiguration

let log = Logger(subsystem: Identifiers.proxy, category: "proxy")

/// All state is read and changed on `queue` only.
final class ProxyProvider: NETransparentProxyProvider, NEAppProxyUDPFlowHandling, @unchecked Sendable {
    private let queue = DispatchQueue(label: Identifiers.proxy)
    private let ledger = Ledger()
    private var policy = Policy(config: Config(), host: Host())
    private var relays: [ObjectIdentifier: any Relay] = [:]
    private var identities: [Data: AppIdentity?] = [:]
    private var store: SCDynamicStore?
    private let monitor = nw_path_monitor_create()
    private var systemInterfaces: [String: nw_interface_t] = [:]
    private var turn = 0

    // MARK: Lifecycle

    override func startProxy(options: [String: Any]?, completionHandler: @escaping @Sendable (Error?) -> Void) {
        queue.sync {
            let sent = (options?[Identifiers.configOption] as? Data).flatMap { try? JSONDecoder().decode(Config.self, from: $0) }
            // No options: the system restarted the extension on its own.
            apply(sent ?? SavedConfig.load() ?? Config())
            watchNetwork()
        }
        let settings = NETransparentProxyNetworkSettings(tunnelRemoteAddress: "127.0.0.1")
        settings.includedNetworkRules = [rule(for: nil, prefix: 0)]
        settings.excludedNetworkRules = LocalNetworks.all.map { rule(for: $0.address, prefix: $0.prefix) }
        setTunnelNetworkSettings(settings) { error in
            log.notice("start: \(error.map(String.init(describing:)) ?? "ready", privacy: .public)")
            completionHandler(error)
        }
    }

    override func stopProxy(with reason: NEProviderStopReason, completionHandler: @escaping () -> Void) {
        log.notice("stop, reason \(reason.rawValue)")
        queue.sync {
            store = nil
            nw_path_monitor_cancel(monitor)
            relays.values.forEach { $0.cut() }
        }
        completionHandler()
    }

    private func rule(for address: IPAddress?, prefix: Int) -> NENetworkRule {
        let endpoint: NWEndpoint? =
            switch address {
            case let ip as IPv4Address: .hostPort(host: .ipv4(ip), port: 0)
            case let ip as IPv6Address: .hostPort(host: .ipv6(ip), port: 0)
            default: nil
            }
        return NENetworkRule(
            remoteNetworkEndpoint: endpoint, remotePrefix: prefix, localNetworkEndpoint: nil, localPrefix: 0,
            protocol: .any, direction: .outbound)
    }

    // MARK: Messages from the app

    override func handleAppMessage(_ messageData: Data, completionHandler: (@Sendable (Data?) -> Void)?) {
        queue.async { [self] in
            switch try? JSONDecoder().decode(ProxyRequest.self, from: messageData) {
            case .config(let config): apply(config)
            case .usage: break
            case nil: log.error("unreadable message")
            }
            completionHandler?(try? JSONEncoder().encode(ledger.report))
        }
    }

    private func apply(_ config: Config) {
        SavedConfig.save(config)
        policy.config = config
        refresh()
    }

    // MARK: Network changes

    private func watchNetwork() {
        nw_path_monitor_set_queue(monitor, queue)
        nw_path_monitor_set_update_handler(monitor) { [weak self] path in
            var found: [String: nw_interface_t] = [:]
            nw_path_enumerate_interfaces(path) {
                found[String(cString: nw_interface_get_name($0))] = $0
                return true
            }
            self?.systemInterfaces = found
        }
        nw_path_monitor_start(monitor)

        var context = SCDynamicStoreContext(
            version: 0, info: Unmanaged.passUnretained(self).toOpaque(), retain: nil, release: nil, copyDescription: nil)
        let changed: SCDynamicStoreCallBack = { _, _, info in
            Unmanaged<ProxyProvider>.fromOpaque(info!).takeUnretainedValue().refresh()
        }
        store = SCDynamicStoreCreate(nil, "NetPick" as CFString, changed, &context)
        guard let store else { return log.error("network changes not tracked") }
        SCDynamicStoreSetNotificationKeys(store, nil, ["State:/Network/(Global|Interface|Service)/.*IPv[46]"] as CFArray)
        SCDynamicStoreSetDispatchQueue(store, queue)
    }

    private func refresh() {
        policy.host = Host.scan()
        for index in policy.host.interfaces.indices {
            // The app, outside the sandbox, knows interface types better.
            let key = policy.host.interfaces[index].key
            guard let known = policy.config.known.first(where: { $0.key == key }) else { continue }
            policy.host.interfaces[index].kind = known.kind
        }
        // A connection that no longer complies is closed: the app reconnects, this
        // time through the right interface.
        relays.values.filter { !$0.isAllowed(by: policy) }.forEach { $0.cut() }
    }

    // MARK: New connections

    override func handleNewFlow(_ flow: NEAppProxyFlow) -> Bool {
        guard let flow = flow as? NEAppProxyTCPFlow else { return false }
        return accept(flow) { TCPRelay(flow: flow, app: $0, context: context) }
    }

    func handleNewUDPFlow(_ flow: NEAppProxyUDPFlow, initialRemoteFlowEndpoint remoteEndpoint: NWEndpoint) -> Bool {
        accept(flow) { UDPRelay(flow: flow, app: $0, context: context) }
    }

    /// `false` gives the connection back to the system.
    private func accept(_ flow: NEAppProxyFlow, relay: (AppIdentity?) -> any Relay) -> Bool {
        queue.sync {
            let app = identify(flow.metaData.sourceAppAuditToken)
            switch policy.decide(app, v6: false, seed: { _ in 0 }) {
            case .system: return false
            case .block:
                ledger.refuse(app)
                flow.close(.refused)
            case .use, .refuse:
                let relay = relay(app)
                relays[ObjectIdentifier(relay)] = relay
                relay.start()
            }
            return true
        }
    }

    private func identify(_ token: Data?) -> AppIdentity? {
        guard let token, token.count == MemoryLayout<audit_token_t>.size else { return nil }
        // The token changes with every process, even when a PID is reused.
        if let known = identities[token] { return known }
        let app = AppIdentity(pid: audit_token_to_pid(token.withUnsafeBytes { $0.loadUnaligned(as: audit_token_t.self) }))
        if identities.count > 1000 { identities.removeAll() }
        identities[token] = .some(app)
        return app
    }

    private var context: RelayContext {
        RelayContext(
            queue: queue, ledger: ledger,
            decide: { [unowned self] app, host in
                let v6 = if case .ipv6 = host { true } else { false }
                return policy.decide(app, v6: v6) { spread in
                    switch spread {
                    case .priority: return 0
                    case .perServer: return stableHash("\(host)")
                    case .perConnection:
                        turn += 1
                        return turn
                    }
                }
            },
            systemInterface: { [unowned self] in systemInterfaces[$0] },
            ended: { [unowned self] in relays[ObjectIdentifier($0)] = nil })
    }
}

/// FNV-1a. `Hasher` changes on every launch: servers would switch interface.
private func stableHash(_ text: String) -> Int {
    Int(truncatingIfNeeded: text.utf8.reduce(0xcbf2_9ce4_8422_2325 as UInt64) { ($0 ^ UInt64($1)) &* 0x100_0000_01b3 } >> 1)
}

extension NEAppProxyFlow {
    func close(_ reason: NEAppProxyFlowError.Code) {
        let error = NEAppProxyFlowError(reason)
        closeReadWithError(error)
        closeWriteWithError(error)
    }
}

/// Last rules received, for a restart without the app.
private enum SavedConfig {
    private static let url = URL.applicationSupportDirectory.appending(path: "rules.json")

    static func load() -> Config? {
        (try? Data(contentsOf: url)).flatMap { try? JSONDecoder().decode(Config.self, from: $0) }
    }

    static func save(_ config: Config) {
        do {
            try FileManager.default.createDirectory(at: .applicationSupportDirectory, withIntermediateDirectories: true)
            try JSONEncoder().encode(config).write(to: url, options: .atomic)
        } catch {
            log.error("rules not saved: \(error, privacy: .public)")
        }
    }
}
