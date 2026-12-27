//  Who uses which interface, from the open sockets. Without privileges, macOS
//  only shows the user's own processes.

import Foundation
import Network

/// Established connections of an app through an interface.
struct DirectLink {
    var app: AppID
    var name: String
    var interface: InterfaceKey
    var flows: Int
}

enum SocketScanner {
    /// Blocking, a few tens of milliseconds.
    static func scan(_ host: Host) -> [DirectLink] {
        var owners: [String: InterfaceKey] = [:]
        for interface in host.interfaces {
            for ip in interface.ipv4 { owners["\(ip)"] = interface.key }
            for ip in interface.ipv6 { owners["\(ip)"] = interface.key }
        }
        // Per app, not per process: a browser has dozens.
        var found: [AppID: (name: String, flows: [InterfaceKey: Int])] = [:]
        for pid in processes() where pid != getpid() {
            let used = establishedAddresses(of: pid).compactMap { owners[$0] }
            guard !used.isEmpty, let app = AppIdentity(pid: pid) else { continue }
            for key in used { found[app.id, default: (app.name, [:])].flows[key, default: 0] += 1 }
        }
        return found.flatMap { id, app in
            app.flows.map { DirectLink(app: id, name: app.name, interface: $0.key, flows: $0.value) }
        }
    }

    private static func processes() -> [pid_t] {
        // Margin for processes started between the two calls.
        var pids = [pid_t](repeating: 0, count: Int(proc_listallpids(nil, 0)) + 64)
        let count = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.stride))
        return Array(pids.prefix(Int(max(count, 0))))
    }

    private static func establishedAddresses(of pid: pid_t) -> [String] {
        let stride = MemoryLayout<proc_fdinfo>.stride
        let needed = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, nil, 0)
        guard needed > 0 else { return [] }
        var files = [proc_fdinfo](repeating: proc_fdinfo(), count: Int(needed) / stride + 32)
        let size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, &files, Int32(files.count * stride))
        return files.prefix(Int(max(size, 0)) / stride).compactMap { file in
            guard file.proc_fdtype == UInt32(PROX_FDTYPE_SOCKET) else { return nil }
            var info = socket_fdinfo()
            let size = Int32(MemoryLayout<socket_fdinfo>.size)
            guard proc_pidfdinfo(pid, file.proc_fd, PROC_PIDFDSOCKETINFO, &info, size) == size,
                info.psi.soi_kind == Int32(SOCKINFO_TCP), info.psi.soi_proto.pri_tcp.tcpsi_state == TSI_S_ESTABLISHED
            else { return nil }
            return localAddress(info.psi.soi_proto.pri_tcp.tcpsi_ini)
        }
    }

    /// `insi_vflag`, not the socket family: a dual-stack IPv6 socket that speaks
    /// IPv4 (Java, Go…) stores its address in IPv4 form.
    private static func localAddress(_ info: in_sockinfo) -> String? {
        if Int32(info.insi_vflag) & INI_IPV4 != 0 {
            IPv4Address(withUnsafeBytes(of: info.insi_laddr.ina_46.i46a_addr4) { Data($0) }).map { "\($0)" }
        } else {
            IPv6Address(withUnsafeBytes(of: info.insi_laddr.ina_6) { Data($0) }).map { "\($0)" }
        }
    }
}
