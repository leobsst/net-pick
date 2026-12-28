import SwiftUI

struct SettingsPage: View {
    @Environment(Store.self) private var store
    @State private var opensAtLogin = Preferences.opensAtLogin

    var body: some View {
        @Bindable var preferences = store.preferences
        Form {
            defaults
            Section("NetPick") {
                ExplainedToggle(
                    title: "Menu bar icon",
                    help: "Turns rules on or off without opening the window.", isOn: $preferences.showsMenuBarIcon)
                ExplainedToggle(
                    title: "Keep running in the background",
                    help: preferences.runsInBackground
                        ? "Closing the window keeps the rules active."
                        : "Closing the window quits NetPick and stops the rules.",
                    isOn: $preferences.runsInBackground)
                if preferences.runsInBackground, !preferences.showsMenuBarIcon {
                    Label(
                        "Without an icon, reopen NetPick from the Applications folder or Spotlight to get the window back.",
                        systemImage: "info.circle"
                    )
                    .font(.callout).foregroundStyle(.secondary)
                }
                ExplainedToggle(
                    title: "Open at login",
                    help: "Restores the rules after your Mac restarts.",
                    isOn: Binding { opensAtLogin } set: { setOpensAtLogin($0) })
            }
            Section("Updates") {
                LabeledContent {
                    Button("Check for Updates…") { store.updater.show() }
                } label: {
                    Text("Version \(store.updater.installedVersion)")
                    Text(store.updater.summary)
                }
                ExplainedToggle(
                    title: "Check automatically",
                    help: "Every 6 hours, on GitHub. Nothing is installed without your consent.",
                    isOn: $preferences.checksForUpdates)
            }
            Section("Good to know") {
                Note("house", "Rules don’t apply to the local network: printers, shared folders and your router stay reachable.")
                Note("globe", "macOS resolves domain names (DNS) for all apps through the network it has chosen, even with a kill switch.")
                Note("power", "Quitting NetPick stops the rules, including the kill switch.")
            }
        }
        .formStyle(.grouped)
        // Keeps the title bar as tall as on the other pages.
        .toolbar {
            if #available(macOS 26, *) {
                ToolbarSpacer(.flexible)
            } else {
                ToolbarItem { Color.clear.frame(width: 1, height: 1) }
            }
        }
        // The user may have changed this in System Settings.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            opensAtLogin = Preferences.opensAtLogin
        }
    }

    @ViewBuilder
    private var defaults: some View {
        let config = store.config
        Section {
            InterfacePicker(
                title: "Default interface", none: "Chosen by macOS",
                selection: Binding { config.defaultInterface } set: { key in
                    store.edit {
                        $0.defaultInterface = key
                        if $0.defaultFallback == key { $0.defaultFallback = nil }
                    }
                })
            if let main = config.defaultInterface {
                InterfacePicker(
                    title: "Fallback interface", none: "None", excluded: [main],
                    selection: Binding { config.defaultFallback } set: { key in store.edit { $0.defaultFallback = key } })
                ExplainedToggle(
                    title: "General kill switch",
                    help: "Cut off the internet rather than use an interface other than those chosen above.",
                    isOn: Binding { config.defaultKillSwitch } set: { on in store.edit { $0.defaultKillSwitch = on } })
            }
        } header: {
            Text("Apps without a rule")
        }
    }

    private func setOpensAtLogin(_ enabled: Bool) {
        do {
            try Preferences.setOpensAtLogin(enabled)
        } catch {
            store.problem = String(localized: "macOS refused this setting: \(error.localizedDescription)")
        }
        opensAtLogin = Preferences.opensAtLogin
    }
}

private struct Note: View {
    var symbol: String
    var text: LocalizedStringKey

    init(_ symbol: String, _ text: LocalizedStringKey) { (self.symbol, self.text) = (symbol, text) }

    var body: some View {
        Label(text, systemImage: symbol).font(.callout).foregroundStyle(.secondary)
    }
}
