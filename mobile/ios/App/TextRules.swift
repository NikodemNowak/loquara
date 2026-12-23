import Foundation

/// A word the model gets wrong and what to write instead ("klod kod" → "Claude Code").
struct Replacement: Codable, Identifiable, Equatable {
    var id = UUID()
    var heard = ""
    var written = ""
}

enum TextRules {
    static func apply(_ rules: [Replacement], to text: String) -> String {
        var result = text.trimmingCharacters(in: .whitespacesAndNewlines)
        for rule in rules.sorted(by: { $0.heard.count > $1.heard.count }) {
            let words = rule.heard.split(whereSeparator: \.isWhitespace)
                .map { NSRegularExpression.escapedPattern(for: String($0)) }
            guard !words.isEmpty,
                let regex = try? NSRegularExpression(
                    pattern: "(?<![\\p{L}\\p{N}])" + words.joined(separator: "\\s+") + "(?![\\p{L}\\p{N}])",
                    options: .caseInsensitive)
            else { continue }
            result = regex.stringByReplacingMatches(
                in: result, range: NSRange(result.startIndex..., in: result),
                withTemplate: NSRegularExpression.escapedTemplate(for: rule.written))
        }
        return result
    }
}
