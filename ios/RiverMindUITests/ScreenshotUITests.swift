import XCTest

/// The App Store's screenshots (P5D.15), made against the seeded site so the same cards and
/// bots come up every run. `ios/screenshots.sh` runs it in an iPhone 17 Pro Max simulator of
/// its own, with the status bar set, and names the directory the PNGs go to in
/// `RIVERMIND_SCREENSHOTS`; without it (as in `ios/test.sh`) the test is skipped.
@MainActor
final class ScreenshotUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func environment(_ name: String) throws -> String {
        guard let value = ProcessInfo.processInfo.environment[name], !value.isEmpty else {
            throw XCTSkip("\(name) is not set; run ios/screenshots.sh")
        }
        return value
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    /// Writes the screen as `<name>.png` into the screenshot directory, once it has settled.
    private func shoot(_ app: XCUIApplication, _ name: String, into directory: URL) throws {
        usleep(1_500_000)
        let png = app.screenshot().pngRepresentation
        try png.write(to: directory.appendingPathComponent("\(name).png"))
        let kept = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
        kept.name = name
        kept.lifetime = .keepAlways
        add(kept)
    }

    /// Scrolls until `target` can be tapped.
    private func reveal(_ app: XCUIApplication, _ target: XCUIElement) {
        for _ in 0..<12 where !(target.exists && target.isHittable) { app.swipeUp() }
        XCTAssertTrue(target.exists && target.isHittable, "\(target) is not on screen")
    }

    /// Waits for the guest's turn, calling or checking through `turns` turns first.
    private func awaitTurn(_ app: XCUIApplication, after turns: Int = 0, timeout: TimeInterval = 60) {
        let call = app.buttons["table.call"]
        let deadline = Date().addingTimeInterval(timeout)
        var passed = 0
        while Date() < deadline {
            if call.exists && call.isEnabled && call.isHittable {
                if passed == turns { return }
                call.tap()
                passed += 1
                usleep(800_000)
            } else {
                usleep(250_000)
            }
        }
        XCTFail("no turn of the guest's within \(timeout) seconds")
    }

    func testTheAppStoreScreenshots() throws {
        let directory = URL(fileURLWithPath: try environment("RIVERMIND_SCREENSHOTS"))
        let server = try environment("RIVERMIND_SEEDED_SERVER")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)

        // A six-seat table of RiverMind Easy, at the guest's turn on the flop.
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_SCREENSHOTS"] = "1"
        app.launchEnvironment["RIVERMIND_TABLE_SEATS"] = "6"
        app.launchEnvironment["RIVERMIND_TABLE_BOTS"] = "heuristic"
        app.launch()
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        awaitTurn(app, after: 1)
        try shoot(app, "2-table", into: directory)

        // Play the hand out, so that it is in “Your hands”.
        let reviewHand = app.buttons["table.reviewHand"]
        let call = app.buttons["table.call"]
        let deadline = Date().addingTimeInterval(90)
        while !reviewHand.exists && Date() < deadline {
            if call.exists && call.isEnabled && call.isHittable { call.tap() }
            usleep(500_000)
        }
        XCTAssertTrue(reviewHand.exists, "no hand finished")
        app.buttons["table.leave"].tap()

        // The lobby, at its top.
        let lobby = element(app, "lobby.ready")
        XCTAssertTrue(lobby.waitForExistence(timeout: UIWait.screen))
        try shoot(app, "1-lobby", into: directory)

        // A hand stepped through in the replayer.
        let hands = app.buttons["lobby.hands"]
        reveal(app, hands)
        hands.tap()
        let row = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "hands.row.")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: UIWait.screen), "no hand listed")
        row.tap()
        XCTAssertTrue(element(app, "replay.board").waitForExistence(timeout: UIWait.sheet))
        try shoot(app, "3-replay", into: directory)
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // Fair dealing.
        let fairness = app.buttons["lobby.fairness"]
        reveal(app, fairness)
        fairness.tap()
        XCTAssertTrue(element(app, "fairness").waitForExistence(timeout: UIWait.sheet))
        try shoot(app, "4-fairness", into: directory)
    }
}
