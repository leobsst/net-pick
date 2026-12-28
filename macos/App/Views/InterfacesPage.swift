import SwiftUI

struct InterfacesPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        let known = store.config.known
            // Don't pile up old VPN names.
            .filter { $0.kind != .vpn || store.isOnline($0.key) }
            .sorted { (store.isOnline($0.key) ? 0 : 1, $0.kind) < (store.isOnline($1.key) ? 0 : 1, $1.kind) }
        ScrollView {
            LazyVStack(spacing: 16) {
                ForEach(known, id: \.key) { InterfaceCard(interface: $0) }
            }
            .padding(20)
        }
        .toolbar { ChartRangePicker() }
    }
}

private struct InterfaceCard: View {
    @Environment(Store.self) private var store
    var interface: KnownInterface

    var body: some View {
        let live = store.host.interfaces.first { $0.key == interface.key && $0.online }
        Card {
            HStack(spacing: 10) {
                Image(systemName: interface.kind.symbol)
                    .font(.title3).foregroundStyle(live == nil ? Color.secondary : store.color(of: interface.key))
                    .frame(width: 26)
                VStack(alignment: .leading, spacing: 2) {
                    Text(interface.label).font(.headline)
                    Text(subtitle(live)).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                }
                Spacer(minLength: 0)
                if live == nil {
                    Text("Unavailable").foregroundStyle(.secondary)
                } else if store.host.systemDefault == interface.key {
                    Text("Chosen by macOS").font(.callout).foregroundStyle(.secondary)
                }
            }
            if live != nil {
                let history = store.measures.history[interface.key, default: []]
                RateChart(
                    series: [
                        .init(id: "rx", label: String(localized: "Received"), color: .series(0), values: history.map(\.received)),
                        .init(id: "tx", label: String(localized: "Sent"), color: .series(1), values: history.map(\.sent)),
                    ], height: 130)
                users
            }
        }
    }

    private func subtitle(_ live: Interface?) -> String {
        ([interface.kind.title] + (live?.ipv4.map { "\($0)" } ?? [])).joined(separator: " · ")
    }

    @ViewBuilder
    private var users: some View {
        let apps = store.activity.values
            .filter { $0.links.contains { $0.interface == interface.key && $0.flows > 0 } }
            .map { (id: $0.id, name: store.name(of: $0.id)) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        if apps.isEmpty {
            Text("No connected apps.").font(.callout).foregroundStyle(.secondary)
        } else {
            HStack(spacing: 0) {
                ForEach(apps.prefix(12), id: \.id) { UserIcon(app: $0.id, name: $0.name) }
                if apps.count > 12 {
                    Text(verbatim: "+ \(apps.count - 12)").foregroundStyle(.secondary).padding(.leading, 3)
                }
            }
            .padding(-UserIcon.margin)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Used by \(apps.map(\.name).formatted())")
        }
    }
}

/// App that uses the interface: its name on hover, its rule on click.
private struct UserIcon: View {
    /// Around the icon, for the hover background.
    static let margin: CGFloat = 3

    @Environment(Store.self) private var store
    var app: AppID
    var name: String
    @State private var isHovered = false

    var body: some View {
        Button {
            store.showRule(of: app)
        } label: {
            AppIcon(app: app, size: 22)
                .padding(Self.margin)
                .background(isHovered ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 6))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        // Not `help`: the page is redrawn every second, and a system tooltip may
        // never get the time to show.
        .overlay(alignment: .topLeading) {
            if isHovered { tooltip.alignmentGuide(.top) { $0[.bottom] + 4 } }
        }
        .accessibilityLabel(name)
        .accessibilityHint("Shows the app’s rule")
    }

    private var tooltip: some View {
        Text(name)
            .font(.callout).lineLimit(1).fixedSize()
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(.regularMaterial, in: .rect(cornerRadius: 6))
            .overlay { RoundedRectangle(cornerRadius: 6).strokeBorder(.quaternary) }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
