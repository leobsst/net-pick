import Network
import NetworkExtension

final class TCPRelay: Relay, @unchecked Sendable {
    private struct Candidate {
        var host: NWEndpoint.Host
        /// `nil`: local network, left to the system.
        var exit: Exit?
    }

    private let flow: NEAppProxyTCPFlow
    private let app: AppIdentity?
    private let context: RelayContext
    private var port = NWEndpoint.Port.any
    private var candidates: ArraySlice<Candidate> = []
    private var connection: NWConnection?
    private var deadline: (at: DispatchTime, work: DispatchWorkItem)?
    private var route: Route?
    private var ended = false
    private var openDirections = 2

    init(flow: NEAppProxyTCPFlow, app: AppIdentity?, context: RelayContext) {
        (self.flow, self.app, self.context) = (flow, app, context)
    }

    func start() {
        guard case .hostPort(let host, let port) = flow.remoteFlowEndpoint else { return cut(.invalidArgument) }
        self.port = port
        guard case .name(let name, _) = host else { return dial([host]) }
        DispatchQueue.global().async { [self] in
            let found = addresses(of: name)
            context.queue.async { self.dial(found) }
        }
    }

    func isAllowed(by policy: Policy) -> Bool {
        // Not connected yet, or local network: nothing to check.
        guard let route else { return true }
        return policy.allows(app, v6: route.v6, index: route.index, degraded: route.degraded)
    }

    func cut() { cut(.aborted) }

    // MARK: Connection

    private func dial(_ hosts: [NWEndpoint.Host]) {
        guard !ended else { return }
        for host in hosts.map(\.unmapped) {
            if host.isLocal {
                candidates.append(Candidate(host: host))
            } else if case .use(let exits) = context.decide(app, host) {
                candidates += exits.map { Candidate(host: host, exit: $0) }
            }
        }
        if candidates.isEmpty {
            context.ledger.refuse(app)
            cut(hosts.isEmpty ? .hostUnreachable : .refused)
        } else {
            tryNext()
        }
    }

    private func tryNext() {
        guard !ended else { return }
        clearDeadline()
        connection?.stateUpdateHandler = nil
        connection?.cancel()
        guard let candidate = candidates.popFirst() else { return cut(.hostUnreachable) }

        let options = NWProtocolTCP.Options()
        options.noDelay = true
        // A peer that vanished silently ends up releasing the relay.
        options.enableKeepalive = true
        options.keepaliveIdle = 300
        let parameters = NWParameters(tls: nil, tcp: options)
        parameters.preferNoProxies = true
        if let exit = candidate.exit {
            guard let interface = NWInterface.named(exit.key) else { return tryNext() }
            parameters.requiredInterface = interface
        }
        let connection = NWConnection(host: candidate.host, port: port, using: parameters)
        self.connection = connection
        connection.stateUpdateHandler = { [weak self] state in
            switch state {
            case .ready: self?.connected(through: candidate)
            // The server said no: no point insisting elsewhere.
            case .waiting(.posix(.ECONNREFUSED)), .failed(.posix(.ECONNREFUSED)): self?.cut(.refused)
            case .failed: self?.tryNext()
            // Often temporary; otherwise the interface has no route.
            case .waiting: self?.giveUp(after: 1)
            default: break
            }
        }
        connection.start(queue: context.queue)
        giveUp(after: candidates.isEmpty ? 30 : 5)
    }

    /// Moves on to the next candidate in `seconds`, unless already due sooner.
    private func giveUp(after seconds: Double) {
        let at = DispatchTime.now() + seconds
        if let deadline, deadline.at <= at { return }
        clearDeadline()
        let work = DispatchWorkItem { [weak self] in self?.tryNext() }
        deadline = (at, work)
        context.queue.asyncAfter(deadline: at, execute: work)
    }

    private func clearDeadline() {
        deadline?.work.cancel()
        deadline = nil
    }

    private func connected(through candidate: Candidate) {
        clearDeadline()
        candidates = []
        if let exit = candidate.exit {
            route = Route(key: exit.key, index: exit.index, v6: candidate.host.isIPv6, degraded: !exit.primary)
            context.ledger.opened(app, exit.key)
            if let interface = context.systemInterface(exit.key) { flow.networkInterface = interface }
        }
        connection?.stateUpdateHandler = { [weak self] state in
            if case .failed = state { self?.cut(.peerReset) }
        }
        // Only from here does the app believe it is connected.
        flow.open(withLocalFlowEndpoint: nil) { [self] error in
            context.queue.async {
                guard error == nil else { return self.cut(.aborted) }
                self.upload()
                self.download()
            }
        }
    }

    // MARK: Copy

    private func upload() {
        flow.readData { [self] data, error in
            context.queue.async { [self] in
                guard !ended else { return }
                guard error == nil else { return cut(.aborted) }
                guard let data, !data.isEmpty else {
                    // The app will send nothing more, but may be waiting for a reply.
                    connection?.send(content: nil, contentContext: .finalMessage, isComplete: true, completion: .idempotent)
                    return finishDirection()
                }
                connection?.send(content: data, completion: .contentProcessed { [weak self] error in
                    guard let self, !ended else { return }
                    guard error == nil else { return cut(.peerReset) }
                    count(sent: data.count)
                    upload()
                })
            }
        }
    }

    private func download() {
        connection?.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, complete, error in
            guard let self, !ended else { return }
            guard let data, !data.isEmpty else {
                guard complete, error == nil else { return cut(.peerReset) }
                flow.closeWriteWithError(nil)
                return finishDirection()
            }
            count(received: data.count)
            flow.write(data) { error in
                self.context.queue.async { self.delivered(last: complete, error: error) }
            }
        }
    }

    private func delivered(last: Bool, error: (any Error)?) {
        guard !ended else { return }
        guard error == nil else { return cut(.aborted) }
        guard last else { return download() }
        flow.closeWriteWithError(nil)
        finishDirection()
    }

    private func count(received: Int = 0, sent: Int = 0) {
        if let route { context.ledger.moved(app, route.key, received: received, sent: sent) }
    }

    // MARK: End

    private func finishDirection() {
        openDirections -= 1
        if openDirections == 0 {
            flow.closeReadWithError(nil)
            end()
        }
    }

    private func cut(_ reason: NEAppProxyFlowError.Code) {
        guard !ended else { return }
        flow.close(reason)
        end()
    }

    private func end() {
        ended = true
        clearDeadline()
        connection?.stateUpdateHandler = nil
        connection?.cancel()
        if let route { context.ledger.closed(app, route.key) }
        context.ended(self)
    }
}

extension NWInterface {
    /// A scoped address gives access to any interface by name; `NWPathMonitor`
    /// only shows those with a default route.
    static func named(_ name: String) -> NWInterface? { IPv6Address("fe80::1%\(name)")?.interface }
}

/// Blocking. IPv4 and IPv6, in the order the system prefers.
private func addresses(of name: String) -> [NWEndpoint.Host] {
    var hints = addrinfo()
    hints.ai_socktype = SOCK_STREAM
    var head: UnsafeMutablePointer<addrinfo>?
    guard getaddrinfo(name, nil, &hints, &head) == 0 else { return [] }
    defer { freeaddrinfo(head) }
    return sequence(first: head, next: { $0?.pointee.ai_next }).compactMap { entry in
        guard let info = entry?.pointee, let address = info.ai_addr else { return nil }
        return NWEndpoint.Host(address)
    }
}
