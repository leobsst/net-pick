//  Published versions of NetPick, as GitHub lists them, and their notes.

import Foundation

/// Three numbers, as in the tags `release.yml` accepts.
struct Version: Comparable, CustomStringConvertible {
    private let numbers: [Int]

    init?(_ text: String) {
        let parts = (text.hasPrefix("v") ? text.dropFirst() : text[...]).split(separator: ".", omittingEmptySubsequences: false)
        numbers = parts.compactMap { $0.allSatisfy(\.isNumber) ? Int($0) : nil }
        guard parts.count == 3, numbers.count == 3 else { return nil }
    }

    var description: String { numbers.map(String.init).joined(separator: ".") }

    static func < (left: Version, right: Version) -> Bool { left.numbers.lexicographicallyPrecedes(right.numbers) }
}

struct Release {
    var version: Version
    var date: Date?
    /// Page of the version on GitHub.
    var page: URL
    var notes: String
    /// The signed disk image. `nil` while `release.yml` is still building it.
    var image: URL?
}

extension Release {
    /// Newest first, without drafts and pre-releases.
    static func list(from json: Data) throws -> [Release] {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .iso8601
        return try decoder.decode([Published].self, from: json).compactMap { published -> Release? in
            guard !published.draft, !published.prerelease, let version = Version(published.tagName) else { return nil }
            // Not the `-unsigned` one, which couldn't install its network extension.
            let image = published.assets.first { $0.name == "NetPick-\(version)-macos.dmg" }
            return Release(
                version: version, date: published.publishedAt, page: published.htmlUrl, notes: published.body ?? "",
                image: image?.browserDownloadUrl)
        }
        .sorted { $0.version > $1.version }
    }

    private struct Published: Decodable {
        struct Asset: Decodable {
            var name: String
            var browserDownloadUrl: URL
        }

        var tagName: String
        var draft: Bool
        var prerelease: Bool
        var publishedAt: Date?
        var htmlUrl: URL
        var body: String?
        var assets: [Asset]
    }
}

/// A piece of the notes, written in Markdown on GitHub.
struct NoteBlock {
    enum Kind { case heading, item, paragraph }

    var kind: Kind
    var text: AttributedString

    static func parse(_ notes: String) -> [NoteBlock] {
        var blocks: [NoteBlock] = []
        var paragraph: [String] = []
        var isCode = false
        func endParagraph() {
            if !paragraph.isEmpty { blocks.append(NoteBlock(kind: .paragraph, markdown: paragraph.joined(separator: " "))) }
            paragraph = []
        }
        for line in notes.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline) {
            let line = line.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("```") {
                endParagraph()
                isCode.toggle()
            } else if isCode || line.hasPrefix("<!--") {
                continue
            } else if line.isEmpty {
                endParagraph()
            } else if let heading = line.wholeMatch(of: /#{1,6}\s+(.+)/)?.1 {
                endParagraph()
                // The window already has this title.
                if heading.wholeMatch(of: /(?i)what.s changed/) == nil {
                    blocks.append(NoteBlock(kind: .heading, markdown: String(heading)))
                }
            } else if let item = line.wholeMatch(of: /[-*+]\s+(.+)/)?.1 {
                endParagraph()
                blocks.append(NoteBlock(kind: .item, markdown: String(item)))
            } else {
                paragraph.append(line)
            }
        }
        endParagraph()
        return blocks
    }

    private init(kind: Kind, markdown: String) {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var text = (try? AttributedString(markdown: markdown, options: options)) ?? AttributedString(markdown)
        // Only web pages: another link could open a file or an app.
        typealias Link = AttributeScopes.FoundationAttributes.LinkAttribute
        for run in text.runs where run[Link.self].map({ $0.scheme != "https" }) == true { text[run.range][Link.self] = nil }
        (self.kind, self.text) = (kind, text)
    }
}
