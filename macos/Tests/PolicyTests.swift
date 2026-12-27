import Network
import XCTest

final class PolicyTests: XCTestCase {
    private let app = AppIdentity(path: "/A.app/Contents/MacOS/a")

    private func interface(_ key: String, _ index: UInt32, _ kind: Kind, online: Bool = true, v6: Bool = false) -> Interface {
        Interface(
            key: key, index: index, label: key, kind: kind, online: online, ipv4: [IPv4Address("10.0.0.2")!], ipv6: [],
            ipv6Internet: v6)
    }

    private func policy(_ rule: AppRule?, _ interfaces: [Interface]) -> Policy {
        Policy(
            config: Config(rules: rule.map { ["/A.app": $0] } ?? [:]),
            host: Host(interfaces: interfaces, systemDefault: "wifi"))
    }

    private func keys(_ policy: Policy, v6: Bool = false, seed: Int = 0) -> [InterfaceKey]? {
        guard case .use(let exits) = policy.decide(app, v6: v6, seed: { _ in seed }) else { return nil }
        return exits.map(\.key)
    }

    func testAppsWithoutRuleAreLeftToTheSystem() {
        XCTAssertEqual(policy(nil, [interface("wifi", 1, .wifi)]).decide(app, v6: false) { _ in 0 }, .system)
    }

    func testKillSwitchNeverReachesAnUnchosenInterface() {
        let rule = AppRule(interfaces: ["vpn"], fallback: "usb", killSwitch: true)
        let wifi = interface("wifi", 1, .wifi)
        let usb = interface("usb", 2, .usbTether)
        let vpnDown = interface("vpn", 3, .vpn, online: false)

        XCTAssertEqual(keys(policy(rule, [wifi, usb, interface("vpn", 3, .vpn)])), ["vpn", "usb"])
        XCTAssertEqual(keys(policy(rule, [wifi, usb, vpnDown])), ["usb"])
        XCTAssertEqual(policy(rule, [wifi, vpnDown]).decide(app, v6: false) { _ in 0 }, .block)
    }

    func testUnknownProcessIsBlockedWhileAnAppIsProtected() {
        let wifi = interface("wifi", 1, .wifi)
        let protected = policy(AppRule(interfaces: ["wifi"], killSwitch: true), [wifi])
        XCTAssertEqual(protected.decide(nil, v6: false) { _ in 0 }, .block)
        let relaxed = policy(AppRule(interfaces: ["wifi"]), [wifi])
        XCTAssertEqual(relaxed.decide(nil, v6: false) { _ in 0 }, .system)
    }

    func testWithoutKillSwitchTheDefaultInterfaceTakesOver() {
        let interfaces = [interface("eth", 1, .ethernet), interface("wifi", 2, .wifi)]
        XCTAssertEqual(keys(policy(AppRule(interfaces: ["vpn"]), interfaces)), ["wifi", "eth"])
    }

    func testIPv6IsRefusedRatherThanLeakedOutsideAnIPv4OnlyVPN() {
        let interfaces = [interface("wifi", 1, .wifi, v6: true), interface("utun7", 9, .vpn)]
        XCTAssertEqual(policy(AppRule(interfaces: [anyVPN]), interfaces).decide(app, v6: true) { _ in 0 }, .refuse)
    }

    func testSeveralInterfacesAreRotatedByTheSeed() {
        let interfaces = [interface("wifi", 1, .wifi), interface("usb", 2, .usbTether)]
        let policy = policy(AppRule(interfaces: ["wifi", "usb"], killSwitch: true), interfaces)
        XCTAssertEqual(keys(policy, seed: 0), ["wifi", "usb"])
        XCTAssertEqual(keys(policy, seed: 1), ["usb", "wifi"])
    }

    func testFlowOnAFallbackIsCutWhenThePrimaryReturns() {
        let interfaces = [interface("wifi", 1, .wifi), interface("vpn", 3, .vpn)]
        let policy = policy(AppRule(interfaces: ["vpn"], fallback: "wifi"), interfaces)
        XCTAssertFalse(policy.allows(app, v6: false, index: 1, degraded: false))
        XCTAssertTrue(policy.allows(app, v6: false, index: 1, degraded: true))
        XCTAssertTrue(policy.allows(app, v6: false, index: 3, degraded: false))
    }
}
