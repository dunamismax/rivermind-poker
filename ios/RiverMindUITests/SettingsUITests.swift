import XCTest

/// The settings (P5D.13): the card back and the app's own switches are kept, and voice's
/// settings, changed from the lobby through the sheet's own voice page, are kept where the
/// voice page keeps them, so the next page reads them back.
@MainActor
final class SettingsUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func launch() throws -> XCUIApplication {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launch()
        let lobby = app.descendants(matching: .any)["lobby.ready"].firstMatch
        let table = app.buttons["table.leave"]
        for _ in 0..<40 where !lobby.exists && !table.exists { usleep(500_000) }
        if table.exists { table.tap() }
        XCTAssertTrue(lobby.waitForExistence(timeout: 20))
        return app
    }

    private func openSettings(_ app: XCUIApplication) {
        app.buttons["lobby.settings"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["settings"].firstMatch.waitForExistence(timeout: 10))
    }

    private func isOn(_ toggle: XCUIElement) -> Bool { (toggle.value as? String) == "1" }

    /// Flips a toggle by its switch, at its trailing edge.
    private func flip(_ toggle: XCUIElement) {
        toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
    }

    func testChoicesAreKeptAcrossALaunch() throws {
        var app = try launch()
        openSettings(app)
        let sounds = app.switches["settings.sounds"]
        XCTAssertTrue(sounds.waitForExistence(timeout: 10))
        let soundsWere = isOn(sounds)
        flip(sounds)
        XCTAssertNotEqual(isOn(sounds), soundsWere)

        // Voice's settings come from the voice page once it has loaded.
        let pushToTalk = app.switches["settings.voice.pushToTalk"]
        for _ in 0..<6 where !pushToTalk.isHittable { app.swipeUp() }
        XCTAssertTrue(pushToTalk.waitForExistence(timeout: 20))
        let talkWas = isOn(pushToTalk)
        flip(pushToTalk)
        let flipped = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "value == %@", talkWas ? "0" : "1"), object: pushToTalk)
        XCTAssertEqual(XCTWaiter().wait(for: [flipped], timeout: 10), .completed, "the page took the change")
        app.buttons["settings.done"].tap()

        app.terminate()
        app = try launch()
        openSettings(app)
        XCTAssertNotEqual(isOn(app.switches["settings.sounds"]), soundsWere)
        let again = app.switches["settings.voice.pushToTalk"]
        for _ in 0..<6 where !again.isHittable { app.swipeUp() }
        XCTAssertTrue(again.waitForExistence(timeout: 20))
        XCTAssertNotEqual(isOn(again), talkWas, "the voice page kept it")

        // Put both back.
        flip(again)
        let back = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "value == %@", talkWas ? "1" : "0"), object: again)
        XCTAssertEqual(XCTWaiter().wait(for: [back], timeout: 10), .completed)
        for _ in 0..<6 where !app.switches["settings.sounds"].isHittable { app.swipeDown() }
        flip(app.switches["settings.sounds"])
        XCTAssertEqual(isOn(app.switches["settings.sounds"]), soundsWere)
        app.buttons["settings.done"].tap()
    }
}
