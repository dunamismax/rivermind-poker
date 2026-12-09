import XCTest

/// The lobby's ways to a table (P5D.6), in the Simulator against the local server
/// `ios/test.sh` starts: one-click practice, a new table with bots, and the waitlist of a
/// full table.
@MainActor
final class LobbyPlayUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func server() throws -> String {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        return server
    }

    private func launch() throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        // The app rejoins the table it followed when it last ran, as a page's reload does:
        // an earlier test may have left it at one.
        app.launchToLobby()
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    /// Swipes the lobby up until `element` stands whole on the screen, clear of the
    /// navigation bar and the home indicator (`XCUIApplication.reveal`).
    private func reveal(_ element: XCUIElement, in app: XCUIApplication, swipes: Int = 12) {
        XCTAssertTrue(app.reveal(element, swipes: swipes), "\(element) is not on screen")
    }

    /// Waits for an element's label to satisfy `predicate`, written against `label`.
    private func expect(_ element: XCUIElement, _ format: String, _ value: String, timeout: TimeInterval = UIWait.screen) {
        let found = XCTNSPredicateExpectation(predicate: NSPredicate(format: format, value), object: element)
        XCTAssertEqual(
            XCTWaiter().wait(for: [found], timeout: timeout), .completed,
            "\(element.exists ? element.label : "missing") is not \(format) \(value)")
    }

    private func leaveTheTable(_ app: XCUIApplication) {
        app.buttons["table.leave"].tap()
        XCTAssertTrue(element(app, "lobby.ready").waitForExistence(timeout: UIWait.screen))
    }

    func testPracticeIsOneTapAway() throws {
        let app = try launch()
        let practice = app.buttons["lobby.practice"]
        XCTAssertTrue(practice.waitForExistence(timeout: UIWait.sheet))
        // The note says what practice is, with the server's practice stack.
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "10,000 practice chips")).firstMatch.exists)
        practice.tap()

        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        // The guest has a seat at the bottom of the table.
        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Your seat: "))
            .firstMatch
        XCTAssertTrue(mine.waitForExistence(timeout: UIWait.screen))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "practice chips")
        // Heads-up against a labelled bot (D-7).
        let seats = [element(app, "table.seat.0"), element(app, "table.seat.1")]
        expect(seats[0], "label CONTAINS %@", ":")
        XCTAssertEqual(seats.filter { $0.label.contains("(bot)") }.count, 1, seats.map(\.label).description)
        XCTAssertTrue(seats.contains { $0.label.contains("RiverMind Easy") }, seats.map(\.label).description)
        leaveTheTable(app)
    }

    /// “Play now” is the lobby's first button: one tap to a seat at a real table, with the
    /// wallet's chips, at an open table or a new one with bots.
    func testPlayNowIsOneTapToASeat() throws {
        let app = try launch()
        let play = app.buttons["lobby.playNow"]
        XCTAssertTrue(play.waitForExistence(timeout: UIWait.sheet))
        XCTAssertTrue(play.isHittable)
        play.tap()

        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Your seat: "))
            .firstMatch
        XCTAssertTrue(mine.waitForExistence(timeout: UIWait.screen))
        // A table for the wallet's chips, not practice.
        XCTAssertFalse(element(app, "table.stakes").label.hasSuffix("practice chips"), element(app, "table.stakes").label)
        leaveTheTable(app)
    }

    /// The two one-tap buttons come first, then the screens for practice and tournaments,
    /// then “Start a table” (P6A.1), all on the first screen. P6.7a: “Play with a friend”
    /// opens the same form made private, and the table offers its link at once.
    func testTheOneTapButtonsComeFirstAndAFriendTableOffersItsLink() throws {
        let app = try launch()
        let play = app.buttons["lobby.playNow"]
        let practice = app.buttons["lobby.practice"]
        let more = element(app, "lobby.practiceMore")
        let start = app.buttons["lobby.newTable"]
        XCTAssertTrue(play.waitForExistence(timeout: UIWait.sheet))
        XCTAssertTrue(practice.exists && more.exists && start.exists)
        XCTAssertLessThan(play.frame.minY, practice.frame.minY)
        XCTAssertLessThan(practice.frame.minY, more.frame.minY)
        XCTAssertLessThan(more.frame.minY, start.frame.minY)
        XCTAssertTrue(play.isHittable && practice.isHittable && start.isHittable, "all on the first screen")

        // The practice choices have a screen of their own, with Easy at the chosen table.
        more.tap()
        XCTAssertTrue(element(app, "practice.ready").waitForExistence(timeout: UIWait.sheet))
        XCTAssertTrue(app.buttons["lobby.practice.easy"].waitForExistence(timeout: UIWait.sheet))
        XCTAssertTrue(element(app, "lobby.practice.seats").exists)
        app.navigationBars.buttons.element(boundBy: 0).tap()
        XCTAssertTrue(start.waitForExistence(timeout: UIWait.sheet))

        let friend = app.buttons["lobby.friend"]
        reveal(friend, in: app)
        friend.tap()
        let isPrivate = app.switches["newTable.private"]
        reveal(isPrivate, in: app)
        XCTAssertEqual(isPrivate.value as? String, "1")
        app.buttons["newTable.seats.2"].tap()
        let sit = app.buttons["newTable.start"]
        reveal(sit, in: app)
        sit.tap()

        let sheet = element(app, "invite.sheet")
        XCTAssertTrue(sheet.waitForExistence(timeout: UIWait.screen))
        expect(app.staticTexts["invite.link"], "label CONTAINS %@", "/?invite=")
        XCTAssertTrue(app.buttons["invite.copy"].exists)
        app.buttons["invite.close"].tap()
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.sheet))
        leaveTheTable(app)
    }

    func testSitsAtANewTableWithBots() throws {
        let app = try launch()
        let start = app.buttons["lobby.newTable"]
        reveal(start, in: app)
        start.tap()

        app.buttons["newTable.seats.3"].tap()
        app.buttons["newTable.bot.random"].tap()
        XCTAssertTrue(app.buttons["newTable.bot.random"].isSelected)
        let sit = app.buttons["newTable.start"]
        reveal(sit, in: app)
        sit.tap()

        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "3 seats")
        let seats = (0..<3).map { element(app, "table.seat.\($0)") }
        expect(seats[2], "label CONTAINS %@", "(bot)")
        expect(seats[0], "label BEGINSWITH %@", "Your seat: ")
        for seat in seats.dropFirst() {
            XCTAssertTrue(seat.label.contains("Random") && seat.label.contains("(bot)"), seat.label)
        }
        leaveTheTable(app)
    }

    func testJoinsTheWaitlistOfAFullTable() async throws {
        let table = try await FullTable.make(server: try server())
        let app = try launch()

        let join = app.buttons["lobby.table.\(table).waitlist"]
        reveal(join, in: app, swipes: 20)
        XCTAssertEqual(element(app, "lobby.table.\(table).seats").label, "2 people")
        // The button is off while the wallet is short of the table's buy-in. An earlier test's
        // table pays its chips back only when the hand it was left in ends, and the lobby
        // reads the wallet every few seconds: wait for them.
        let enabled = XCTNSPredicateExpectation(predicate: NSPredicate(format: "isEnabled == true"), object: join)
        XCTAssertEqual(XCTWaiter().wait(for: [enabled], timeout: 120), .completed, "Join the waitlist stayed off")
        reveal(join, in: app, swipes: 20)
        join.tap()
        let state = app.staticTexts["lobby.table.\(table).state"]
        expect(state, "label == %@", "Number 1 in line")

        app.buttons["lobby.table.\(table).leaveLine"].tap()
        XCTAssertTrue(app.buttons["lobby.table.\(table).waitlist"].waitForExistence(timeout: UIWait.screen))
        XCTAssertFalse(state.exists)
    }
}

/// A full two-seat table with no bots: two guests of the test's own, made over HTTP.
enum FullTable {
    static func make(server: String) async throws -> String {
        let first = Guest(server: server)
        try await first.start()
        let made = try await first.send("POST", "/api/tables", ["seats": 2, "bots": NSNull(), "big_blind": 200])
        let id = try XCTUnwrap(made["table_id"] as? String)
        let second = Guest(server: server)
        try await second.start()
        let seat = try await second.send("POST", "/api/tables/\(id)/seat", [:])
        XCTAssertEqual(seat["seated"] as? Bool, true)
        return id
    }

    /// A guest of the test's own, which keeps its `rm_session` cookie itself, as the app's
    /// client does.
    final class Guest {
        let server: String
        private var cookie: String?

        init(server: String) { self.server = server }

        func start() async throws {
            _ = try await send("POST", "/api/session")
            XCTAssertNotNil(cookie)
        }

        func send(_ method: String, _ path: String, _ body: [String: Any]? = nil) async throws -> [String: Any] {
            var request = URLRequest(url: try XCTUnwrap(URL(string: server + path)))
            request.httpMethod = method
            request.httpShouldHandleCookies = false
            if let cookie { request.setValue("rm_session=\(cookie)", forHTTPHeaderField: "Cookie") }
            if let body {
                request.httpBody = try JSONSerialization.data(withJSONObject: body)
                request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            }
            let (data, response) = try await URLSession.shared.data(for: request)
            let http = response as? HTTPURLResponse
            if let header = http?.value(forHTTPHeaderField: "Set-Cookie"),
               let range = header.range(of: "rm_session=")
            {
                cookie = String(header[range.upperBound...].prefix { $0 != ";" })
            }
            let status = http?.statusCode ?? 0
            XCTAssertTrue(
                (200..<300).contains(status), "\(method) \(path): \(status) \(String(decoding: data, as: UTF8.self))")
            return (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
        }
    }
}
