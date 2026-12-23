import ActivityKit
import AppIntents
import Foundation

struct DictationActivityAttributes: ActivityAttributes {
    enum Stage: String, Codable, Hashable, Sendable {
        case recording, transcribing, copied, failed
    }

    struct ContentState: Codable, Hashable, Sendable {
        var stage: Stage
        var startedAt: Date
        /// The start of the finished text, or why there is none.
        var message: String = ""
    }
}

/// Carries Live Activity buttons to the app. iOS runs a `LiveActivityIntent` in the app's
/// process, where the controller registers itself; the widget only needs the types.
@MainActor
final class DictationCommands {
    static let shared = DictationCommands()
    var finish: (() async -> Void)?
    var cancel: (() async -> Void)?
}

struct FinishDictationIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Zakończ dyktowanie"
    static let isDiscoverable = false
    func perform() async throws -> some IntentResult {
        await DictationCommands.shared.finish?()
        return .result()
    }
}

struct CancelDictationIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Odrzuć nagranie"
    static let isDiscoverable = false
    func perform() async throws -> some IntentResult {
        await DictationCommands.shared.cancel?()
        return .result()
    }
}
