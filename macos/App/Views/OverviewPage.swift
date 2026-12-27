import SwiftUI

struct OverviewPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        let online = store.host.interfaces.filter(\.online)
        let active = store.activity.values.filter(\.isActive).map { (app: $0, name: store.name(of: $0.id)) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        // A VPN's traffic goes out through a physical interface: adding it to the
        // total would count it twice.
        let total = online.filter { $0.kind != .vpn }.map { store.rate(of: $0.key) }
        ScrollView {
            VStack(spacing: 16) {
                let traffic = HStack(spacing: 16) {
                    Tile(label: "Total received", value: rate(total.map(\.received).reduce(0, +)))
                    Tile(label: "Total sent", value: rate(total.map(\.sent).reduce(0, +)))
                }
                let counts = HStack(spacing: 16) {
                    Tile(label: "Active interfaces", value: "\(online.count)")
                    Tile(label: "Connected apps", value: "\(active.count)")
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 16) { traffic; counts }.frame(minWidth: 720)
                    VStack(spacing: 16) { traffic; counts }
                }
                Card {
                    Text("Speed by interface").font(.headline)
                    RateChart(
                        series: online.map { interface in
                            RateChart.Series(
                                id: interface.key, label: interface.label, color: store.color(of: interface.key),
                                values: store.measures.history[interface.key, default: []].map(\.total))
                        }, height: 220)
                }
                Card {
                    Text("Who uses which network").font(.headline)
                    if active.isEmpty { Text("No active connections.").foregroundStyle(.secondary) }
                    VStack(spacing: 2) {
                        ForEach(active, id: \.app.id) { app, name in UserRow(app: app, name: name) }
                    }
                    Text("Speed is measured for apps that have a rule, while rules are active.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .padding(20)
        }
        .toolbar { ChartRangePicker() }
    }
}

private struct Tile: View {
    var label: LocalizedStringKey
    var value: String

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 4) {
                Text(label).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                Text(value).font(.title2.weight(.medium).monospacedDigit()).lineLimit(1).minimumScaleFactor(0.7)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct UserRow: View {
    @Environment(Store.self) private var store
    var app: AppActivity
    var name: String
    @State private var isHovered = false

    var body: some View {
        Button {
            (store.selectedApp, store.page) = (app.id, .applications)
        } label: {
            HStack(spacing: 10) {
                AppIcon(app: app.id)
                Text(name).lineLimit(1).frame(width: 180, alignment: .leading)
                HStack(spacing: 14) {
                    ForEach(app.links.filter { $0.flows > 0 }) { link in
                        HStack(spacing: 5) {
                            InterfaceDot(key: link.interface)
                            Text(store.label(of: link.interface)).lineLimit(1)
                        }
                    }
                }
                .font(.callout)
                Spacer(minLength: 0)
                if let rate = app.rate { RateLabel(value: rate) }
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
            }
            .padding(.vertical, 5).padding(.horizontal, 8)
            .background(isHovered ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .padding(.horizontal, -8)
        .onHover { isHovered = $0 }
        .accessibilityHint("Shows the app’s rule")
    }
}
