import ActivityKit
import AVFAudio
import AppIntents
import FluidAudio
import Observation
import UIKit

enum DictationError: Error, LocalizedError, CustomLocalizedStringResourceConvertible {
    case microphoneDenied, microphoneUnavailable, modelMissing, activitiesOff

    var localizedStringResource: LocalizedStringResource {
        switch self {
        case .microphoneDenied: "Otwórz Loquarę i pozwól na dostęp do mikrofonu."
        case .microphoneUnavailable: "Mikrofon jest teraz zajęty."
        case .modelMissing: "Otwórz Loquarę i pobierz model mowy."
        case .activitiesOff: "Włącz Aktywności na żywo dla Loquary w Ustawieniach. Bez nich iOS nie pozwala nagrywać w tle."
        }
    }
    var errorDescription: String? { String(localized: localizedStringResource) }
}

@MainActor @Observable
final class DictationController {
    static let shared = DictationController()

    enum Phase: Equatable { case idle, recording(since: Date), transcribing }

    private(set) var phase: Phase = .idle
    private(set) var lastText = ""
    var problem: String?
    let history = History()
    let settings = Settings()

    static let maximumSeconds = 20.0 * 60

    @ObservationIgnored private let recorder = Recorder()
    @ObservationIgnored private var activity: Activity<DictationActivityAttributes>?
    @ObservationIgnored private var audioURL: URL?
    @ObservationIgnored private var ahead: Task<Void, Never>?
    @ObservationIgnored private var reuse: CohereWindowReuseContext?
    @ObservationIgnored private var recovering = false
    private static let recordings = URL.applicationSupportDirectory.appending(path: "Recordings")

    var level: Float { recorder.currentLevel }

    private init() {
        recorder.onInterrupted = { Task { @MainActor in await DictationController.shared.finish() } }
        DictationCommands.shared.finish = { await DictationController.shared.finish() }
        DictationCommands.shared.cancel = { await DictationController.shared.cancel() }
    }

    /// Starts, or finishes and returns the text.
    func toggle() async throws -> String {
        switch phase {
        case .idle:
            try await start()
            return ""
        case .recording:
            await finish()
            return lastText
        case .transcribing:
            return ""
        }
    }

    func start() async throws {
        guard phase == .idle else { return }
        problem = nil
        let inForeground = UIApplication.shared.applicationState == .active
        guard settings.model.isDownloaded else { throw DictationError.modelMissing }
        switch AVAudioApplication.shared.recordPermission {
        case .granted: break
        case .undetermined where inForeground:
            guard await AVAudioApplication.requestRecordPermission() else { throw DictationError.microphoneDenied }
        default: throw DictationError.microphoneDenied
        }
        guard phase == .idle else { return }

        // iOS lets an app start the microphone from the background only with a Live Activity up.
        await endLeftoverActivities()
        let now = Date()
        activity = try? Activity.request(
            attributes: DictationActivityAttributes(),
            content: .init(state: .init(stage: .recording, startedAt: now), staleDate: nil))
        guard activity != nil || inForeground else { throw DictationError.activitiesOff }

        try FileManager.default.createDirectory(at: Self.recordings, withIntermediateDirectories: true)
        let url = Self.recordings.appending(path: "\(UUID().uuidString).caf")
        audioURL = url
        do {
            try recorder.start(to: url)
        } catch {
            discardAudio()
            await endActivity(.failed, message: DictationError.microphoneUnavailable.errorDescription ?? "")
            throw DictationError.microphoneUnavailable
        }
        phase = .recording(since: now)
        lastText = ""
        reuse = settings.model == .cohereNano ? CohereWindowReuseContext(maximumEntries: 48) : nil
        ahead = Task { await self.workAhead() }
    }

    /// Loads the model while the person talks, then decodes each full window as it fills up.
    private func workAhead() async {
        let (model, language, clean, reuse) = (settings.model, settings.language, settings.clean, self.reuse)
        try? await SpeechEngine.shared.prepare(model)
        var next = CohereAsrConfig.maxAudioSeconds
        while !Task.isCancelled, case .recording = phase {
            let count = recorder.sampleCount
            if Double(count) / Recorder.sampleRate >= Self.maximumSeconds {
                Task { await self.finish() }
                return
            }
            if let reuse, count >= Int(next) * CohereAsrConfig.sampleRate {
                _ = try? await SpeechEngine.shared.transcribe(
                    recorder.prefix(Int(next) * CohereAsrConfig.sampleRate),
                    model: model, language: language, clean: clean, reuse: reuse)
                next += CohereAsrConfig.chunkHopSeconds
            } else {
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    func finish() async {
        guard case .recording(let since) = phase else { return }
        phase = .transcribing
        // The microphone kept the app awake; from here a background task has to.
        let assertion = BackgroundAssertion()
        defer { assertion.end() }
        let samples = recorder.stop()
        await activity?.update(.init(state: .init(stage: .transcribing, startedAt: since), staleDate: nil))
        ahead?.cancel()
        await ahead?.value
        ahead = nil

        do {
            let text = try await text(from: samples, reuse: reuse)
            reuse = nil
            discardAudio()
            if text.isEmpty {
                problem = "Nic nie usłyszałem."
                await endActivity(.failed, message: "Nic nie usłyszałem")
            } else {
                deliver(text, seconds: Double(samples.count) / Recorder.sampleRate)
                await endActivity(.copied, message: String(text.prefix(140)))
            }
        } catch {
            // The audio stays on disk and is transcribed the next time the app opens.
            audioURL = nil
            reuse = nil
            problem = "Nie udało się przepisać. Nagranie jest zapisane, spróbuję ponownie po otwarciu aplikacji."
            await endActivity(.failed, message: "Nagranie zapisane. Otwórz Loquarę.")
        }
        phase = .idle
    }

    func cancel() async {
        guard case .recording = phase else { return }
        phase = .transcribing
        _ = recorder.stop()
        ahead?.cancel()
        ahead = nil
        reuse = nil
        discardAudio()
        await activity?.end(nil, dismissalPolicy: .immediate)
        activity = nil
        phase = .idle
    }

    private func text(from samples: [Float], reuse: CohereWindowReuseContext?) async throws -> String {
        // Models invent words for silence, so it never reaches them.
        guard samples.count > Int(Recorder.sampleRate * 0.3), samples.contains(where: { abs($0) > 0.003 }) else {
            return ""
        }
        let raw = try await SpeechEngine.shared.transcribe(
            samples, model: settings.model, language: settings.language, clean: settings.clean, reuse: reuse)
        return TextRules.apply(settings.replacements, to: raw)
    }

    private func deliver(_ text: String, seconds: Double) {
        lastText = text
        UIPasteboard.general.string = text
        let entry = HistoryEntry(text: text, seconds: seconds)
        history.add(entry)
        SharedTranscript(id: entry.id, text: text, date: entry.date).save()
    }

    /// Transcribes recordings an earlier run left behind.
    func recoverRecordings() async {
        guard !recovering, phase == .idle, settings.model.isDownloaded else { return }
        recovering = true
        defer { recovering = false }
        let files = (try? FileManager.default.contentsOfDirectory(at: Self.recordings, includingPropertiesForKeys: nil)) ?? []
        for url in files where url != audioURL {
            guard let samples = try? AudioConverter().resampleAudioFile(url) else {
                try? FileManager.default.removeItem(at: url)
                continue
            }
            guard let text = try? await text(from: samples, reuse: nil) else { return }
            if !text.isEmpty {
                history.add(HistoryEntry(text: text, seconds: Double(samples.count) / Recorder.sampleRate))
                problem = nil
            }
            try? FileManager.default.removeItem(at: url)
        }
    }

    private func discardAudio() {
        if let audioURL { try? FileManager.default.removeItem(at: audioURL) }
        audioURL = nil
    }

    private func endActivity(_ stage: DictationActivityAttributes.Stage, message: String) async {
        guard let activity else { return }
        self.activity = nil
        let content = ActivityContent(
            state: DictationActivityAttributes.ContentState(stage: stage, startedAt: Date(), message: message),
            staleDate: nil)
        // The alert is what makes the phone buzz and the island open with the result.
        await activity.update(
            content,
            alertConfiguration: AlertConfiguration(
                title: stage == .copied ? "Skopiowane" : "Loquara", body: "\(message)", sound: .default))
        await activity.end(content, dismissalPolicy: .after(.now + 6))
    }

    private func endLeftoverActivities() async {
        for old in Activity<DictationActivityAttributes>.activities {
            await old.end(nil, dismissalPolicy: .immediate)
        }
    }

    #if targetEnvironment(simulator)
    /// Fills the screens for CI screenshots; the simulator has no microphone or model.
    func showDemo(recording: Bool) {
        lastText = "Przejrzyj ten pull request, znajdź błędy w obsłudze sesji i zaproponuj poprawki, ale niczego jeszcze nie zmieniaj."
        guard recording else { return }
        let since = Date().addingTimeInterval(-42)
        phase = .recording(since: since)
        activity = try? Activity.request(
            attributes: DictationActivityAttributes(),
            content: .init(state: .init(stage: .recording, startedAt: since), staleDate: nil))
    }
    #endif
}

@MainActor
private final class BackgroundAssertion {
    private var id = UIBackgroundTaskIdentifier.invalid
    init() {
        id = UIApplication.shared.beginBackgroundTask(withName: "Transkrypcja") { [weak self] in
            MainActor.assumeIsolated { self?.end() }
        }
    }
    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
