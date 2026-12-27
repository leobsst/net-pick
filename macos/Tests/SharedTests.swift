import XCTest

final class SharedTests: XCTestCase {
    func testRulesFollowTheAppTheUserSees() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper"
        XCTAssertEqual(AppIdentity(path: helper).id, "/Applications/Google Chrome.app")
        let safari = "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari"
        XCTAssertEqual(AppIdentity(path: safari).id, "/Applications/Safari.app")
    }

    func testInterfaceCountersWrapAt32Bits() {
        XCTAssertEqual(bytesMoved(from: 1_000, to: 1_500), 500)
        XCTAssertEqual(bytesMoved(from: (1 << 32) - 100, to: 50), 150)
        // Interface reset, not a counter back to zero.
        XCTAssertEqual(bytesMoved(from: 1_000_000, to: 0), 0)
    }

    func testRulesFromAnotherVersionStayReadable() throws {
        let saved = #"{"rules": {"/A.app": {"interfaces": ["en0"], "future": 1}}, "future": true}"#
        let config = try JSONDecoder().decode(Config.self, from: Data(saved.utf8))
        XCTAssertEqual(config.rules["/A.app"], AppRule(interfaces: ["en0"]))
    }
}
