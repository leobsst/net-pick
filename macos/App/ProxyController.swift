//  Installs the network extension, starts it and talks to it.

import Network
import NetworkExtension
import Observation
import Synchronization
import SystemExtensions

@MainActor @Observable
final class ProxyController: NSObject {
    enum Phase: Equatable {
        case stopped
        case starting
        /// macOS is waiting for the user's approval in System Settings.
        case awaitingApproval
        /// The rules turn on as soon as the Mac is online.
        case awaitingNetwork
        case running
        case failed(String)
    }

    private(set) var phase = Phase.stopped
    /// The user turned NetPick off from System Settings.
    @ObservationIgnored var onExternalStop: () -> Void = {}

    @ObservationIgnored private var manager: NETransparentProxyManager?
    @ObservationIgnored private var installs: [ObjectIdentifier: CheckedContinuation<Void, any Error>] = [:]
    /// Changes with every requested start or stop: a start in progress can tell
    /// it was abandoned.
    @ObservationIgnored private var attempt = 0
    @ObservationIgnored private var wanted = false
    @ObservationIgnored private var retried = false
    /// The connection has been under way: `disconnected` is then no longer the
    /// idle state of a configuration just saved, but a stop.
    @ObservationIgnored private var launched = false
    @ObservationIgnored private var latest = Config()

    override init() {
        super.init()
        NotificationCenter.default.addObserver(
            self, selector: #selector(statusChanged), name: .NEVPNStatusDidChange, object: nil)
    }

    var isBusy: Bool {
        switch phase {
        case .starting, .awaitingApproval, .awaitingNetwork, .running: true
        case .stopped, .failed: false
        }
    }

    private var status: NEVPNStatus { manager?.connection.status ?? .invalid }

    // MARK: Start and stop

    func start(_ config: Config) {
        guard !isBusy else { return }
        attempt += 1
        (latest, wanted, retried, phase) = (config, true, false, .starting)
        let mine = attempt
        Task {
            do {
                try await installExtension()
                try await connect(mine)
            } catch {
                if mine == attempt { fail(error) }
            }
        }
    }

    func stop() {
        attempt += 1
        (wanted, phase) = (false, .stopped)
        manager?.connection.stopVPNTunnel()
    }

    func stopAndWait() async {
        stop()
        // Don't hold up quitting the app if macOS is slow.
        for _ in 0..<30 where status != .disconnected && status != .invalid {
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    /// The extension outlives a crash of the app.
    func isStillRunning() async -> Bool {
        let found = try? await NETransparentProxyManager.loadAllFromPreferences().first
        if manager == nil { manager = found }
        return status == .connected
    }

    private func connect(_ mine: Int) async throws {
        guard mine == attempt else { return }
        let manager = try await NETransparentProxyManager.loadAllFromPreferences().first ?? NETransparentProxyManager()
        self.manager = manager
        while status == .disconnecting { try await Task.sleep(for: .milliseconds(100)) }
        if status == .connected {
            guard mine == attempt else { return }
            (launched, phase) = (true, .running)
            return await push(latest)
        }
        let settings = NETunnelProviderProtocol()
        settings.providerBundleIdentifier = Identifiers.proxy
        settings.serverAddress = "NetPick"
        manager.protocolConfiguration = settings
        manager.localizedDescription = "NetPick"
        manager.isEnabled = true
        try await manager.saveToPreferences()
        // Without reading it back, starting a new configuration fails.
        try await manager.loadFromPreferences()
        guard mine == attempt else { return }
        let rules = try JSONEncoder().encode(latest)
        try manager.connection.startVPNTunnel(options: [Identifiers.configOption: rules as NSData])
        Task { await confirmLaunch(mine) }
    }

    /// Without a network, macOS gives up within milliseconds: too fast for
    /// `connecting` to be notified, so `follow` can't tell the start failed.
    private func confirmLaunch(_ mine: Int) async {
        while true {
            try? await Task.sleep(for: .seconds(1))
            guard mine == attempt, phase == .starting, !launched else { return }
            if status == .disconnected, let error = await lastDisconnectError(), mine == attempt, !launched {
                return await recover(from: error)
            }
        }
    }

    private func fail(_ error: any Error) {
        attempt += 1
        (wanted, phase) = (false, .failed(Self.explain(error)))
    }

    @objc private nonisolated func statusChanged(_ notification: Notification) {
        // Read here, not in the task: a brief state would be missed.
        guard let status = (notification.object as? NEVPNConnection)?.status else { return }
        Task { @MainActor in await follow(status) }
    }

    private func follow(_ status: NEVPNStatus) async {
        switch status {
        case .connecting, .reasserting:
            launched = true
        case .connected:
            (launched, retried) = (true, false)
            // Not started from here: turned on from System Settings.
            if wanted || self.status == .connected { (wanted, phase) = (true, .running) }
        case .disconnected where launched:
            launched = false
            if wanted { await stoppedUnexpectedly() }
        default: break
        }
    }

    private func stoppedUnexpectedly() async {
        let mine = attempt
        let error = await lastDisconnectError()
        guard mine == attempt, status == .disconnected else { return }
        guard let error else {
            // No error: stop requested in System Settings.
            stop()
            return onExternalStop()
        }
        await recover(from: error)
    }

    private func lastDisconnectError() async -> (any Error)? {
        await withCheckedContinuation { done in
            guard let connection = manager?.connection else { return done.resume(returning: nil) }
            connection.fetchLastDisconnectError { done.resume(returning: $0) }
        }
    }

    /// Tries once more, or as soon as there is a network if that was the cause:
    /// when NetPick opens at login, the Mac often isn't online yet.
    private func recover(from error: any Error) async {
        let isOffline = Self.isOffline(error)
        if !isOffline {
            if retried { return fail(error) }
            retried = true
        }
        // The start that failed may still be watched: this one replaces it.
        attempt += 1
        let mine = attempt
        phase = isOffline ? .awaitingNetwork : .starting
        do {
            try await Task.sleep(for: .seconds(2))
            if isOffline { await Self.networkAvailable() }
            guard mine == attempt else { return }
            phase = .starting
            try await connect(mine)
        } catch {
            if mine == attempt { fail(error) }
        }
    }

    private nonisolated static func networkAvailable() async {
        for await path in NWPathMonitor() where path.status == .satisfied { return }
    }

    private static func isOffline(_ error: any Error) -> Bool {
        let error = error as NSError
        return error.domain == NEVPNConnectionErrorDomain
            && error.code == NEVPNConnectionError.noNetworkAvailable.rawValue
    }

    // MARK: Messages

    func push(_ config: Config) async {
        latest = config
        _ = await send(.config(config))
    }

    func usage() async -> UsageReport? { await send(.usage) }

    private func send(_ request: ProxyRequest) async -> UsageReport? {
        guard phase == .running, let session = manager?.connection as? NETunnelProviderSession,
            let message = try? JSONEncoder().encode(request)
        else { return nil }
        let reply: Data? = await withCheckedContinuation { continuation in
            let once = Once(continuation)
            do {
                try session.sendProviderMessage(message) { once.resume($0) }
            } catch {
                once.resume(nil)
            }
            // An extension stopped mid-exchange never replies.
            Task {
                try? await Task.sleep(for: .seconds(3))
                once.resume(nil)
            }
        }
        return reply.flatMap { try? JSONDecoder().decode(UsageReport.self, from: $0) }
    }
}

/// First reply to arrive; later ones are ignored.
private final class Once: Sendable {
    private let waiting: Mutex<CheckedContinuation<Data?, Never>?>

    init(_ continuation: CheckedContinuation<Data?, Never>) { waiting = Mutex(continuation) }

    func resume(_ value: Data?) {
        let continuation = waiting.withLock { waiting in
            defer { waiting = nil }
            return waiting
        }
        continuation?.resume(returning: value)
    }
}

// MARK: - Installing the extension

extension ProxyController: OSSystemExtensionRequestDelegate {
    private enum InstallError: Error { case needsRestart }

    /// No effect if this version is already installed.
    private func installExtension() async throws {
        try await withCheckedThrowingContinuation { continuation in
            let request = OSSystemExtensionRequest.activationRequest(
                forExtensionWithIdentifier: Identifiers.proxy, queue: .main)
            request.delegate = self
            installs[ObjectIdentifier(request)] = continuation
            OSSystemExtensionManager.shared.submitRequest(request)
        }
    }

    private func finish(_ request: ObjectIdentifier, _ result: Result<Void, any Error>) {
        if phase == .awaitingApproval { phase = .starting }
        installs.removeValue(forKey: request)?.resume(with: result)
    }

    nonisolated func request(
        _ request: OSSystemExtensionRequest, actionForReplacingExtension existing: OSSystemExtensionProperties,
        withExtension ext: OSSystemExtensionProperties
    ) -> OSSystemExtensionRequest.ReplacementAction { .replace }

    // The `.main` queue given to the request guarantees the thread.
    nonisolated func requestNeedsUserApproval(_ request: OSSystemExtensionRequest) {
        MainActor.assumeIsolated {
            if phase == .starting { phase = .awaitingApproval }
        }
    }

    nonisolated func request(
        _ request: OSSystemExtensionRequest, didFinishWithResult result: OSSystemExtensionRequest.Result
    ) {
        let id = ObjectIdentifier(request)
        MainActor.assumeIsolated {
            finish(id, result == .completed ? .success(()) : .failure(InstallError.needsRestart))
        }
    }

    nonisolated func request(_ request: OSSystemExtensionRequest, didFailWithError error: any Error) {
        let id = ObjectIdentifier(request)
        MainActor.assumeIsolated { finish(id, .failure(error)) }
    }

    private static func explain(_ error: any Error) -> String {
        if error is InstallError { return String(localized: "Restart your Mac to finish the installation.") }
        if let error = error as? OSSystemExtensionError {
            switch error.code {
            case .unsupportedParentBundleLocation:
                return String(localized: "Move NetPick to the Applications folder, then try again.")
            case .missingEntitlement, .codeSignatureInvalid, .validationFailed, .authorizationRequired,
                .extensionNotFound:
                return String(
                    localized: "This copy of NetPick isn’t signed to install its network extension (code \(error.code.rawValue)).")
            default: break
            }
        }
        if let error = error as? NEVPNError, error.code == .configurationReadWriteFailed {
            return String(localized: "The network configuration wasn’t allowed.")
        }
        return error.localizedDescription
    }
}
