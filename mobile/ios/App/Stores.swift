import Foundation
import Observation

struct HistoryEntry: Codable, Identifiable, Equatable {
    var id = UUID()
    var text: String
    var date = Date()
    var seconds: Double
}

@MainActor @Observable
final class History {
    private(set) var entries: [HistoryEntry] = []
    private let url = URL.applicationSupportDirectory.appending(path: "history.json")

    init() {
        if let data = try? Data(contentsOf: url) {
            entries = (try? JSONDecoder().decode([HistoryEntry].self, from: data)) ?? []
        }
    }

    func add(_ entry: HistoryEntry) {
        entries.insert(entry, at: 0)
        if entries.count > 200 { entries.removeLast(entries.count - 200) }
        save()
    }

    func remove(_ entry: HistoryEntry) {
        entries.removeAll { $0.id == entry.id }
        save()
    }

    func clear() {
        entries = []
        save()
    }

    private func save() {
        try? FileManager.default.createDirectory(at: .applicationSupportDirectory, withIntermediateDirectories: true)
        // Readable after the first unlock: a dictation can finish with the phone locked.
        try? JSONEncoder().encode(entries).write(
            to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}

@MainActor @Observable
final class Settings {
    private let defaults = UserDefaults.standard
    var model: SpeechModel { didSet { defaults.set(model.rawValue, forKey: "model") } }
    var language: DictationLanguage { didSet { defaults.set(language.rawValue, forKey: "language") } }
    var clean: Bool { didSet { defaults.set(clean, forKey: "clean") } }
    var replacements: [Replacement] {
        didSet { defaults.set(try? JSONEncoder().encode(replacements), forKey: "replacements") }
    }

    init() {
        model = defaults.string(forKey: "model").flatMap(SpeechModel.init) ?? .cohereNano
        language = defaults.string(forKey: "language").flatMap(DictationLanguage.init) ?? .polish
        clean = defaults.object(forKey: "clean") as? Bool ?? true
        replacements =
            defaults.data(forKey: "replacements")
            .flatMap { try? JSONDecoder().decode([Replacement].self, from: $0) } ?? []
    }
}
