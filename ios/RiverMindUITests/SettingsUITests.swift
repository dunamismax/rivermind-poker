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
        app.launchToLobby()
        return app
    }

    private func openSettings(_ app: XCUIApplication) {
        app.buttons["lobby.settings"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["settings"].firstMatch.waitForExistence(timeout: UIWait.sheet))
    }

    private func isOn(_ toggle: XCUIElement) -> Bool { (toggle.value as? String) == "1" }

    /// Flips a toggle by its switch, at its trailing edge.
    private func flip(_ toggle: XCUIElement) {
        toggle.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
    }

    /// Flips a voice setting and waits for the voice page to take it: the switch shows what
    /// the page answers, not the tap. The page runs in WebKit's own process, which a starved
    /// runner reaches late (CI's run 46527423658 waited 10 s for it), so the wait is a
    /// sheet's; a tap that never arrived is tried once more, which asks for the same value.
    private func flipVoice(_ toggle: XCUIElement, to value: Bool, file: StaticString = #filePath, line: UInt = #line) {
        let taken = NSPredicate(format: "value == %@", value ? "1" : "0")
        for _ in 0..<2 {
            flip(toggle)
            let flipped = XCTNSPredicateExpectation(predicate: taken, object: toggle)
            if XCTWaiter().wait(for: [flipped], timeout: UIWait.sheet) == .completed { return }
        }
        XCTFail("the voice page did not take \(toggle.identifier) = \(value)", file: file, line: line)
    }

    func testChoicesAreKeptAcrossALaunch() throws {
        var app = try launch()
        openSettings(app)
        let sounds = app.switches["settings.sounds"]
        XCTAssertTrue(app.reveal(sounds, swipes: 8))
        let soundsWere = isOn(sounds)
        flip(sounds)
        XCTAssertNotEqual(isOn(sounds), soundsWere)

        // Voice's settings sit near the foot of the list.
        let pushToTalk = app.switches["settings.voice.pushToTalk"]
        app.reveal(pushToTalk, swipes: 10)
        XCTAssertTrue(pushToTalk.waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.reveal(pushToTalk, swipes: 10))
        let talkWas = isOn(pushToTalk)
        flipVoice(pushToTalk, to: !talkWas)
        app.buttons["settings.done"].tap()

        app.terminate()
        app = try launch()
        openSettings(app)
        let soundsAgain = app.switches["settings.sounds"]
        XCTAssertTrue(app.reveal(soundsAgain, swipes: 8))
        XCTAssertNotEqual(isOn(soundsAgain), soundsWere)
        let again = app.switches["settings.voice.pushToTalk"]
        app.reveal(again, swipes: 10)
        XCTAssertTrue(again.waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.reveal(again, swipes: 10))
        XCTAssertNotEqual(isOn(again), talkWas, "the voice page kept it")

        // Put both back.
        flipVoice(again, to: talkWas)
        for _ in 0..<10 where !(soundsAgain.exists && soundsAgain.isHittable) { app.swipeDown() }
        XCTAssertTrue(app.reveal(soundsAgain, swipes: 4))
        flip(soundsAgain)
        XCTAssertEqual(isOn(soundsAgain), soundsWere)
        app.buttons["settings.done"].tap()
    }
}
