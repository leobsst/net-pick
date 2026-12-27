//  Elements shared by the pages.

import SwiftUI

func bytes(_ value: Double) -> String {
    value < 1000 ? String(localized: "\(Int(value)) B", comment: "Bytes, below one kilobyte") : Int64(value).formatted(.byteCount(style: .decimal))
}

func rate(_ value: Double) -> String { bytes(value) + "/s" }

extension Kind {
    var title: String {
        switch self {
        case .ethernet: "Ethernet"
        case .wifi: "Wi-Fi"
        case .usbTether: String(localized: "USB tethering")
        case .cellular: String(localized: "Cellular")
        case .bluetooth: "Bluetooth"
        case .vpn: "VPN"
        case .other: String(localized: "Other", comment: "Kind of interface")
        }
    }
    var symbol: String {
        switch self {
        case .ethernet: "cable.connector"
        case .wifi: "wifi"
        case .usbTether: "iphone"
        case .cellular: "antenna.radiowaves.left.and.right"
        case .bluetooth: "dot.radiowaves.left.and.right"
        case .vpn: "lock.shield"
        case .other: "network"
        }
    }
}

extension Color {
    /// Line colors that color-blind people can tell apart, in light and dark. The
    /// order matters. Beyond eight, gray rather than an ambiguous hue.
    static func series(_ slot: Int) -> Color {
        slot < palette.count ? palette[slot] : .gray
    }

    private static let palette: [Color] = zip(
        [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647],
        [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263]
    ).map { light, dark in
        Color(
            nsColor: NSColor(name: nil) {
                NSColor(hex: $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light)
            })
    }
}

extension NSColor {
    fileprivate convenience init(hex: Int) {
        self.init(
            srgbRed: CGFloat(hex >> 16) / 255, green: CGFloat(hex >> 8 & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255,
            alpha: 1)
    }
}

extension Store {
    /// The color follows the interface, not its position on screen.
    func color(of key: InterfaceKey) -> Color {
        let target = key == anyVPN ? host.interfaces.first { $0.online && $0.kind == .vpn }?.key : key
        return .series(config.known.firstIndex { $0.key == target } ?? .max)
    }

    func labelWithState(of key: InterfaceKey) -> String {
        isOnline(key) ? label(of: key) : String(localized: "\(label(of: key)) (unavailable)")
    }
}

struct AppIcon: View {
    var app: AppID
    var size: CGFloat = 24

    var body: some View {
        Group {
            if let icon = AppAppearance.of(app).icon {
                Image(nsImage: icon).resizable()
            } else {
                Image(systemName: "app.dashed").resizable().foregroundStyle(.secondary).padding(size / 8)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct InterfaceDot: View {
    @Environment(Store.self) private var store
    var key: InterfaceKey

    var body: some View {
        Circle().fill(store.color(of: key)).frame(width: 8, height: 8).accessibilityHidden(true)
    }
}

struct RateLabel: View {
    var value: Rate

    var body: some View {
        HStack(spacing: 12) {
            Text(verbatim: "↓ \(rate(value.received))").accessibilityLabel("Received: \(rate(value.received))")
            Text(verbatim: "↑ \(rate(value.sent))").accessibilityLabel("Sent: \(rate(value.sent))")
        }
        .font(.callout.monospacedDigit())
        .foregroundStyle(.secondary)
    }
}

struct Card<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) { content }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.quinary, in: .rect(cornerRadius: 12))
    }
}

/// Switch with its explanation.
struct ExplainedToggle: View {
    var title: LocalizedStringKey
    var help: LocalizedStringKey
    @Binding var isOn: Bool

    var body: some View {
        Toggle(isOn: $isOn) {
            Text(title)
            Text(help)
        }
    }
}

/// Choice of an interface, or of none.
struct InterfacePicker: View {
    @Environment(Store.self) private var store
    var title: LocalizedStringKey
    var none: LocalizedStringKey
    var excluded: [InterfaceKey] = []
    @Binding var selection: InterfaceKey?

    var body: some View {
        Picker(title, selection: $selection) {
            Text(none).tag(InterfaceKey?.none)
            Divider()
            ForEach(store.choices(keeping: [selection].compactMap { $0 }).filter { !excluded.contains($0) }, id: \.self) {
                Label(store.labelWithState(of: $0), systemImage: store.kind(of: $0).symbol).tag(Optional($0))
            }
        }
    }
}
