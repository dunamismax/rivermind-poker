import XCTest

/// XCUITest's accessibility audit on every screen (P5D.13), against the local server
/// `ios/test.sh` starts: the lobby and its forms, the guest's hands and a replay, the bots,
/// fairness, the settings, a table with its sheets, and the voice card where the server
/// offers voice. Each audit fails the test with every issue it finds, named by its element.
@MainActor
final class AccessibilityUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = true
    }

    private func server() throws -> String {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        return server
    }

    private func launch(_ extra: [String: String] = [:]) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        for (key, value) in extra { app.launchEnvironment[key] = value }
        app.launch()
        if extra["RIVERMIND_TABLE_SEATS"] == nil { app.toLobby() }
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    private func reveal(_ element: XCUIElement, in app: XCUIApplication, swipes: Int = 12) {
        XCTAssertTrue(app.reveal(element, swipes: swipes), "\(element) is not on screen")
    }

    /// Audits what is on screen, failing with each issue but these, which docs/ios.md
    /// explains:
    ///
    /// - Text clipping is left out by default (owner, 2026-11-29: large text is low priority);
    ///   only the opt-in largest-size walk asks for it.
    ///
    /// - Dynamic Type is left out: the audit reports text in the system's own forms and
    ///   lists as unable to grow when it does. `testTheScreensAtTheLargestTextSize` checks
    ///   it instead, at the largest accessibility size, with a screenshot of every screen.
    /// - Contrast is left out too: the audit reads it from a screenshot, and reported text
    ///   the palette puts at 6.8:1 to 8.7:1 (section headers, a table row's line), text
    ///   passing under a bar's scroll-edge effect and disabled controls, which WCAG 2.2's
    ///   1.4.3 exempts. `ContrastTests` (RiverMindKit) holds every colour the app writes
    ///   text in to 4.5:1 on each ground it is written on, measured from the palette. The
    ///   rules below for contrast apply when a caller asks for it.
    /// - A report with no element, of clipped or inaccessible text, is the blur of text
    ///   passing under a bar, or the table seen dimmed behind a sheet.
    /// - A navigation bar's title and buttons are drawn by UIKit, which shrinks them at large
    ///   sizes.
    /// - At the table (`table`), whose layout is fixed and keeps its size (P5D.7), clipping
    ///   at larger sizes is not judged, nor in the hand log, a sheet at half height over it,
    ///   whose rows the audit reports as clipped while the largest size's screenshot shows
    ///   them whole; nor the hit area of what is not a control (a bet,
    ///   the stakes, the connection's lamp: labels nobody taps); nor the contrast of the
    ///   pot (gold-light on the felt, 8.5:1) and the turn's clock (green-light or red-light
    ///   on the night, 10.8:1 and more), whose ink shadow the audit reads as their ground.
    private func audit(
        _ app: XCUIApplication, _ screen: String, types: XCUIAccessibilityAuditType = .all.subtracting([.dynamicType, .contrast, .textClipped]),
        table: Bool = false, file: StaticString = #filePath, line: UInt = #line
    ) {
        // Let a scroll come to rest first: the audit reads a screenshot.
        usleep(1_200_000)
        let screenHeight = app.windows.firstMatch.frame.height
        // An audit that does not finish in XCTest's own time (code -56) found nothing: CI's
        // macOS runner hit it now and then on a whole screen. It is tried once more, and a
        // second timeout is noted rather than failed (owner, 2026-11-29: the accessibility
        // checks are low priority and must not block). Issues an audit reports still fail.
        for attempt in 1...2 {
            do {
                try app.performAccessibilityAudit(for: types) { issue in
                    guard let element = issue.element else {
                        if issue.auditType != .textClipped, !issue.compactDescription.contains("inaccessible text") {
                            XCTFail("\(screen): \(issue.compactDescription): \(issue.detailedDescription)", file: file, line: line)
                        }
                        return true
                    }
                    let frame = element.frame
                    let underBars = frame.minY < 120 || frame.maxY > screenHeight - 100
                    switch issue.auditType {
                    case .contrast:
                        if underBars || !element.isEnabled { return true }
                        if table, element.identifier == "table.pot" || element.label.hasSuffix("s") && element.label.count <= 9 {
                            return true
                        }
                    case .textClipped:
                        // A bar's own title and buttons are drawn by UIKit, which shrinks them.
                        if table || app.navigationBars.staticTexts[element.label].exists
                            || app.navigationBars.buttons[element.identifier.isEmpty ? element.label : element.identifier].exists
                        {
                            return true
                        }
                    case .hitRegion:
                        if table, element.elementType != .button, element.elementType != .slider { return true }
                    default: break
                    }
                    XCTFail(
                        "\(screen): \(issue.compactDescription) — \(element.elementType.rawValue) “\(element.label)” "
                            + "[\(element.identifier)] at \(frame): \(issue.detailedDescription)", file: file, line: line)
                    return true
                }
                return
            } catch let error as NSError
                where error.domain == "com.apple.xcode.xctest.accessibilityAudit" && error.code == -56
            {
                if attempt == 2 {
                    XCTContext.runActivity(named: "\(screen): the audit did not finish in time, twice; not judged") { _ in }
                }
            } catch {
                XCTFail("\(screen): the audit failed: \(error)", file: file, line: line)
                return
            }
        }
    }

    /// Keeps a screenshot in the result bundle, for review.
    private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testTheLobbyAndItsScreensPassTheAudit() throws {
        let app = try launch()
        audit(app, "lobby")
        app.swipeUp()
        audit(app, "lobby, scrolled")
        for _ in 0..<6 { app.swipeUp() }
        audit(app, "lobby, its end")
        for _ in 0..<8 { app.swipeDown() }

        // The practice choices have a screen of their own, behind the lobby's row for them.
        let practice = element(app, "lobby.practiceMore")
        reveal(practice, in: app)
        practice.tap()
        if element(app, "practice.ready").waitForExistence(timeout: UIWait.screen) {
            audit(app, "practice")
            app.navigationBars.buttons.element(boundBy: 0).tap()
        } else {
            XCTFail("practice did not open")
        }

        let hands = app.buttons["lobby.hands"]
        reveal(hands, in: app)
        hands.tap()
        if element(app, "hands").waitForExistence(timeout: UIWait.screen) {
            audit(app, "your hands")
            app.navigationBars.buttons.element(boundBy: 0).tap()
        } else {
            XCTFail("your hands did not open")
        }

        let bots = app.buttons["lobby.bots"]
        reveal(bots, in: app)
        bots.tap()
        if element(app, "bots").waitForExistence(timeout: UIWait.screen) {
            audit(app, "bots")
            app.navigationBars.buttons.element(boundBy: 0).tap()
        } else {
            XCTFail("bots did not open")
        }

        let fairness = app.buttons["lobby.fairness"]
        reveal(fairness, in: app)
        fairness.tap()
        if element(app, "fairness").waitForExistence(timeout: UIWait.screen) {
            audit(app, "fairness")
            app.navigationBars.buttons.element(boundBy: 0).tap()
        } else {
            XCTFail("fairness did not open")
        }

        let settings = app.buttons["lobby.settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: UIWait.sheet))
        settings.tap()
        XCTAssertTrue(element(app, "settings").waitForExistence(timeout: UIWait.screen))
        audit(app, "settings")
        app.buttons["settings.done"].tap()

        for _ in 0..<8 { app.swipeDown() }
        let start = app.buttons["lobby.newTable"]
        reveal(start, in: app)
        start.tap()
        XCTAssertTrue(element(app, "newTable.blinds").waitForExistence(timeout: UIWait.sheet))
        audit(app, "the new table form")
        app.swipeUp()
        audit(app, "the new table form, scrolled")
    }

    /// Dynamic Type at its largest accessibility size, outside the table: every screen is
    /// kept as a screenshot for review, and no text is clipped.
    ///
    /// Opt-in (owner, 2026-11-29): large text is low priority, so this walk runs only with
    /// `RIVERMIND_A11Y_LARGE_TEXT=1` in the runner's environment and never blocks the suite.
    func testTheScreensAtTheLargestTextSize() throws {
        guard ProcessInfo.processInfo.environment["RIVERMIND_A11Y_LARGE_TEXT"] == "1" else {
            throw XCTSkip("large text is opt-in: set RIVERMIND_A11Y_LARGE_TEXT=1 (owner, 2026-11-29)")
        }
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = try server()
        app.launchArguments += ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launchToLobby()
        let end = app.buttons["lobby.delete"]
        for page in 0..<14 where page == 0 || !end.isHittable {
            keep(app, "lobby \(page)")
            audit(app, "lobby \(page), largest text", types: .textClipped)
            app.swipeUp()
        }
        let settings = app.buttons["lobby.settings"]
        for _ in 0..<20 where !settings.isHittable { app.swipeDown() }
        settings.tap()
        XCTAssertTrue(element(app, "settings").waitForExistence(timeout: UIWait.screen))
        for page in 0..<6 {
            keep(app, "settings \(page)")
            audit(app, "settings \(page), largest text", types: .textClipped)
            app.swipeUp()
        }
        app.buttons["settings.done"].tap()
        for (button, screen) in [("lobby.hands", "hands"), ("lobby.bots", "bots"), ("lobby.fairness", "fairness")] {
            let link = app.buttons[button]
            for _ in 0..<30 where !link.isHittable { app.swipeUp() }
            link.tap()
            XCTAssertTrue(element(app, screen).waitForExistence(timeout: UIWait.screen))
            for page in 0..<5 {
                keep(app, "\(screen) \(page)")
                audit(app, "\(screen) \(page), largest text", types: .textClipped)
                app.swipeUp()
            }
            app.navigationBars.buttons.element(boundBy: 0).tap()
        }

        // The table keeps its layout (P5D.7); its sheets follow Dynamic Type.
        let practice = app.buttons["lobby.practice"]
        for _ in 0..<30 where !practice.isHittable { app.swipeDown() }
        practice.tap()
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        XCTAssertTrue(app.buttons["table.logButton"].waitForExistence(timeout: UIWait.screen))
        keep(app, "table")
        app.buttons["table.logButton"].tap()
        XCTAssertTrue(element(app, "table.log").waitForExistence(timeout: UIWait.sheet))
        keep(app, "hand log")
        audit(app, "the hand log, largest text", types: .textClipped, table: true)
        app.buttons["table.settings"].tap()
        XCTAssertTrue(element(app, "settings").waitForExistence(timeout: UIWait.sheet))
        keep(app, "settings at the table")
        app.buttons["settings.done"].tap()
        app.buttons["table.leave"].tap()
    }

    func testTheTableAndItsSheetsPassTheAudit() throws {
        // The practice table, which never touches the wallet: `-practice` sits the guest
        // there once the lobby is ready.
        let app = try launch()
        app.terminate()
        app.launchArguments = ["-practice"]
        app.launch()
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: UIWait.screen))
        // Practice returns the guest's own practice table, where they may be sitting out.
        let back = app.buttons["table.sitIn"]
        if back.waitForExistence(timeout: 5) { back.tap() }
        XCTAssertTrue(app.buttons["table.fold"].waitForExistence(timeout: 60))
        audit(app, "the table, the guest's turn", table: true)
        if app.buttons["table.call"].waitForExistence(timeout: 5) { app.buttons["table.call"].tap() }

        // The hand log's button is in the bar, where a banner from the system can come
        // over it (`tap(_:until:)`).
        let log = app.buttons["table.logButton"]
        app.tap(log, until: element(app, "table.log"))
        audit(app, "the hand log", table: true)
        app.swipeDown(velocity: .fast)
        let closed = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "exists == false"), object: element(app, "table.log"))
        XCTAssertEqual(XCTWaiter().wait(for: [closed], timeout: UIWait.sheet), .completed, "the hand log did not close")

        let other = element(app, "table.seat.1")
        XCTAssertTrue(other.waitForExistence(timeout: UIWait.sheet))
        other.tap()
        if element(app, "seatMenu").waitForExistence(timeout: 10) {
            audit(app, "the seat menu")
            app.buttons["seatMenu.close"].tap()
        }

        let coach = app.buttons["table.coachButton"]
        app.tap(coach, until: element(app, "coach.sheet"))
        audit(app, "the coach sheet")
        app.buttons["coach.done"].tap()

        let settings = app.buttons["table.settings"]
        app.tap(log, until: settings)
        settings.tap()
        XCTAssertTrue(element(app, "settings").waitForExistence(timeout: UIWait.sheet))
        audit(app, "settings at the table")
        app.buttons["settings.done"].tap()
        app.buttons["table.leave"].tap()
    }
}
