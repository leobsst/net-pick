//  Lifecycle: window, background, menu bar icon.

import SwiftUI

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let store = Store()
    private var menuBar: MenuBarItem?
    private lazy var window = makeWindow()

    func applicationDidFinishLaunching(_ notification: Notification) {
        menuBar = MenuBarItem(store: store) { [weak self] in
            self?.show($0)
        } openUpdates: { [weak self] in
            self?.showUpdates()
        }
        if Self.wasOpenedAtLogin, store.preferences.runsInBackground {
            NSApp.setActivationPolicy(.accessory)
        } else {
            show()
        }
        Task { await store.run() }
    }

    func show(_ page: Page? = nil) {
        if let page { store.page = page }
        NSApp.setActivationPolicy(.regular)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    func showUpdates() {
        show()
        store.updater.show()
    }

    /// Reopening the app is the only way to the window when it runs in the
    /// background without an icon.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        show()
        return false
    }

    func windowWillClose(_ notification: Notification) {
        store.isWindowVisible = false
        if store.preferences.runsInBackground { NSApp.setActivationPolicy(.accessory) }
    }

    func windowDidChangeOcclusionState(_ notification: Notification) {
        store.isWindowVisible = window.occlusionState.contains(.visible)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !store.preferences.runsInBackground
    }

    /// Without this stop, the extension would keep applying the rules with no
    /// visible way to turn them off.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard store.proxy.isBusy else { return .terminateNow }
        Task {
            await store.proxy.stopAndWait()
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    private static var wasOpenedAtLogin: Bool {
        let event = NSAppleEventManager.shared().currentAppleEvent
        return event?.eventID == kAEOpenApplication
            && event?.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }

    private func makeWindow() -> NSWindow {
        let content = NSHostingController(rootView: MainView().environment(store))
        content.sceneBridgingOptions = .all
        // The ideal size would follow the content: the window would grow whenever
        // a message gets longer, and never shrink back.
        content.sizingOptions = .minSize
        let window = NSWindow(contentViewController: content)
        window.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
        window.title = store.page.title
        window.toolbarStyle = .unified
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.setContentSize(NSSize(width: 1080, height: 720))
        window.center()
        window.setFrameAutosaveName("NetPick")
        return window
    }
}
