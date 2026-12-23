import AVFAudio
import Foundation

/// Records the microphone as 16 kHz mono: in memory for the model, and in a file so that a
/// dictation survives the app being closed.
final class Recorder: @unchecked Sendable {
    static let sampleRate = 16_000.0

    private let lock = NSLock()
    private var engine = AVAudioEngine()
    private var samples: [Float] = []
    private var file: AVAudioFile?
    private var level: Float = 0
    private var running = false
    private var observers: [NSObjectProtocol] = []

    /// The microphone was taken away (a phone call, a failed route change).
    var onInterrupted: (@Sendable () -> Void)?

    init() {
        let center = NotificationCenter.default
        observers.append(
            center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) {
                [weak self] note in
                let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
                if raw == AVAudioSession.InterruptionType.began.rawValue { self?.interrupted() }
            })
        observers.append(
            center.addObserver(forName: .AVAudioEngineConfigurationChange, object: nil, queue: .main) {
                [weak self] _ in self?.routeChanged()
            })
    }

    func start(to url: URL) throws {
        let session = AVAudioSession.sharedInstance()
        // Mixing keeps a video or music playing; A2DP keeps it on the headphones, in full
        // quality, while the iPhone's own microphone records.
        try session.setCategory(
            .playAndRecord, mode: .default,
            options: [.mixWithOthers, .defaultToSpeaker, .allowBluetoothA2DP])
        try session.setActive(true)
        let output = try AVAudioFile(
            forWriting: url,
            settings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: Self.sampleRate,
                AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
                AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
            ],
            commonFormat: .pcmFormatFloat32, interleaved: false)
        lock.withLock {
            samples = []
            file = output
            level = 0
            running = true
        }
        do {
            try startEngine()
        } catch {
            _ = stop()
            throw error
        }
    }

    /// Stops and returns everything recorded.
    func stop() -> [Float] {
        let recorded = lock.withLock {
            running = false
            let taken = samples
            samples = []
            file = nil
            level = 0
            return taken
        }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        return recorded
    }

    var currentLevel: Float { lock.withLock { level } }
    var sampleCount: Int { lock.withLock { samples.count } }
    func prefix(_ count: Int) -> [Float] { lock.withLock { Array(samples.prefix(count)) } }

    private func startEngine() throws {
        // A fresh engine picks up the current route's sample rate; an old one keeps the
        // previous format, and `installTap` then raises an exception Swift can't catch.
        engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
            let target = AVAudioFormat(
                commonFormat: .pcmFormatFloat32, sampleRate: Self.sampleRate, channels: 1, interleaved: false),
            let converter = AVAudioConverter(from: format, to: target)
        else { throw DictationError.microphoneUnavailable }
        input.installTap(onBus: 0, bufferSize: 4_096, format: format) { [weak self] buffer, _ in
            self?.append(buffer, converter: converter, target: target)
        }
        engine.prepare()
        try engine.start()
    }

    private func append(_ buffer: AVAudioPCMBuffer, converter: AVAudioConverter, target: AVAudioFormat) {
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * target.sampleRate / buffer.format.sampleRate) + 32
        guard let output = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return }
        var consumed = false
        converter.convert(to: output, error: nil) { _, status in
            if consumed {
                status.pointee = .noDataNow
                return nil
            }
            consumed = true
            status.pointee = .haveData
            return buffer
        }
        guard output.frameLength > 0, let channel = output.floatChannelData?[0] else { return }
        let chunk = UnsafeBufferPointer(start: channel, count: Int(output.frameLength))
        let power = chunk.reduce(Float(0)) { $0 + $1 * $1 } / Float(chunk.count)
        let decibels = 10 * log10(max(power, 1e-9))
        lock.withLock {
            guard running else { return }
            samples.append(contentsOf: chunk)
            try? file?.write(from: output)
            level = max(0, min(1, (decibels + 50) / 40))
        }
    }

    private func interrupted() {
        if lock.withLock({ running }) { onInterrupted?() }
    }

    /// Headphones plugged in or out: the engine stops itself, so carry on with the new route.
    private func routeChanged() {
        guard lock.withLock({ running }), !engine.isRunning else { return }
        engine.inputNode.removeTap(onBus: 0)
        do { try startEngine() } catch { interrupted() }
    }
}
