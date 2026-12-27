import Network
import NetworkExtension

/// An app's UDP socket talks to several peers. Each follows the policy, but those
/// on the same interface share a single outgoing socket: video calls rely on a
/// stable local port.
final class UDPRelay: Relay, @unchecked Sendable {
    private let flow: NEAppProxyUDPFlow
    private let app: AppIdentity?
    private let context: RelayContext
    private var sockets: [Route: UDPSocket] = [:]
    private var peers: [NWEndpoint: Route?] = [:]
    private var ended = false

    init(flow: NEAppProxyUDPFlow, app: AppIdentity?, context: RelayContext) {
        (self.flow, self.app, self.context) = (flow, app, context)
    }

    func start() {
        flow.open(withLocalFlowEndpoint: nil) { [self] error in
            context.queue.async { error == nil ? self.upload() : self.cut() }
        }
    }

    func isAllowed(by policy: Policy) -> Bool {
        sockets.keys.allSatisfy { $0.index == 0 || policy.allows(app, v6: $0.v6, index: $0.index, degraded: $0.degraded) }
    }

    func cut() {
        guard !ended else { return }
        ended = true
        flow.close(.aborted)
        for (route, socket) in sockets {
            socket.close()
            if route.index != 0 { context.ledger.closed(app, route.key) }
        }
        context.ended(self)
    }

    private func upload() {
        flow.readDatagrams { [self] datagrams, error in
            context.queue.async { [self] in
                guard !ended else { return }
                guard error == nil, let datagrams, !datagrams.isEmpty else { return cut() }
                for (data, peer) in datagrams { send(data, to: peer) }
                upload()
            }
        }
    }

    private func send(_ data: Data, to peer: NWEndpoint) {
        guard case .hostPort(let mapped, let port) = peer else { return }
        let host = mapped.unmapped
        if let known = peers[peer] {
            // `nil`: peer refused, the datagram is lost.
            guard let route = known, let socket = sockets[route] else { return }
            if socket.send(data, to: host, port: port) { count(route, sent: data.count) }
            return
        }
        for route in routes(to: host) {
            guard let socket = socket(for: route), socket.send(data, to: host, port: port) else { continue }
            peers[peer] = .some(route)
            return count(route, sent: data.count)
        }
        peers[peer] = .some(nil)
        context.ledger.refuse(app)
    }

    private func routes(to host: NWEndpoint.Host) -> [Route] {
        if host.isLocal { return [Route(key: "", index: 0, v6: host.isIPv6, degraded: false)] }
        guard case .use(let exits) = context.decide(app, host) else { return [] }
        return exits.map { Route(key: $0.key, index: $0.index, v6: host.isIPv6, degraded: !$0.primary) }
    }

    private func socket(for route: Route) -> UDPSocket? {
        if let socket = sockets[route] { return socket }
        let opened = UDPSocket(interface: route.index, v6: route.v6, queue: context.queue) { [weak self] datagrams in
            guard let self, !ended else { return }
            count(route, received: datagrams.reduce(0) { $0 + $1.0.count })
            flow.writeDatagrams(datagrams) { [self] error in
                if error != nil { self.context.queue.async { self.cut() } }
            }
        }
        guard let opened else { return nil }
        sockets[route] = opened
        if route.index != 0 { context.ledger.opened(app, route.key) }
        return opened
    }

    private func count(_ route: Route, received: Int = 0, sent: Int = 0) {
        if route.index != 0 { context.ledger.moved(app, route.key, received: received, sent: sent) }
    }
}
