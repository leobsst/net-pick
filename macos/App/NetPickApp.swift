import SwiftUI

@main
struct NetPickApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        // AppDelegate manages the window, to hide and reopen it while in the
        // background. SwiftUI requires a scene: this one is never shown.
        Settings { EmptyView() }
            .commands {
                CommandGroup(after: .appInfo) {
                    Button("Check for Updates…") { delegate.showUpdates() }
                }
                CommandGroup(replacing: .appSettings) {
                    Button("Settings…") { delegate.show(.settings) }.keyboardShortcut(",")
                }
                CommandGroup(replacing: .newItem) {}
                CommandGroup(replacing: .saveItem) {
                    Button("Close Window") { NSApp.keyWindow?.performClose(nil) }.keyboardShortcut("w")
                }
                CommandGroup(replacing: .help) {}
                SidebarCommands()
                CommandGroup(before: .toolbar) {
                    ForEach(Page.allCases) { page in
                        Button(page.title) { delegate.show(page) }.keyboardShortcut(page.shortcut)
                    }
                    Divider()
                }
            }
    }
}
