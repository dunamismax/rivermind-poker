import XCTest

/// An invite opened while the app is at a table (P6A.3), in the Simulator against the local
/// server `ios/test.sh` starts. The link comes through the debug build's own scheme,
/// `rivermind-test://open?invite=…`, into the same `onOpenURL` as the site's universal link.
@MainActor
final class InviteUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func server() throws -> String {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        return server
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    private func expect(_ element: XCUIElement, _ format: String, _ value: String, timeout: TimeInterval = 20) {
        let found = XCTNSPredicateExpectation(predicate: NSPredicate(format: format, value), object: element)
        XCTAssertEqual(
            XCTWaiter().wait(for: [found], timeout: timeout), .completed,
            "\(element.exists ? element.label : "missing") is not \(format) \(value)")
    }

    private func gone(_ element: XCUIElement, timeout: TimeInterval = 10) {
        let away = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: element)
        XCTAssertEqual(XCTWaiter().wait(for: [away], timeout: timeout), .completed, "\(element) is still there")
    }

    /// The app in the lobby, then at its practice table: whatever table a launch rejoined is
    /// left first, as `LobbyPlayUITests.launch` does.
    private func atPractice() throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launch()
        let lobby = element(app, "lobby.ready")
        let leave = app.buttons["table.leave"]
        for _ in 0..<40 where !lobby.exists && !leave.exists { usleep(500_000) }
        if leave.exists { leave.tap() }
        XCTAssertTrue(lobby.waitForExistence(timeout: 20))
        let practice = app.buttons["lobby.practice"]
        XCTAssertTrue(practice.waitForExistence(timeout: 10))
        practice.tap()
        practicing(app)
        return app
    }

    /// The app is at its practice table, seated.
    private func practicing(_ app: XCUIApplication) {
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: 20))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "practice chips")
        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Your seat: "))
            .firstMatch
        XCTAssertTrue(mine.waitForExistence(timeout: 20))
    }

    /// A friend's private table of three seats with no bots, and its invite code.
    private func friendsTable() async throws -> (table: String, code: String) {
        try await Friend.table(server: try server())
    }

    /// How many people sit at the invited table, as anyone with the code reads it.
    private func people(_ code: String) async throws -> Int? {
        try await Friend.people(server: try server(), code: code)
    }

    private func link(_ code: String) throws -> URL {
        try XCTUnwrap(URL(string: "rivermind-test://open?invite=\(code)"))
    }

    /// The card over the table, with the invited table's stakes and seats.
    private func card(_ app: XCUIApplication) -> XCUIElement {
        let card = element(app, "tableInvite")
        XCTAssertTrue(card.waitForExistence(timeout: 20))
        expect(element(app, "tableInvite.table"), "label CONTAINS %@", "blinds 50/100")
        return card
    }

    func testAnInviteOpensOverATableAndStayingKeepsIt() async throws {
        let friend = try await friendsTable()
        let app = try atPractice()

        app.open(try link(friend.code))
        _ = card(app)
        expect(element(app, "tableInvite.seats"), "label == %@", "3 seats, 2 free.")
        XCTAssertTrue(app.buttons["tableInvite.join"].exists)
        // The turn's buttons stay where they are, outside the card.
        XCTAssertTrue(element(app, "table.screen").exists)

        app.buttons["tableInvite.stay"].tap()
        gone(element(app, "tableInvite"))
        practicing(app)
        let seated = try await people(friend.code)
        XCTAssertEqual(seated, 1, "nobody joined the friend's table")

        // A closed or unknown invite says so on the card, and there is nothing to join.
        app.open(try link("no-such-table"))
        XCTAssertTrue(element(app, "tableInvite").waitForExistence(timeout: 20))
        expect(element(app, "tableInvite.error"), "label CONTAINS %@", "expired")
        XCTAssertFalse(app.buttons["tableInvite.join"].exists)
        app.buttons["tableInvite.stay"].tap()
        gone(element(app, "tableInvite"))
        practicing(app)
        app.buttons["table.leave"].tap()
        XCTAssertTrue(element(app, "lobby.ready").waitForExistence(timeout: 20))
    }

    func testJoiningLeavesThePracticeTableAndTakesTheSeat() async throws {
        let friend = try await friendsTable()
        let app = try atPractice()

        app.open(try link(friend.code))
        _ = card(app)
        let join = app.buttons["tableInvite.join"]
        expect(join, "label == %@", "Leave and join")
        join.tap()

        gone(element(app, "tableInvite"))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "3 seats")
        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Your seat: "))
            .firstMatch
        XCTAssertTrue(mine.waitForExistence(timeout: 20))
        let seated = try await people(friend.code)
        XCTAssertEqual(seated, 2, "the guest sits at the friend's table")
        app.buttons["table.leave"].tap()
        XCTAssertTrue(element(app, "lobby.ready").waitForExistence(timeout: 20))
    }

    func testALinkThatLaunchesTheAppOpensOverTheRememberedTable() async throws {
        let friend = try await friendsTable()
        let app = try atPractice()
        app.terminate()

        // The link launches the app, which rejoins the practice table it remembers.
        app.open(try link(friend.code))
        _ = card(app)
        practicing(app)
        // “Leave and join” waits for the table's socket, which carries the leave.
        let join = app.buttons["tableInvite.join"]
        expect(join, "label == %@", "Leave and join")
        join.tap()
        gone(element(app, "tableInvite"))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "3 seats")
        let seated = try await people(friend.code)
        XCTAssertEqual(seated, 2, "the guest sits at the friend's table")
        app.buttons["table.leave"].tap()
        XCTAssertTrue(element(app, "lobby.ready").waitForExistence(timeout: 20))
    }
}

/// A friend of the test's own, over HTTP: a private table and what its invite says.
enum Friend {
    static func table(server: String) async throws -> (table: String, code: String) {
        let host = FullTable.Guest(server: server)
        try await host.start()
        let made = try await host.send(
            "POST", "/api/tables", ["seats": 3, "bots": NSNull(), "big_blind": 100, "private": true])
        return (try XCTUnwrap(made["table_id"] as? String), try XCTUnwrap(made["invite"] as? String))
    }

    static func people(server: String, code: String) async throws -> Int? {
        let reader = FullTable.Guest(server: server)
        try await reader.start()
        return try await reader.send("GET", "/api/invites/\(code)")["people"] as? Int
    }
}
