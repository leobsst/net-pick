//  New versions: notice in the sidebar, then notes and installation.

import SwiftUI

extension Updater {
    var installedVersion: String { current?.description ?? "0.0.0" }

    /// What the last check found, in a sentence.
    var summary: String {
        if current == nil { return String(localized: "Built on this Mac: this copy doesn’t update itself.") }
        if let available { return String(localized: "NetPick \(available.version.description) is available.") }
        if let checkFailure { return String(localized: "The check failed: \(checkFailure)") }
        guard let checkedAt else { return String(localized: "Not checked yet.") }
        return String(localized: "Up to date, checked at \(checkedAt.formatted(date: .omitted, time: .shortened)).")
    }
}

/// Only shown when there is a new version.
struct UpdateNotice: View {
    @Environment(Store.self) private var store

    var body: some View {
        if let update = store.updater.available {
            Button { store.updater.show() } label: {
                Label("NetPick \(update.version.description) is available", systemImage: "arrow.down.circle.fill")
                    .fontWeight(.medium)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.tint)
            .background(.tint.quinary, in: .rect(cornerRadius: 12))
        }
    }
}

struct UpdateSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var installation: Task<Void, Never>?

    var body: some View {
        let updater = store.updater
        VStack(alignment: .leading, spacing: 16) {
            header
            if updater.available != nil {
                notes
                if let failure = updater.installFailure {
                    Label(failure, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red)
                }
                // Already explained by the summary when there is nothing to offer.
                if let failure = updater.checkFailure {
                    Label("The last check failed: \(failure)", systemImage: "wifi.exclamationmark").foregroundStyle(.secondary)
                }
                Text(
                    store.isActive
                        ? "NetPick closes, then reopens in the new version. Meanwhile, for a few seconds, rules and kill switches don’t apply."
                        : "NetPick closes, then reopens in the new version."
                )
                .foregroundStyle(.secondary)
            }
            footer
        }
        .font(.callout)
        .fixedSize(horizontal: false, vertical: true)
        .padding(20)
        .frame(width: 520)
        .interactiveDismissDisabled(!updater.isIdle)
    }

    private var header: some View {
        HStack(spacing: 14) {
            Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 52, height: 52).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text("NetPick Updates").font(.headline)
                Text("Version \(store.updater.installedVersion)").foregroundStyle(.secondary)
                Text(store.updater.summary)
            }
        }
    }

    /// Every version since the installed one: the user may have skipped some.
    private var notes: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                ForEach(store.updater.newer, id: \.page) { ReleaseNotes(release: $0) }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(height: 280)
        .background(.quinary, in: .rect(cornerRadius: 12))
    }

    private var footer: some View {
        HStack {
            switch store.updater.phase {
            case .idle:
                if store.updater.current != nil {
                    Button("Check Again") { Task { await store.updater.check() } }
                }
            case .checking:
                ProgressView().controlSize(.small)
                Text("Checking…").foregroundStyle(.secondary)
            case .downloading(let progress):
                if let progress {
                    ProgressView(progress).progressViewStyle(.linear).labelsHidden().frame(maxWidth: 220)
                }
                Text("Downloading…").foregroundStyle(.secondary)
            case .installing:
                ProgressView().controlSize(.small)
                Text("Installing…").foregroundStyle(.secondary)
            }
            Spacer()
            if case .downloading = store.updater.phase {
                Button("Cancel", role: .cancel) { installation?.cancel() }.keyboardShortcut(.cancelAction)
            } else if store.updater.available == nil {
                Button("Close") { dismiss() }.keyboardShortcut(.defaultAction)
            } else {
                Button("Later", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                    .disabled(!store.updater.isIdle)
                Button("Install and Reopen") { installation = Task { await store.installUpdate() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!store.updater.isIdle)
            }
        }
    }
}

private struct ReleaseNotes: View {
    var release: Release

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(alignment: .firstTextBaseline) {
                Text("What’s new in \(release.version.description)").font(.headline)
                if let date = release.date {
                    Text(date, format: .dateTime.day().month().year()).foregroundStyle(.secondary)
                }
                Spacer()
                Link("GitHub", destination: release.page)
            }
            ForEach(Array(NoteBlock.parse(release.notes).enumerated()), id: \.offset) { _, block in
                switch block.kind {
                case .heading: Text(block.text).fontWeight(.semibold).padding(.top, 6)
                case .paragraph: Text(block.text)
                case .item:
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        Text(verbatim: "•").accessibilityHidden(true)
                        Text(block.text)
                    }
                }
            }
        }
        .textSelection(.enabled)
    }
}
