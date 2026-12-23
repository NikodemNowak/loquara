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
}
