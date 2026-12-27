//  From a process to the app the user recognizes.

import Foundation

struct AppIdentity: Hashable {
    var id: AppID
    var name: String
    var executable: String

    init(path: String) {
        let path = Self.visible(path)
        // The outermost bundle: "Google Chrome Helper.app" lives inside Chrome.
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        let bundle = parts.firstIndex { $0.hasSuffix(".app") }
        id = bundle.map { parts[...$0].joined(separator: "/") } ?? path
        name = ((id as NSString).lastPathComponent as NSString).deletingPathExtension
        executable = path
    }

    init?(pid: pid_t) {
        guard let path = Self.path(of: pid) else { return nil }
        self.init(path: path)
        guard !isBundle, let owner = Self.responsible(for: pid), owner != pid,
            let owned = Self.path(of: owner).map(AppIdentity.init(path:)), owned.isBundle
        else { return }
        // Safari, for example, hands its networking to a shared WebKit service:
        // macOS knows which app that service works for.
        (id, name) = (owned.id, owned.name)
    }

    /// Safari runs from a system volume; the user sees it, and picks it, in
    /// Applications.
    private static func visible(_ path: String) -> String {
        guard let real = path.range(of: "/Cryptexes/App/System/Applications/") else { return path }
        return "/Applications/" + path[real.upperBound...]
    }

    private var isBundle: Bool { id.hasSuffix(".app") }

    private static func path(of pid: pid_t) -> String? {
        var buffer = [UInt8](repeating: 0, count: 4 * Int(MAXPATHLEN))
        let length = proc_pidpath(pid, &buffer, UInt32(buffer.count))
        return length > 0 ? String(decoding: buffer.prefix(Int(length)), as: UTF8.self) : nil
    }

    private static func responsible(for pid: pid_t) -> pid_t? {
        guard let found = lookup?(pid), found > 0 else { return nil }
        return found
    }

    private typealias Lookup = @convention(c) (pid_t) -> pid_t
    /// Undocumented function: looked up at run time, ignored if missing.
    private static let lookup: Lookup? = {
        let everywhere = UnsafeMutableRawPointer(bitPattern: -2)  // RTLD_DEFAULT
        return dlsym(everywhere, "responsibility_get_pid_responsible_for_pid").map { unsafeBitCast($0, to: Lookup.self) }
    }()
}
