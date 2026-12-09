import XCTest

/// The table (P5D.7), in the Simulator against the local servers `ios/test.sh` starts:
/// hands played to a showdown, a rebuy, sitting out and back, a reaction, a bust and a
/// fresh practice stack at the seeded site, and the seat menu's mute, unmute and report.
/// Every turn, Fold, Call and Raise must stand where they stood at the first, and no other
/// control may be where they come up.
@MainActor
final class TablePlayUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = false
    }

    private func environment(_ name: String) throws -> String {
        guard let value = ProcessInfo.processInfo.environment[name], !value.isEmpty else {
            throw XCTSkip("\(name) names no server; run ios/test.sh")
        }
        return value
    }

    /// Launches the app at `server` with `extra` in its environment, from wherever the last
    /// test left it: a launch rejoins the table the app last followed.
    private func launch(server: String, _ extra: [String: String] = [:], arguments: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        for (key, value) in extra { app.launchEnvironment[key] = value }
        app.launchArguments = arguments
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    private func expect(_ element: XCUIElement, _ format: String, _ value: String, timeout: TimeInterval = UIWait.screen) {
        let found = XCTNSPredicateExpectation(predicate: NSPredicate(format: format, value), object: element)
        XCTAssertEqual(
            XCTWaiter().wait(for: [found], timeout: timeout), .completed,
            "\(element.exists ? element.label : "missing") is not \(format) \(value)")
    }

    private func leave(_ app: XCUIApplication) {
        app.buttons["table.leave"].tap()
        XCTAssertTrue(element(app, "lobby.ready").waitForExistence(timeout: UIWait.screen))
    }

    /// Where Fold, Call and Raise stood at the first turn, and the controls seen between turns.
    private struct Frames {
        var main: [String: CGRect] = [:]
        var turns = 0
        var others: [String: CGRect] = [:]
    }

    private static let main = ["table.fold", "table.call", "table.raise"]
    private static let tools = [
        "table.sitOut", "table.sitIn", "table.react", "table.rebuy", "table.opponent", "table.refill", "table.reviewHand",
        "table.pre.check-fold", "table.pre.call-any",
    ]

    /// Checks or calls at each turn until `done`, keeping the main buttons' frames.
    private func play(
        _ app: XCUIApplication, frames: inout Frames, timeout: TimeInterval = 90, until done: (Frames) -> Bool
    ) {
        let deadline = Date().addingTimeInterval(timeout)
        let call = app.buttons["table.call"]
        while !done(frames) {
            XCTAssertLessThan(Date(), deadline, "the table did not get there in \(timeout) seconds")
            if call.exists && call.isEnabled && call.isHittable {
                for id in Self.main where app.buttons[id].exists {
                    let frame = app.buttons[id].frame
                    // The panel fades in; a frame read twice is the frame it stands at.
                    XCTAssertEqual(frame, app.buttons[id].frame, "\(id) is moving")
                    if let first = frames.main[id] {
                        XCTAssertEqual(frame, first, "\(id) moved between turns")
                    } else {
                        frames.main[id] = frame
                    }
                }
                frames.turns += 1
                call.tap()
                usleep(300_000)
            } else {
                if !element(app, "table.actions").exists {
                    // `exists` first, which is quick, then a snapshot, which fails softly: a
                    // control seen by `exists` can be gone by the next query (a review button
                    // at the next deal), and asking a gone element whether it is hittable
                    // fails the test. (A snapshot of a missing control retries for seconds.)
                    for id in Self.tools where app.buttons[id].exists {
                        guard let shot = try? app.buttons[id].snapshot(), !shot.frame.isEmpty else { continue }
                        frames.others[id] = shot.frame
                    }
                }
                usleep(150_000)
            }
        }
    }

    /// No control that stands while it is not the guest's turn is where a main button comes up.
    private func checkNothingUnder(_ frames: Frames) {
        XCTAssertFalse(frames.main.isEmpty, "no turn came")
        for (id, frame) in frames.others {
            for (main, place) in frames.main {
                XCTAssertFalse(frame.intersects(place), "\(id) at \(frame) is under \(main) at \(place)")
            }
        }
    }

    /// Opens the hand log, waits for a line matching `format`, and closes it again.
    private func expectInLog(_ app: XCUIApplication, _ format: String, _ value: String) {
        app.buttons["table.logButton"].tap()
        let line = app.staticTexts.matching(NSPredicate(format: format, value)).firstMatch
        // The log lists the newest line first and builds its rows as they scroll in: a line
        // from the end of the last hand can be a screen down once the next one is under way.
        var found = line.waitForExistence(timeout: UIWait.sheet)
        for _ in 0..<6 where !found {
            app.swipeUp()
            found = line.waitForExistence(timeout: 1)
        }
        XCTAssertTrue(found, "no log line \(format) \(value)")
        app.buttons["Close"].firstMatch.tap()
    }

    /// Taps a seat tool between turns: the action panel covers the tools on the guest's
    /// turn, and its sizing presets are what stands there then, which set an amount and send
    /// nothing.
    private func tapTool(_ app: XCUIApplication, _ id: String) {
        let tool = app.buttons[id]
        XCTAssertTrue(tool.waitForExistence(timeout: UIWait.screen), "\(id) is missing")
        for _ in 0..<200 {
            if !element(app, "table.actions").exists && tool.isHittable {
                tool.tap()
                return
            }
            if app.buttons["table.call"].isHittable { app.buttons["table.call"].tap() }
            usleep(150_000)
        }
        XCTFail("\(id) could not be tapped")
    }

    /// Taps a seat tool that opens `opened` (a menu or a sheet), and taps it again until it
    /// does. The guest's turn can come between `tapTool`'s look and its tap, and the tap then
    /// lands on a sizing preset under the tool: in CI the next hand's first turn came with
    /// the React tap, every run. Opening a menu or a sheet changes nothing, so a second tap
    /// is safe.
    private func tapTool(_ app: XCUIApplication, _ id: String, opening opened: XCUIElement) {
        for _ in 0..<5 {
            tapTool(app, id)
            if opened.waitForExistence(timeout: 5) { return }
        }
        XCTFail("\(id) did not open \(opened)")
    }

    /// Taps a seat tool until `done` shows, as `tapTool(_:_:opening:)` does, for a tool the
    /// server answers: the turn can come between the look and the tap and take the tap (CI,
    /// 2026-11-30: “Sit out” went to a sizing preset and “Sit in” never came). A tap that did
    /// land may take a moment to be answered, so it is tapped again only while it is still
    /// there; sitting out or in twice asks for the same thing.
    private func tapTool(_ app: XCUIApplication, _ id: String, until done: XCUIElement) {
        for _ in 0..<5 {
            if app.buttons[id].exists { tapTool(app, id) }
            if done.waitForExistence(timeout: 8) { return }
        }
        XCTFail("\(id) never brought \(done)")
    }

    /// Sends a reaction from the React menu between turns, and waits for it beside the
    /// guest's seat; again if the turn closed the menu first.
    private func react(_ app: XCUIApplication, _ label: String) {
        let item = app.buttons[label]
        let shown = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label == %@", "Reaction: \(label)")).firstMatch
        for _ in 0..<5 {
            tapTool(app, "table.react", opening: item)
            // Tapped while the menu is still opening, an item does nothing: wait for it to settle.
            usleep(600_000)
            guard item.exists, item.isHittable else { continue }
            item.tap()
            if shown.waitForExistence(timeout: 10) { return }
        }
        XCTFail("the reaction \(label) was never shown")
    }

    func testPlaysToAShowdownRebuysAndSitsOut() throws {
        let app = launch(
            server: try environment("RIVERMIND_SERVER"),
            ["RIVERMIND_TABLE_SEATS": "3", "RIVERMIND_TABLE_BOTS": "calling_station", "RIVERMIND_TABLE_BUY_IN": "40"])
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "3 seats")
        expect(element(app, "table.seat.0"), "label BEGINSWITH %@", "Your seat: ")

        // Calling bots call everything, so checking and calling goes to a showdown.
        var frames = Frames()
        let shows = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", ", shows ")).firstMatch
        let result = element(app, "table.result")
        play(app, frames: &frames) { _ in
            shows.exists && (result.label.contains(" wins ") || result.label.contains(" split "))
        }
        XCTAssertGreaterThanOrEqual(frames.turns, 2)

        // A reaction shows beside the guest's seat.
        react(app, "Nice hand")

        // The rebuy: the buy-in was 40 big blinds, so there is room to add.
        let confirm = app.buttons["rebuy.confirm"]
        tapTool(app, "table.rebuy", opening: confirm)
        confirm.tap()
        // During a hand the chips come after it, and the seat tools say so until then. On the
        // guest's turn the action panel covers the tools, and the log says “adds” only once
        // the hand is over, so the hand is played on until one of the two shows: left to wait
        // at a turn, the guest ran out of time and the hand outlasted the wait (CI at 06a7c35
        // on iOS 26.5, and here under load on 2026-12-09).
        let pending = app.staticTexts["table.pendingRebuy"]
        if !pending.waitForExistence(timeout: 3) {
            let hand = element(app, "table.hand")
            let dealt = hand.label
            var noted = false
            play(app, frames: &frames, timeout: 120) { _ in
                if pending.exists { noted = true }
                // The label is “Hand #2, flop”: another number is another hand.
                return noted || hand.label.prefix(while: { $0 != "," }) != dealt.prefix(while: { $0 != "," })
            }
            if !noted { expectInLog(app, "label CONTAINS %@", " adds ") }
        }

        // Sitting out, and back.
        tapTool(app, "table.sitOut", until: app.buttons["table.sitIn"])
        play(app, frames: &frames, timeout: 60) { _ in element(app, "table.dock").label == "You are sitting out." }
        tapTool(app, "table.sitIn", until: app.buttons["table.sitOut"])
        // Another turn after coming back, to compare its frames too.
        let turns = frames.turns
        play(app, frames: &frames) { $0.turns > turns }
        checkNothingUnder(frames)
        leave(app)
    }

    /// A settled hand reviewed from the dock and from the hand log, over the felt, with the
    /// next hand played while it is open (P5D.8); then the same hand in “Your hands”, and the
    /// bots and fairness screens.
    func testReviewsAHandAtTheTableAndInYourHands() throws {
        let app = launch(
            server: try environment("RIVERMIND_SERVER"),
            ["RIVERMIND_TABLE_SEATS": "2", "RIVERMIND_TABLE_BOTS": "calling_station", "RIVERMIND_TABLE_BUY_IN": "40"])
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(element(app, "table.seat.0").waitForExistence(timeout: UIWait.screen))
        XCTAssertFalse(app.buttons["table.coachButton"].exists, "wallet tables must not offer strategy coaching")
        var frames = Frames()
        let reviewHand = app.buttons["table.reviewHand"]
        play(app, frames: &frames) { _ in reviewHand.exists && reviewHand.isHittable && !self.element(app, "table.actions").exists }
        let handLabel = element(app, "table.hand").label
        reviewHand.tap()

        // The review opens on the result, over the felt.
        let review = element(app, "review")
        XCTAssertTrue(review.waitForExistence(timeout: UIWait.screen))
        let stage = element(app, "replay.stage")
        expect(stage, "label BEGINSWITH %@", "Result · step ")
        app.buttons["replay.first"].tap()
        expect(stage, "label CONTAINS %@", "step 1 of ")
        XCTAssertFalse(app.buttons["replay.first"].isEnabled)
        app.buttons["replay.next"].tap()
        expect(stage, "label CONTAINS %@", "step 2 of ")
        app.buttons["replay.last"].tap()
        expect(stage, "label BEGINSWITH %@", "Result")
        XCTAssertTrue(review.frame.maxY <= app.buttons["table.sitOut"].frame.minY, "the review covers the zone")

        // The next turn comes with the review open, and its buttons stand where they did.
        let turns = frames.turns
        play(app, frames: &frames) { $0.turns > turns }
        XCTAssertTrue(review.exists, "the review closed by itself")
        app.buttons["review.close"].tap()
        XCTAssertFalse(review.waitForExistence(timeout: 2))

        // “Review last hand” from the hand log opens the newest settled hand.
        app.buttons["table.logButton"].tap()
        let last = app.buttons["table.reviewLast"]
        XCTAssertTrue(last.waitForExistence(timeout: UIWait.sheet))
        last.tap()
        XCTAssertTrue(review.waitForExistence(timeout: UIWait.screen))
        app.buttons["review.close"].tap()
        checkNothingUnder(frames)
        leave(app)

        // “Your hands” lists the hand, and opens it to replay.
        let hands = app.buttons["lobby.hands"]
        XCTAssertTrue(scrollTo(app, hands))
        hands.tap()
        XCTAssertTrue(element(app, "hands").waitForExistence(timeout: UIWait.sheet))
        // The guest's stats (P6.2): this table's hands count, so the figures are shown.
        let played = element(app, "hands.stat.hands")
        XCTAssertTrue(played.waitForExistence(timeout: UIWait.screen), "no stats panel")
        XCTAssertTrue(played.label.hasPrefix("Hands, "), played.label)
        XCTAssertFalse(played.label.hasSuffix(", 0"), played.label)
        XCTAssertTrue(element(app, "hands.stat.bb").exists)
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "Your hands with stats"
        shot.lifetime = .keepAlways
        add(shot)
        let number = handLabel.firstMatch(of: /Hand #(\d+)/).map { String($0.1) } ?? ""
        // The same guest practises in another test: take a hand of this table's.
        let row = app.buttons.matching(
            NSPredicate(format: "identifier == %@ AND NOT (label CONTAINS %@)", "hands.row.\(number)", "Practice")
        ).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: UIWait.screen), "hand #\(number) is not listed")
        row.tap()
        XCTAssertTrue(element(app, "hand.detail").waitForExistence(timeout: UIWait.sheet))
        expect(element(app, "replay.stage"), "label BEGINSWITH %@", "Result · step ")
        XCTAssertTrue(element(app, "hand.history").waitForExistence(timeout: UIWait.sheet))
        XCTAssertFalse(app.buttons["hand.practiceAgain"].exists, "a hand at a real table offers practice")
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // The bots, each trained one with its published results, and the fairness screen.
        let bots = app.buttons["lobby.bots"]
        XCTAssertTrue(scrollTo(app, bots))
        bots.tap()
        XCTAssertTrue(element(app, "bots").waitForExistence(timeout: UIWait.sheet))
        let easy = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "RiverMind Easy plays a coherent recreational game")).firstMatch
        XCTAssertTrue(easy.waitForExistence(timeout: 5))
        let easyReport = app.buttons["bots.report.easy_medium"]
        XCTAssertTrue(scrollTo(app, easyReport), "Easy & Medium evaluation link is missing")
        let lifelikeReport = app.buttons["bots.report.lifelike"]
        XCTAssertTrue(scrollTo(app, lifelikeReport), "Lifelike evaluation link is missing")
        app.navigationBars.buttons.element(boundBy: 0).tap()
        let fairness = app.buttons["lobby.fairness"]
        XCTAssertTrue(scrollTo(app, fairness))
        fairness.tap()
        XCTAssertTrue(element(app, "fairness").waitForExistence(timeout: UIWait.sheet))
        // The table rules are the page's words, below the fold.
        let rule = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "Blinds and the button")).firstMatch
        XCTAssertTrue(scrollTo(app, rule))
        app.navigationBars.buttons.element(boundBy: 0).tap()
    }

    /// From a practice hand in “Your hands”, practice again goes back to the practice table.
    func testPracticesAgainFromAReview() throws {
        let app = launch(server: try environment("RIVERMIND_SERVER"), arguments: ["-practice"])
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        var frames = Frames()
        let reviewHand = app.buttons["table.reviewHand"]
        play(app, frames: &frames) { _ in reviewHand.exists }
        leave(app)
        let hands = app.buttons["lobby.hands"]
        XCTAssertTrue(scrollTo(app, hands))
        hands.tap()
        let row = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "hands.row.", "Practice")
        ).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: UIWait.screen), "no practice hand listed")
        row.tap()
        let again = app.buttons["hand.practiceAgain"]
        XCTAssertTrue(again.waitForExistence(timeout: UIWait.sheet))
        again.tap()
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        leave(app)
    }

    /// P10.6: starting a focused strategy drill from the lobby sits at a practice table
    /// with the live Strategy Coach sheet and Hint available.
    func testPracticeCoachAndStrategyDrill() throws {
        let app = launch(server: try environment("RIVERMIND_SERVER"))
        app.toLobby()
        // The drills are on the practice screen, behind the lobby's row for it.
        let more = element(app, "lobby.practiceMore")
        XCTAssertTrue(scrollTo(app, more), "the practice row is missing")
        more.tap()
        XCTAssertTrue(element(app, "practice.ready").waitForExistence(timeout: UIWait.sheet))
        let drills = app.buttons["lobby.drills"]
        let drillsDisclosure = drills.exists ? drills : element(app, "lobby.drills")
        XCTAssertTrue(scrollTo(app, drillsDisclosure), "Strategy drills disclosure is missing")
        drillsDisclosure.tap()
        let openDrill = app.buttons["lobby.drill.preflop_open"]
        XCTAssertTrue(scrollTo(app, openDrill), "Preflop open drill is missing")
        openDrill.tap()

        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "practice chips")
        XCTAssertTrue(app.buttons["table.call"].waitForExistence(timeout: UIWait.screen))

        let coach = app.buttons["table.coachButton"]
        app.tap(coach, until: element(app, "coach.sheet"))
        let hint = app.buttons["coach.hint"]
        XCTAssertTrue(hint.waitForExistence(timeout: UIWait.sheet))
        hint.tap()
        XCTAssertTrue(element(app, "coach.card").waitForExistence(timeout: UIWait.screen), "coach advice card did not appear")
        app.buttons["coach.done"].tap()
        leave(app)
    }

    /// Scrolls the lobby until `target` stands whole on the screen, where a tap reaches it.
    private func scrollTo(_ app: XCUIApplication, _ target: XCUIElement) -> Bool {
        app.reveal(target)
    }

    func testBustsAndPlaysAgainAtPractice() throws {
        let app = launch(server: try environment("RIVERMIND_SEEDED_SERVER"), arguments: ["-practice"])
        // A launch that rejoined a table the seeded site no longer has (it starts afresh with
        // each run of ios/test.sh) lands in the lobby once the table is gone: practise from there.
        let lobby = element(app, "lobby.ready")
        let end = Date().addingTimeInterval(UIWait.screen)
        while !element(app, "table.seat.0").exists && !lobby.exists && Date() < end { usleep(500_000) }
        if lobby.exists && !element(app, "table.screen").exists {
            let practice = app.buttons["lobby.practice"]
            XCTAssertTrue(practice.waitForExistence(timeout: UIWait.sheet))
            practice.tap()
        }
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        expect(element(app, "table.stakes"), "label ENDSWITH %@", "practice chips")

        // The seeded deck: checking or calling at every turn, the guest is out of chips in
        // the fourth hand.
        var frames = Frames()
        let out = element(app, "table.outOfChips")
        play(app, frames: &frames, timeout: 120) { _ in out.exists }
        let refill = app.buttons["table.refill"]
        XCTAssertEqual(refill.label, "Play again with 300 chips")
        // Kept every run, so `checkNothingUnder` holds it to the main row: `play` stops as soon
        // as the line shows and saw the refill only on a slow runner, which found it 6 points
        // into Call's place (P6A.13).
        frames.others["table.refill"] = refill.frame
        refill.tap()
        expectInLog(app, "label CONTAINS %@", " adds 300")
        XCTAssertFalse(out.exists)
        let turns = frames.turns
        play(app, frames: &frames) { $0.turns > turns }
        checkNothingUnder(frames)
        leave(app)
    }

    func testTheSeatMenuMutesAndReports() async throws {
        let server = try environment("RIVERMIND_SERVER")
        let other = FullTable.Guest(server: server)
        try await other.start()
        let made = try await other.send("POST", "/api/tables", ["seats": 2, "bots": NSNull(), "big_blind": 50])
        let id = try XCTUnwrap(made["table_id"] as? String)

        let app = launch(server: server, ["RIVERMIND_JOIN_TABLE": id])
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        let person = element(app, "table.seat.0")
        expect(person, "label BEGINSWITH %@", "Seat 1: ")
        XCTAssertFalse(person.label.contains("(bot)"))
        person.tap()

        let mute = app.buttons["seatMenu.mute"]
        XCTAssertTrue(mute.waitForExistence(timeout: UIWait.sheet))
        mute.tap()
        expect(element(app, "seatMenu.relation"), "label == %@", "Muted")
        expect(app.buttons["seatMenu.mute"], "label == %@", "Unmute")
        app.buttons["seatMenu.mute"].tap()
        expect(app.buttons["seatMenu.mute"], "label == %@", "Mute")
        XCTAssertFalse(element(app, "seatMenu.relation").exists)

        app.buttons["seatMenu.report"].tap()
        expect(element(app, "seatMenu.reported"), "label == %@", "Thanks: the report was sent for review.")
        app.buttons["seatMenu.report"].tap()
        expect(element(app, "seatMenu.reported"), "label == %@", "You already reported this today; it counts once.")
        app.buttons["seatMenu.close"].tap()
        XCTAssertTrue(element(app, "table.seat.0").waitForExistence(timeout: UIWait.sheet))
        leave(app)
    }
}
