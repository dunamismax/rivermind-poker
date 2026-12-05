import XCTest

/// A Sit & Go in the app (P11.6), against the server `ios/test.sh` starts: the lobby's Sit &
/// Go screen makes a free six-seat tournament, the host starts it early with bots, and
/// the table's seat tools open the tournament's sheet with its level and clock.
@MainActor
final class TournamentUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func server() throws -> String {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        return server
    }

    func testASitAndGoFromTheLobbyToItsTable() throws {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchToLobby()

        let link = app.descendants(matching: .any)["lobby.tournaments"]
        XCTAssertTrue(app.reveal(link), "lobby.tournaments is not on screen")
        link.tap()
        XCTAssertTrue(app.descendants(matching: .any)["tournaments"].waitForExistence(timeout: UIWait.screen))

        // The form's defaults: six seats, free, RiverMind Easy for the empty seats.
        let create = app.buttons["tournaments.create"]
        XCTAssertTrue(app.reveal(create), "tournaments.create is not on screen")
        create.tap()

        // At the table, registering: the seat tools' button says so and opens the sheet.
        let tag = app.buttons["table.tournament"]
        XCTAssertTrue(tag.waitForExistence(timeout: UIWait.screen))
        XCTAssertEqual(tag.label, "Sit & Go · 1/6")
        // Sitting out, the guest's turns are folded at once (a tournament deals them in), so
        // the action panel never covers the seat tools.
        app.buttons["table.sitOut"].tap()
        XCTAssertTrue(app.buttons["table.sitIn"].waitForExistence(timeout: UIWait.screen))
        tag.tap()
        let start = app.buttons["tournament.start"]
        XCTAssertTrue(start.waitForExistence(timeout: UIWait.screen))
        start.tap()

        // Started with bots: the button shows the level, and the sheet the blinds and clock.
        let level = NSPredicate(format: "label == %@", "Level 1")
        XCTAssertEqual(
            XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: level, object: tag)], timeout: UIWait.screen),
            .completed, "the tournament never started: \(tag.label)")
        tag.tap()
        let status = app.descendants(matching: .any)["tournament.status"]
        XCTAssertTrue(status.waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(status.label.hasPrefix("Level 1 · 10/20 · 6 of 6 left"), status.label)
        app.buttons["tournament.done"].tap()

        // Leaving forfeits the seat; the next test's launch then starts in the lobby.
        app.buttons["table.leave"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["lobby.ready"].waitForExistence(timeout: UIWait.screen))
    }
}
