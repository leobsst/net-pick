//  Menu bar icon: state of the rules and switch.

import AppKit
import Observation

@MainActor
final class MenuBarItem: NSObject, NSMenuDelegate {
    private let store: Store
    private let open: (Page?) -> Void
    private let openUpdates: () -> Void
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)

    init(store: Store, open: @escaping (Page?) -> Void, openUpdates: @escaping () -> Void) {
        (self.store, self.open, self.openUpdates) = (store, open, openUpdates)
        super.init()
        let image = NSImage(resource: .menuBar)
        image.size = NSSize(width: 18, height: 18)
        item.button?.image = image
        item.menu = NSMenu()
        item.menu?.delegate = self
        refresh()
    }

    /// Runs again whenever a value it reads changes.
    private func refresh() {
        withObservationTracking {
            item.isVisible = store.preferences.showsMenuBarIcon
            let state = store.proxy.phase.title
            item.button?.appearsDisabled = store.proxy.phase != .running
            item.button?.toolTip = String(localized: "NetPick: \(state)")
            item.button?.setAccessibilityLabel(String(localized: "NetPick: \(state)"))
        } onChange: { [weak self] in
            Task { @MainActor in self?.refresh() }
        }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let toggle = add(String(localized: "Rules active"), to: menu) { [store] in store.isActive.toggle() }
        toggle.state = store.isActive ? .on : .off
        switch store.proxy.phase {
        case .running, .stopped: break
        default: menu.addItem(withTitle: store.proxy.phase.title, action: nil, keyEquivalent: "")
        }
        menu.addItem(.separator())
        if let update = store.updater.available {
            add(String(localized: "Update to NetPick \(update.version.description)…"), to: menu) { [openUpdates] in openUpdates() }
        }
        add(String(localized: "Open NetPick"), to: menu) { [open] in open(nil) }
        add(String(localized: "Settings…"), to: menu) { [open] in open(.settings) }
        menu.addItem(.separator())
        add(String(localized: "Quit NetPick"), to: menu) { NSApp.terminate(nil) }
    }

    @discardableResult
    private func add(_ title: String, to menu: NSMenu, action: @escaping () -> Void) -> NSMenuItem {
        let entry = menu.addItem(withTitle: title, action: #selector(choose), keyEquivalent: "")
        entry.target = self
        entry.representedObject = action
        return entry
    }

    @objc private func choose(_ entry: NSMenuItem) {
        (entry.representedObject as? () -> Void)?()
    }
}
