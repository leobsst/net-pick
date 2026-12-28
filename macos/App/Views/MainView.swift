import SwiftUI

enum Page: CaseIterable, Identifiable {
    case overview, applications, interfaces, settings

    var id: Self { self }
    var title: String {
        switch self {
        case .overview: String(localized: "Overview")
        case .applications: String(localized: "Apps")
        case .interfaces: String(localized: "Interfaces")
        case .settings: String(localized: "Settings")
        }
    }
    var symbol: String {
        switch self {
        case .overview: "chart.xyaxis.line"
        case .applications: "square.grid.2x2"
        case .interfaces: "network"
        case .settings: "gearshape"
        }
    }
    var shortcut: KeyEquivalent {
        switch self {
        case .overview: "1"
        case .applications: "2"
        case .interfaces: "3"
        case .settings: "4"
        }
    }
}

struct MainView: View {
    /// Below this, the sidebar gives its space to the content.
    private nonisolated static let narrowWidth: CGFloat = 900
    private static let sidebarWidth: CGFloat = 230

    @Environment(Store.self) private var store
    /// The user's choice, restored when the window gets wider.
    @AppStorage("sidebarHidden") private var isSidebarHidden = false
    @State private var isNarrow = false
    @State private var columns = NavigationSplitViewVisibility.all

    var body: some View {
        @Bindable var store = store
        @Bindable var updater = store.updater
        NavigationSplitView(columnVisibility: Binding { columns } set: { setColumns($0) }) {
            List(Page.allCases, selection: $store.page) { page in
                Label(page.title, systemImage: page.symbol)
            }
            .safeAreaInset(edge: .top) {
                Logo().frame(height: 26).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 18)
                    .padding(.vertical, 8)
            }
            .safeAreaInset(edge: .bottom) {
                // Minimum width: while the sidebar unfolds, a message broken at
                // every word would send the layout into a loop.
                VStack(spacing: 8) {
                    UpdateNotice()
                    StatusPanel()
                }
                .padding(10).frame(minWidth: Self.sidebarWidth)
            }
            .navigationSplitViewColumnWidth(min: Self.sidebarWidth, ideal: 250, max: 320)
        } detail: {
            Group {
                switch store.page {
                case .overview: OverviewPage()
                case .applications: ApplicationsPage()
                case .interfaces: InterfacesPage()
                case .settings: SettingsPage()
                }
            }
            .navigationTitle(store.page.title)
            .toolbar {
                ToolbarItemGroup(placement: .navigation) {
                    Button("Sidebar", systemImage: "sidebar.leading") {
                        withAnimation { setColumns(columns == .detailOnly ? .all : .detailOnly) }
                    }
                    .help(columns == .detailOnly ? "Show sidebar" : "Hide sidebar")
                    if columns == .detailOnly {
                        Toggle("Rules active", systemImage: "power", isOn: $store.isActive)
                            .help(store.proxy.phase.title)
                    }
                }
            }
        }
        .onGeometryChange(for: Bool.self) { $0.size.width < Self.narrowWidth } action: { narrow in
            isNarrow = narrow
            withAnimation { columns = narrow || isSidebarHidden ? .detailOnly : .all }
        }
        // These states call for an action, explained in the sidebar.
        .onChange(of: store.proxy.phase) { _, phase in
            switch phase {
            case .awaitingApproval, .failed: withAnimation { columns = .all }
            case .stopped, .starting, .awaitingNetwork, .running: break
            }
        }
        // Minimum window size, whatever the content.
        .frame(minWidth: 660, maxWidth: .infinity, minHeight: 480, maxHeight: .infinity)
        .alert("NetPick", isPresented: Binding { store.problem != nil } set: { _ in store.problem = nil }) {
        } message: {
            Text(store.problem ?? "")
        }
        .sheet(isPresented: $updater.isShown) { UpdateSheet() }
    }

    private func setColumns(_ visibility: NavigationSplitViewVisibility) {
        // SwiftUI also reports changes made by the code here: they are not a
        // choice of the user.
        guard visibility != columns else { return }
        columns = visibility
        if !isNarrow { isSidebarHidden = visibility == .detailOnly }
    }
}

extension ProxyController.Phase {
    var title: String {
        switch self {
        case .stopped: String(localized: "Rules inactive")
        case .starting: String(localized: "Turning on…")
        case .awaitingApproval: String(localized: "Approval needed")
        case .awaitingNetwork: String(localized: "Waiting for a network")
        case .running: String(localized: "Rules active")
        case .failed: String(localized: "Couldn’t turn on")
        }
    }

    var detail: String? {
        switch self {
        case .stopped: String(localized: "macOS picks the interfaces.")
        case .starting, .running: nil
        case .awaitingApproval: String(localized: "Allow the NetPick network extension in System Settings.")
        case .awaitingNetwork: String(localized: "Rules turn on as soon as your Mac is online.")
        case .failed(let reason): reason
        }
    }
}

/// State of the rules and switch, always visible.
private struct StatusPanel: View {
    @Environment(Store.self) private var store
    private static let extensionSettings = URL(
        string: "x-apple.systempreferences:com.apple.ExtensionsPreferences?extensionPointIdentifier=com.apple.system_extension.network_extension.extension-point")!

    var body: some View {
        @Bindable var store = store
        let phase = store.proxy.phase
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                icon(phase).frame(width: 20, height: 20)
                Text(phase.title).fontWeight(.medium)
                Spacer(minLength: 0)
                Toggle("Rules active", isOn: $store.isActive)
                    .labelsHidden().toggleStyle(.switch).controlSize(.small)
            }
            if let detail = phase.detail {
                Text(detail).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if phase == .awaitingApproval {
                Button("Open System Settings") { NSWorkspace.shared.open(Self.extensionSettings) }
                    .controlSize(.small)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.quinary, in: .rect(cornerRadius: 12))
    }

    @ViewBuilder
    private func icon(_ phase: ProxyController.Phase) -> some View {
        switch phase {
        case .running: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        case .stopped: Image(systemName: "pause.circle").foregroundStyle(.secondary)
        case .starting, .awaitingNetwork: LoadingAnimation()
        case .awaitingApproval: Image(systemName: "hand.raised.fill").foregroundStyle(.orange)
        case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
        }
    }
}
