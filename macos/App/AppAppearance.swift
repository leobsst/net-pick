//  Name and icon of an app, as the Finder shows them.

import AppKit

@MainActor
struct AppAppearance {
    /// `nil` if the app is no longer installed.
    var name: String?
    var icon: NSImage?

    private static var cache: [AppID: AppAppearance] = [:]

    static func of(_ app: AppID) -> AppAppearance {
        if let known = cache[app] { return known }
        // Safari is a link: the icon of a link would carry an arrow.
        let path = (app as NSString).resolvingSymlinksInPath
        guard FileManager.default.fileExists(atPath: path) else { return AppAppearance() }
        let name = FileManager.default.displayName(atPath: path)
        let found = AppAppearance(
            name: name.hasSuffix(".app") ? String(name.dropLast(4)) : name, icon: NSWorkspace.shared.icon(forFile: path))
        cache[app] = found
        return found
    }
}
