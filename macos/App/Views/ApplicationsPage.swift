import SwiftUI
import UniformTypeIdentifiers

struct ApplicationsPage: View {
    @Environment(Store.self) private var store
    @State private var search = ""
    @State private var isAdding = false

    var body: some View {
        @Bindable var store = store
        HStack(spacing: 0) {
            List(selection: $store.selectedApp) {
                ForEach(groups, id: \.title) { group in
                    Section(group.title) {
                        ForEach(group.apps, id: \.id) { AppRow(app: $0.id, name: $0.name) }.listRowSeparator(.hidden)
                    }
                }
            }
            .frame(minWidth: 200, maxWidth: 290)
            .overlay { if groups.isEmpty { ContentUnavailableView.search(text: search) } }
            Divider()
            if let app = store.selectedApp {
                RuleEditor(app: app).id(app).frame(maxWidth: .infinity)
            } else {
                ContentUnavailableView(
                    "No app selected", systemImage: "square.grid.2x2",
                    description: Text("Select an app to set its network.")
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .searchable(text: $search, prompt: "Search apps")
        .toolbar {
            Button("Add…", systemImage: "plus") { isAdding = true }
                .help("Choose an app or executable that isn’t in the list")
        }
        .fileImporter(isPresented: $isAdding, allowedContentTypes: [.application, .unixExecutable]) { result in
            guard let url = try? result.get() else { return }
            search = ""
            store.selectedApp = AppIdentity(url: url).id
        }
    }

    private struct Group {
        var title: String
        var apps: [(id: AppID, name: String)]
    }

    private var groups: [Group] {
        let ids = Set(store.installed).union(store.config.rules.keys).union(store.activity.keys)
            .union([store.selectedApp].compactMap { $0 })
        let apps = ids.map { (id: $0, name: store.name(of: $0)) }
            .filter { search.isEmpty || $0.name.localizedStandardContains(search) }
            .sorted { ($0.name.localizedLowercase, $0.id) < ($1.name.localizedLowercase, $1.id) }
        let ruled = apps.filter { store.config.rules[$0.id] != nil }
        let others = apps.filter { store.config.rules[$0.id] == nil }
        return [
            Group(title: String(localized: "With a rule"), apps: ruled),
            Group(title: String(localized: "Connected"), apps: others.filter { store.activity[$0.id]?.isActive == true }),
            Group(title: String(localized: "Other apps"), apps: others.filter { store.activity[$0.id]?.isActive != true }),
        ].filter { !$0.apps.isEmpty }
    }
}

private struct AppRow: View {
    @Environment(Store.self) private var store
    var app: AppID
    var name: String

    var body: some View {
        HStack(spacing: 10) {
            AppIcon(app: app, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(name).lineLimit(1)
                if let summary { Text(summary).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            }
            Spacer(minLength: 0)
            if let rate = store.activity[app]?.rate, rate.total > 0 {
                Text(NetPick.rate(rate.total)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    private var summary: String? {
        if let rule = store.config.rules[app] {
            if rule.blocked { return String(localized: "Network blocked") }
            let names = rule.interfaces.map(store.label).joined(separator: " + ")
            return rule.killSwitch ? String(localized: "\(names) · kill switch") : names
        }
        let used = store.activity[app]?.links.filter { $0.flows > 0 } ?? []
        return used.isEmpty ? nil : used.map { store.label(of: $0.interface) }.joined(separator: " + ")
    }
}

// MARK: - Rule

private struct RuleEditor: View {
    @Environment(Store.self) private var store
    var app: AppID

    var body: some View {
        let rule = store.config.rules[app] ?? AppRule()
        Form {
            Section {
                HStack(spacing: 14) {
                    AppIcon(app: app, size: 52)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(store.name(of: app)).font(.title2.weight(.semibold))
                        Text(app).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                            .lineLimit(1).truncationMode(.middle)
                    }
                }
                if !rule.isDefault, !store.isActive {
                    LabeledContent {
                        Button("Turn on") { store.isActive = true }
                    } label: {
                        Label("Rules are inactive", systemImage: "pause.circle")
                    }
                }
            }
            networks(rule)
            if rule.interfaces.count > 1 { spread(rule) }
            if !rule.interfaces.isEmpty { safety(rule) }
            if let activity = store.activity[app] { ActivitySection(activity: activity) }
        }
        .formStyle(.grouped)
    }

    private func edit(_ change: (inout AppRule) -> Void) { store.editRule(app, change) }

    private func networks(_ rule: AppRule) -> some View {
        Section {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 170), spacing: 8)], spacing: 8) {
                ChoiceTile(title: String(localized: "Default"), symbol: "arrow.triangle.branch", isOn: rule.isDefault) {
                    edit { ($0.blocked, $0.interfaces) = (false, []) }
                }
                ForEach(store.choices(keeping: rule.interfaces), id: \.self) { key in
                    let position = rule.interfaces.firstIndex(of: key)
                    ChoiceTile(
                        title: store.label(of: key), detail: store.isOnline(key) ? nil : String(localized: "Unavailable"),
                        symbol: store.kind(of: key).symbol, tint: store.color(of: key),
                        rank: rule.spread == .priority && rule.interfaces.count > 1 ? position.map { $0 + 1 } : nil,
                        isOn: position != nil
                    ) {
                        edit {
                            $0.blocked = false
                            if let position { $0.interfaces.remove(at: position) } else { $0.interfaces.append(key) }
                        }
                    }
                }
                ChoiceTile(title: String(localized: "Block"), symbol: "nosign", isOn: rule.blocked) {
                    edit { ($0.blocked, $0.interfaces) = (true, []) }
                }
            }
            .padding(.vertical, 4)
        } header: {
            Text("Network")
            Text("Choose one or more interfaces.")
        } footer: {
            if !rule.isDefault {
                Text("If the app was already open before its first rule, relaunch it: its current connections stay on their network.")
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func spread(_ rule: AppRule) -> some View {
        Section("Sharing between interfaces") {
            Picker("Sharing", selection: Binding { rule.spread } set: { value in edit { $0.spread = value } }) {
                Text("By server").tag(Spread.perServer)
                Text("By connection").tag(Spread.perConnection)
                Text("By priority").tag(Spread.priority)
            }
            .pickerStyle(.segmented).labelsHidden()
            Text(help(for: rule.spread))
                .font(.callout).foregroundStyle(.secondary)
        }
    }

    private func help(for spread: Spread) -> LocalizedStringKey {
        switch spread {
        case .perServer:
            "Each server is always reached through the same interface. Avoids being signed out by sites that watch your IP address."
        case .perConnection:
            "Each new connection uses the next interface. Best for combining speeds in multi-part downloads."
        case .priority:
            "Only the first interface you chose is used; the next ones take over if it stops responding."
        }
    }

    private func safety(_ rule: AppRule) -> some View {
        Section(rule.interfaces.count > 1 ? "If these interfaces are unavailable" : "If this interface is unavailable") {
            InterfacePicker(
                title: "Fallback interface", none: "None", excluded: rule.interfaces,
                selection: Binding { rule.fallback } set: { key in edit { $0.fallback = key } })
            ExplainedToggle(
                title: "Kill switch",
                help: "Cut off the app rather than use an interface you didn’t choose here. When off, the app goes back to the default interface.",
                isOn: Binding { rule.killSwitch } set: { on in edit { $0.killSwitch = on } })
        }
    }
}

private struct ActivitySection: View {
    @Environment(Store.self) private var store
    var activity: AppActivity

    var body: some View {
        Section("Activity") {
            ForEach(activity.links) { link in
                HStack(spacing: 10) {
                    InterfaceDot(key: link.interface)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(store.label(of: link.interface)).lineLimit(1)
                        Text(details(link)).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    if let measured = link.measured { RateLabel(value: measured.rate) }
                }
            }
            if activity.refused > 0 {
                Label("\(activity.refused) blocked connections", systemImage: "nosign")
            }
        }
    }

    private func details(_ link: AppActivity.Link) -> String {
        var parts = [String(localized: "\(link.flows) connections")]
        if let measured = link.measured {
            let (received, sent) = (bytes(Double(measured.received)), bytes(Double(measured.sent)))
            parts.append(String(localized: "\(received) received, \(sent) sent"))
        }
        return parts.joined(separator: " · ")
    }
}

private struct ChoiceTile: View {
    var title: String
    var detail: String?
    var symbol: String
    var tint = Color.secondary
    /// Priority order, when it matters.
    var rank: Int?
    var isOn: Bool
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: symbol).foregroundStyle(tint).frame(width: 22)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).lineLimit(1)
                    if let detail { Text(detail).font(.caption).foregroundStyle(.secondary) }
                }
                Spacer(minLength: 0)
                if isOn {
                    Image(systemName: rank.map { "\($0).circle.fill" } ?? "checkmark.circle.fill").foregroundStyle(.tint)
                }
            }
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(isOn ? AnyShapeStyle(.tint.opacity(0.14)) : AnyShapeStyle(.quinary), in: .rect(cornerRadius: 9))
            .overlay {
                RoundedRectangle(cornerRadius: 9)
                    .strokeBorder(isOn ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary), lineWidth: isOn ? 1.5 : 1)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}
