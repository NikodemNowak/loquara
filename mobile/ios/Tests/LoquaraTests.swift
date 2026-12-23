import FluidAudio
import XCTest
@testable import Loquara

final class LoquaraTests: XCTestCase {
    func testReplacementsMatchWholeWordsInAnyCase() {
        let rules = [Replacement(heard: "klod kod", written: "Claude Code"), Replacement(heard: "klod", written: "Claude")]
        XCTAssertEqual(
            TextRules.apply(rules, to: " Odpal Klod  kod, a klod niech czeka. Klodka zostaje. "),
            "Odpal Claude Code, a Claude niech czeka. Klodka zostaje.")
    }

    func testReplacementsTreatSymbolsLiterally() {
        let rules = [Replacement(heard: "c++", written: "C$1"), Replacement()]
        XCTAssertEqual(TextRules.apply(rules, to: "piszę w c++ dziś"), "piszę w C$1 dziś")
    }

    func testAppGroupComesFromTheSigningProfile() {
        let plist = """
            <?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Entitlements</key><dict>\
            <key>com.apple.security.application-groups</key><array><string>group.renamed.TEAM</string></array>\
            </dict></dict></plist>
            """
        let profile = Data([0x30, 0x82, 0xFF]) + Data(plist.utf8) + Data([0x00, 0xA0])
        XCTAssertEqual(AppGroup.groups(inProfile: profile), ["group.renamed.TEAM"])
        XCTAssertEqual(AppGroup.groups(inProfile: Data([1, 2, 3])), [])
    }

    /// Downloads the default model the way the app does and transcribes a real recording,
    /// decoding its first window ahead as a live dictation would. CI passes the audio.
    func testTranscribesPolishRecording() async throws {
        guard let path = ProcessInfo.processInfo.environment["LOQUARA_AUDIO"] else { throw XCTSkip("no audio") }
        let samples = try AudioConverter().resampleAudioFile(URL(fileURLWithPath: path))
        XCTAssertGreaterThan(samples.count, 35 * 16_000)
        let engine = SpeechEngine.shared
        try await engine.download(.cohereNano) { _ in }
        XCTAssertTrue(SpeechModel.cohereNano.isDownloaded)

        let reuse = CohereWindowReuseContext()
        _ = try await engine.transcribe(
            Array(samples.prefix(35 * 16_000)), model: .cohereNano, language: .polish, clean: true, reuse: reuse)
        let text = try await engine.transcribe(
            samples, model: .cohereNano, language: .polish, clean: true, reuse: reuse)
        print("TRANSCRIPT \(text)")
        let hits = await reuse.statistics().hits
        XCTAssertGreaterThan(hits, 0)
        for phrase in ["hulajnogę", "projekt z robotyki", "Bartka", "pendrive"] {
            XCTAssertTrue(text.contains(phrase), "missing \(phrase)")
        }
    }
}
