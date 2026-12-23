import CoreML
import FluidAudio
import Foundation

enum SpeechModel: String, CaseIterable, Identifiable, Codable, Sendable {
    case cohereNano, parakeet
    var id: String { rawValue }
    var name: String { self == .cohereNano ? "Cohere Transcribe 2 Nano" : "Parakeet v3" }
    var note: String {
        self == .cohereNano
            ? "14 języków, usuwa „yyy” i powtórzenia"
            : "25 języków, zapisuje wszystko dosłownie"
    }

    private var downloadedKey: String { "downloaded.\(rawValue)" }
    var folder: URL {
        self == .cohereNano
            ? MLModelConfigurationUtils.defaultModelsDirectory(for: .cohereTranscribe2NanoCoreml)
            : AsrModels.defaultCacheDirectory(for: .v3)
    }
    var isDownloaded: Bool {
        UserDefaults.standard.bool(forKey: downloadedKey) && FileManager.default.fileExists(atPath: folder.path)
    }
    func setDownloaded(_ value: Bool) { UserDefaults.standard.set(value, forKey: downloadedKey) }
}

enum DictationLanguage: String, CaseIterable, Identifiable, Sendable {
    case polish = "pl", english = "en", automatic = "auto"
    var id: String { rawValue }
    var name: String {
        switch self {
        case .polish: "Polski"
        case .english: "Angielski"
        case .automatic: "Wykryj"
        }
    }
}

/// Runs the chosen model. Everything stays on the CPU and Neural Engine: iOS doesn't let an
/// app use the GPU from the background, which is where most dictations end.
actor SpeechEngine {
    static let shared = SpeechEngine()

    private enum Loaded {
        case cohere(CoherePipeline.LoadedModels)
        case parakeet(AsrManager)
    }
    private var loaded: (model: SpeechModel, engine: Loaded)?
    private var loading: (model: SpeechModel, task: Task<Loaded, Error>)?
    private let pipeline = CoherePipeline()

    func download(_ model: SpeechModel, progress: @escaping @Sendable (Double) -> Void) async throws {
        // The library counts a transfer as the first half and compiling as the second.
        let report: ProgressHandler = { update in
            if case .compiling = update.phase { progress(1) } else { progress(min(1, update.fractionCompleted * 2)) }
        }
        switch model {
        case .cohereNano:
            try await ModelHub.download(
                .cohereTranscribe2NanoCoreml, to: MLModelConfigurationUtils.defaultModelsDirectory(),
                variant: "base", progressHandler: report)
        case .parakeet:
            _ = try await AsrModels.download(version: .v3, progressHandler: report)
        }
        var folder = model.folder
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        model.setDownloaded(true)
    }

    func delete(_ model: SpeechModel) {
        if loaded?.model == model { loaded = nil }
        model.setDownloaded(false)
        try? FileManager.default.removeItem(at: model.folder)
    }

    func prepare(_ model: SpeechModel) async throws {
        _ = try await engine(for: model)
    }

    private func engine(for model: SpeechModel) async throws -> Loaded {
        if let loaded, loaded.model == model { return loaded.engine }
        if let loading, loading.model == model { return try await loading.task.value }
        guard model.isDownloaded else { throw DictationError.modelMissing }
        loaded = nil
        let task = Task { try await Self.load(model) }
        loading = (model, task)
        defer { if loading?.model == model { loading = nil } }
        let engine = try await task.value
        loaded = (model, engine)
        return engine
    }

    private static func load(_ model: SpeechModel) async throws -> Loaded {
        switch model {
        case .cohereNano:
            // The word timestamp heads would load on the GPU, and dictation has no use for them.
            return .cohere(
                try await CoherePipeline.loadModels(
                    encoderDir: model.folder, decoderDir: model.folder, vocabDir: model.folder,
                    model: .transcribe2Nano, computeUnits: .cpuAndNeuralEngine, wordTimestamps: false))
        case .parakeet:
            let models = try await AsrModels.loadFromCache(version: .v3, encoderComputeUnits: .cpuAndNeuralEngine)
            return .parakeet(AsrManager(models: models))
        }
    }

    /// `reuse` keeps windows decoded while the person was still talking, so a long dictation
    /// only waits for its last one.
    func transcribe(
        _ samples: [Float], model: SpeechModel, language: DictationLanguage, clean: Bool,
        reuse: CohereWindowReuseContext?
    ) async throws -> String {
        switch try await engine(for: model) {
        case .cohere(let models):
            let spoken: CohereAsrConfig.Language? =
                switch language {
                case .polish: .polish
                case .english: .english
                case .automatic: nil
                }
            return try await pipeline.transcribeLong(
                audio: samples, models: models, language: spoken,
                transcriptMode: clean ? .clean : .verbatim, skipSilentWindows: true, reuse: reuse
            ).text
        case .parakeet(let manager):
            let spoken: Language? =
                switch language {
                case .polish: .polish
                case .english: .english
                case .automatic: nil
                }
            var state = TdtDecoderState.make(decoderLayers: await manager.decoderLayerCount)
            return try await manager.transcribe(samples, decoderState: &state, language: spoken).text
        }
    }
}
