import AppIntents

/// The Action Button, Back Tap, Siri and Shortcuts. An `AudioRecordingIntent` may start the
/// microphone without bringing the app to the front.
struct ToggleDictationIntent: AudioRecordingIntent, LiveActivityIntent {
    static let title: LocalizedStringResource = "Dyktuj"
    static let description = IntentDescription(
        "Pierwsze użycie zaczyna nagrywanie w tle, drugie kończy i kopiuje tekst do schowka.")

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<String> {
        .result(value: try await DictationController.shared.toggle())
    }
}

struct LoquaraShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: ToggleDictationIntent(), phrases: ["Dyktuj w \(.applicationName)"],
            shortTitle: "Dyktuj", systemImageName: "waveform")
    }
}
