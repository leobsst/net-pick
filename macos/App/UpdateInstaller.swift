//  Downloads a version, checks it and puts it in place of the running app.

import AppKit
import Security

struct UpdateInstaller: Sendable {
    /// Temporary folder on the volume of the app, so that replacing it is a
    /// simple exchange.
    private let folder: URL
    private var image: URL { folder.appending(path: "NetPick.dmg") }
    private var staged: URL { folder.appending(path: "NetPick.app") }

    init() throws {
        let app = Bundle.main.bundleURL
        let files = FileManager.default
        // Checked before downloading. Also false for an app opened from its disk
        // image, or that macOS runs from a hidden copy.
        guard files.isWritableFile(atPath: app.path), files.isWritableFile(atPath: app.deletingLastPathComponent().path)
        else { throw UpdateError.wrongFolder }
        folder = try files.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: app, create: true)
    }

    func cleanUp() { try? FileManager.default.removeItem(at: folder) }

    // MARK: Download

    func download(_ address: URL, started: @escaping @Sendable (Progress) -> Void) async throws {
        let (file, response) = try await URLSession.shared.download(from: address, delegate: TaskObserver(started: started))
        defer { try? FileManager.default.removeItem(at: file) }
        try UpdateError.check(response)
        try FileManager.default.moveItem(at: file, to: image)
    }

    private final class TaskObserver: NSObject, URLSessionTaskDelegate {
        private let started: @Sendable (Progress) -> Void

        init(started: @escaping @Sendable (Progress) -> Void) { self.started = started }

        func urlSession(_ session: URLSession, didCreateTask task: URLSessionTask) { started(task.progress) }
    }

    // MARK: Checks

    /// Takes the app out of the disk image and makes sure it is this version.
    func unpack(_ version: Version) async throws {
        let volume = folder.appending(path: "volume")
        try FileManager.default.createDirectory(at: volume, withIntermediateDirectories: false)
        guard await hdiutil("attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", volume.path, image.path)
        else { throw UpdateError.unreadable }
        let copy = Result { try FileManager.default.copyItem(at: volume.appending(path: "NetPick.app"), to: staged) }
        _ = await hdiutil("detach", "-force", volume.path)
        try copy.get()

        try checkSignature()
        // Protected by the signature: an old version can't be passed off as a new one.
        let info = NSDictionary(contentsOf: staged.appending(path: "Contents/Info.plist"))
        guard info?["CFBundleShortVersionString"] as? String == version.description else { throw UpdateError.untrusted }
        if let system = info?["LSMinimumSystemVersion"] as? String, !Self.runs(on: system) {
            throw UpdateError.needsMacOS(system)
        }
    }

    /// The new app must meet the requirement macOS uses to recognize this one:
    /// same identifier, same Apple developer. No update without a certificate.
    private func checkSignature() throws {
        var running: SecCode?
        var installed: SecStaticCode?
        var requirement: SecRequirement?
        var new: SecStaticCode?
        let everything = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate)
        guard SecCodeCopySelf([], &running) == errSecSuccess, let running,
            SecCodeCopyStaticCode(running, [], &installed) == errSecSuccess, let installed,
            SecCodeCopyDesignatedRequirement(installed, [], &requirement) == errSecSuccess, let requirement,
            SecStaticCodeCreateWithPath(staged as CFURL, [], &new) == errSecSuccess, let new,
            SecStaticCodeCheckValidity(new, everything, requirement) == errSecSuccess
        else { throw UpdateError.untrusted }
    }

    private static func runs(on system: String) -> Bool {
        let numbers = system.split(separator: ".").map { Int($0) ?? 0 } + [0, 0, 0]
        return ProcessInfo.processInfo.isOperatingSystemAtLeast(
            OperatingSystemVersion(majorVersion: numbers[0], minorVersion: numbers[1], patchVersion: numbers[2]))
    }

    private func hdiutil(_ arguments: String...) async -> Bool {
        await withCheckedContinuation { done in
            let process = Process()
            process.executableURL = URL(filePath: "/usr/bin/hdiutil")
            process.arguments = arguments
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            process.terminationHandler = { done.resume(returning: $0.terminationStatus == 0) }
            do { try process.run() } catch { done.resume(returning: false) }
        }
    }

    // MARK: Replacement

    func replaceApp() throws {
        _ = try FileManager.default.replaceItemAt(
            Bundle.main.bundleURL, withItemAt: staged, options: .usingNewMetadataOnly)
    }

    /// The new version only opens once this one has quit: together, they would
    /// compete for the network extension.
    @MainActor
    static func reopen() throws {
        let process = Process()
        process.executableURL = URL(filePath: "/bin/sh")
        process.arguments = [
            "-c", #"(while kill -0 "$0" 2> /dev/null; do sleep 0.2; done; open "$1") &"#,
            String(ProcessInfo.processInfo.processIdentifier), Bundle.main.bundlePath,
        ]
        try process.run()
        // An open sheet would keep the app from quitting.
        for window in NSApp.windows { window.preventsApplicationTerminationWhenModal = false }
        NSApp.terminate(nil)
    }
}
