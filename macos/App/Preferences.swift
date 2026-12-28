//  App preferences, separate from the network rules.

import Foundation
import Observation
import ServiceManagement

@MainActor @Observable
final class Preferences {
    /// Icon in the menu bar.
    var showsMenuBarIcon = stored("menuBarIcon", default: true) {
        didSet { UserDefaults.standard.set(showsMenuBarIcon, forKey: "menuBarIcon") }
    }
    /// Closing the window leaves NetPick and its rules running.
    var runsInBackground = stored("runInBackground", default: true) {
        didSet { UserDefaults.standard.set(runsInBackground, forKey: "runInBackground") }
    }
    /// Looks for new versions without being asked.
    var checksForUpdates = stored("checkForUpdates", default: true) {
        didSet { UserDefaults.standard.set(checksForUpdates, forKey: "checkForUpdates") }
    }
    /// The user's last choice, restored at the next launch.
    var rulesActive = stored("rulesActive", default: false) {
        didSet { UserDefaults.standard.set(rulesActive, forKey: "rulesActive") }
    }

    private static func stored(_ key: String, default value: Bool) -> Bool {
        UserDefaults.standard.object(forKey: key) as? Bool ?? value
    }

    // macOS owns this setting, which the user can also change in System Settings:
    // read it back rather than keep a copy.
    static var opensAtLogin: Bool { SMAppService.mainApp.status == .enabled }

    static func setOpensAtLogin(_ enabled: Bool) throws {
        try enabled ? SMAppService.mainApp.register() : SMAppService.mainApp.unregister()
    }
}
