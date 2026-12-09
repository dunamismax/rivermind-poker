import XCTest

/// The app in the Simulator against a real server. `ios/test.sh` starts the Node server
/// from `web/build` and passes its origin as `TEST_RUNNER_RIVERMIND_SERVER`, which
/// xcodebuild hands this runner as `RIVERMIND_SERVER`.
@MainActor
final class LobbyUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func server() throws -> String {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        return server
    }

    func testTheLobbyShowsWhatTheServerOffers() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchToLobby()
        XCTAssertTrue(app.buttons["lobby.practice"].exists)
        // The local server serves no trained bot, so there is nothing to practise against but Easy.
        XCTAssertFalse(app.buttons["lobby.practice.hard"].exists)
        XCTAssertTrue(app.buttons["lobby.quickSeat"].waitForExistence(timeout: UIWait.sheet) || app.swipeUpUntil(app.buttons["lobby.quickSeat"]))
        let host = app.staticTexts["lobby.server"]
        for _ in 0..<5 where !host.exists { app.swipeUp() }
        XCTAssertEqual(host.value as? String, "127.0.0.1")
    }

    /// P5D.15 and P5D.8a: the lobby opens the site's guide, hand rankings and rules, and its
    /// privacy policy, terms and support page, in Safari's own view, from the server the app
    /// talks to.
    func testTheLobbyOpensTheLearningPagesAndPolicies() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchToLobby()
        for (id, words) in [("lobby.learn", "Four rounds of betting"), ("lobby.hand-rankings", "Ties and kickers"), ("lobby.rules", "Who shows first"), ("lobby.privacy", "everything it keeps"), ("lobby.terms", "Play chips only, forever"), ("lobby.support", "Report a player")] {
            let link = app.buttons[id]
            XCTAssertTrue(app.reveal(link), "\(id) is not on screen")
            link.tap()
            let text = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
            XCTAssertTrue(text.waitForExistence(timeout: UIWait.screen), "\(id) did not show \(words)")
            // Safari's view closes with its own button, named for the system's language.
            let close = app.buttons.matching(NSPredicate(format: "label IN %@", ["Done", "Close"])).firstMatch
            XCTAssertTrue(close.waitForExistence(timeout: UIWait.sheet), "Safari's view has no close button")
            close.tap()
            XCTAssertTrue(link.waitForExistence(timeout: UIWait.sheet))
        }
    }

    /// The session is kept in the Keychain (P5D.2): the app is the same guest after a relaunch.
    func testTheGuestSurvivesARelaunch() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchToLobby()
        // The guest's row is under the lobby's first screen, and a list builds its rows as
        // they scroll in.
        let guest = app.staticTexts["lobby.guest"]
        XCTAssertTrue(app.reveal(guest), "lobby.guest is not on screen")
        let first = guest.label
        // The guest's handle and balance, such as "Keen Marten 47, 20,000 chips".
        XCTAssertTrue(first.hasSuffix(" chips") && first.count > ", 0 chips".count, first)

        app.terminate()
        app.launchToLobby()
        XCTAssertTrue(app.reveal(app.staticTexts["lobby.guest"]), "lobby.guest is not on screen")
        XCTAssertEqual(app.staticTexts["lobby.guest"].label, first)
    }

    /// P5D.11: the guest deletes themself after saying so twice, and the app starts again
    /// as a new guest.
    func testAGuestDeletesThemselfAndStartsAgain() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchToLobby()
        let guest = app.staticTexts["lobby.guest"]
        XCTAssertTrue(app.reveal(guest), "lobby.guest is not on screen")
        let first = guest.label

        // The button is at the end of the lobby, and asks again before it deletes.
        let delete = app.buttons["lobby.delete"]
        XCTAssertTrue(app.reveal(delete), "lobby.delete is not on screen")
        delete.tap()
        // The sheet's button appears twice in its accessibility tree.
        let confirm = app.buttons.matching(identifier: "Delete for good").firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: UIWait.sheet))
        confirm.tap()
        XCTAssertTrue(app.descendants(matching: .any)["lobby.deleted"].waitForExistence(timeout: UIWait.screen))
        app.buttons["Play as a new guest"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["lobby.ready"].waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.reveal(app.staticTexts["lobby.guest"]), "lobby.guest is not on screen")
        XCTAssertNotEqual(app.staticTexts["lobby.guest"].label, first)
    }

    /// P5D.11: a build older than the server's oldest asks to be updated instead of failing.
    func testAnOldBuildAsksToBeUpdated() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchEnvironment["RIVERMIND_PRETEND_BUILD"] = "0"
        app.launch()
        XCTAssertTrue(app.descendants(matching: .any)["lobby.update"].waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.staticTexts["Update RiverMind Poker"].exists)
    }

    /// P5D.3, Q-16: out of voice, the app lets go of its table socket in the background
    /// and rejoins by itself when it comes back.
    func testTheTableRejoinsWhenTheAppComesBack() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchArguments = ["-practice"]
        app.launch()

        // The connection's lamp; a debug build gives it the count of sockets opened.
        let status = app.descendants(matching: .any)["table.status"]
        XCTAssertTrue(status.waitForExistence(timeout: UIWait.screen))
        expect(status, "Connection, open")
        XCTAssertEqual(status.value as? String, "Joins 1")
        let hand = app.descendants(matching: .any)["table.hand"]
        expect(hand, "label BEGINSWITH %@", "Hand #")

        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackgroundSuspended, timeout: 10) || app.state == .runningBackground)
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
        expect(status, "value == %@", "Joins 2")
        expect(status, "Connection, open")
        // Leave the practice table, so the next test's launch starts in the lobby.
        app.buttons["table.leave"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["lobby.ready"].waitForExistence(timeout: UIWait.screen))
    }

    /// Waits for an element's label to read `label`.
    private func expect(_ element: XCUIElement, _ label: String, timeout: TimeInterval = UIWait.screen) {
        expect(element, "label == %@", label, timeout: timeout)
    }

    /// Waits for an element to match `format`, written against its `label` or `value`.
    private func expect(_ element: XCUIElement, _ format: String, _ value: String, timeout: TimeInterval = UIWait.screen) {
        let found = XCTNSPredicateExpectation(predicate: NSPredicate(format: format, value), object: element)
        XCTAssertEqual(
            XCTWaiter().wait(for: [found], timeout: timeout), .completed,
            "\(element.label) (\(String(describing: element.value))) is not \(format) \(value)")
    }

    func testTheLobbySaysWhenNoServerAnswers() throws {
        _ = try server()
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = "http://127.0.0.1:9"  // the discard port: nothing listens
        app.launch()

        XCTAssertTrue(app.staticTexts["No connection"].waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.buttons["Try again"].exists)
    }
}

extension XCUIApplication {
    /// Swipes up until `element` exists, a few times at most.
    func swipeUpUntil(_ element: XCUIElement) -> Bool {
        for _ in 0..<6 where !element.exists { swipeUp() }
        return element.exists
    }
}
