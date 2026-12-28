//  Looks for new versions of NetPick and downloads them.

import Foundation
import Observation

@MainActor @Observable
final class Updater {
    enum Phase {
        case idle
        case checking
        case downloading(Progress?)
        /// Until NetPick quits: the new version reopens it.
        case installing
    }

    /// The window that shows the updates.
    var isShown = false
    private(set) var phase = Phase.idle
    /// Versions newer than this one, newest first. The first one is offered; the
    /// others only have their notes shown.
    private(set) var newer: [Release] = []
    private(set) var checkedAt: Date?
    /// Why the last check or the last installation failed.
    private(set) var checkFailure: String?
    private(set) var installFailure: String?

    /// `nil` for a local build, numbered 0.0.0: it doesn't update itself.
    let current: Version? = {
        let number = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        return number == "0.0.0" ? nil : number.flatMap(Version.init)
    }()

    var available: Release? { newer.first }

    var isIdle: Bool {
        if case .idle = phase { true } else { false }
    }

    func show() {
        isShown = true
        Task { await check() }
    }

    // MARK: Checking

    /// Checks at launch, then every 6 hours, or 10 minutes after a failure.
    func run(_ preferences: Preferences) async {
        while !Task.isCancelled {
            if preferences.checksForUpdates { await check() }
            try? await Task.sleep(for: checkFailure == nil ? .seconds(6 * 3600) : .seconds(600))
        }
    }

    func check() async {
        guard isIdle, let current else { return }
        phase = .checking
        do {
            let newer = try await ReleaseFeed.fetch().filter { $0.version > current }
            // A version without its disk image yet isn't offered.
            self.newer = Array(newer.drop { $0.image == nil })
            (checkedAt, checkFailure) = (.now, nil)
        } catch {
            checkFailure = error.localizedDescription
        }
        phase = .idle
    }

    // MARK: Installation

    /// Installs the version offered, then reopens NetPick. `pause` stops the
    /// rules before the app is replaced, `resume` brings them back if that fails.
    func install(pause: () async -> Void, resume: () -> Void) async {
        guard isIdle, let release = available, let image = release.image else { return }
        (phase, installFailure) = (.downloading(nil), nil)
        do {
            let installer = try UpdateInstaller()
            defer { installer.cleanUp() }
            try await installer.download(image) { progress in
                Task { @MainActor in
                    if case .downloading = self.phase { self.phase = .downloading(progress) }
                }
            }
            phase = .installing
            try await installer.unpack(release.version)
            await pause()
            do {
                try installer.replaceApp()
                installer.cleanUp()
                try UpdateInstaller.reopen()
            } catch {
                resume()
                throw error
            }
        } catch {
            phase = .idle
            // Canceled by the user: nothing to explain.
            if !Task.isCancelled { installFailure = error.localizedDescription }
        }
    }
}

private enum ReleaseFeed {
    /// The first address only redirects to GitHub: if the repository moves, the
    /// copies already installed still find it. GitHub is asked directly when it
    /// doesn't answer.
    private static let addresses = [
        "https://git.blam-prod.fr/netpick/api/releases?per_page=30",
        "https://api.github.com/repos/leobsst/net-pick/releases?per_page=30",
    ].map { URL(string: $0)! }

    static func fetch() async throws -> [Release] {
        var failure: (any Error)?
        for address in addresses {
            do {
                var request = URLRequest(url: address, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
                request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
                let (json, response) = try await URLSession.shared.data(for: request)
                try UpdateError.check(response)
                return try Release.list(from: json)
            } catch {
                failure = error
            }
        }
        throw failure!
    }
}

enum UpdateError: LocalizedError {
    case rateLimited, refused(Int), wrongFolder, unreadable, untrusted
    case needsMacOS(String)

    static func check(_ response: URLResponse) throws {
        guard let response = response as? HTTPURLResponse, response.statusCode != 200 else { return }
        let isRateLimited =
            response.statusCode == 429
            || response.statusCode == 403 && response.value(forHTTPHeaderField: "X-RateLimit-Remaining") == "0"
        throw isRateLimited ? UpdateError.rateLimited : .refused(response.statusCode)
    }

    var errorDescription: String? {
        switch self {
        case .rateLimited: String(localized: "GitHub is receiving too many requests from your network. Try again later.")
        case .refused(let code): String(localized: "GitHub answered with an error (code \(code)).")
        case .wrongFolder:
            String(localized: "NetPick can’t replace itself in its current folder. Download the new version from GitHub and install it by hand.")
        case .unreadable: String(localized: "The downloaded disk image can’t be read.")
        case .untrusted: String(localized: "The downloaded app doesn’t have NetPick’s signature. It wasn’t installed.")
        case .needsMacOS(let version): String(localized: "This version needs macOS \(version) or later.")
        }
    }
}
