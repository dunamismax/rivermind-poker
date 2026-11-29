import XCTest

/// The table on every screen (P5D.12): upright and held sideways, on an iPhone and an iPad.
/// At a nine-seat table of calling bots on the guest's turn, every seat, every bet, the
/// board and Fold, Call and Raise are on the screen, no two seats overlap, and no seat or
/// bet is under the main buttons. `ios/test.sh` runs it on its iPhone, and
/// `ios/test.sh layouts` on iPads too; each run keeps a screenshot of every orientation.
@MainActor
final class LayoutUITests: XCTestCase {
    override func setUp() async throws {
        continueAfterFailure = true
    }

    override func tearDown() async throws {
        XCUIDevice.shared.orientation = .portrait
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any)[id].firstMatch
    }

    func testANineSeatTableFitsUpright() throws {
        try check(.portrait, name: "upright")
    }

    func testANineSeatTableFitsSideways() throws {
        try check(.landscapeLeft, name: "sideways")
    }

    /// Split view and Stage Manager give the app a window of its own size: half and a third
    /// of a 13-inch iPad held sideways, and Stage Manager windows from large to the smallest.
    /// A debug build takes the window's size from `RIVERMIND_WINDOW`. On an iPad only.
    func testANineSeatTableFitsInWindows() throws {
        let windows = [(683, 1000), (440, 1000), (1000, 720), (760, 560), (600, 480)]
        for (width, height) in windows {
            try check(.landscapeLeft, name: "window-\(width)x\(height)", window: CGSize(width: width, height: height))
        }
    }

    private func check(_ orientation: UIDeviceOrientation, name: String, window: CGSize? = nil) throws {
        guard let server = ProcessInfo.processInfo.environment["RIVERMIND_SERVER"], !server.isEmpty else {
            throw XCTSkip("RIVERMIND_SERVER names no server; run ios/test.sh")
        }
        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        // A launch rejoins the table the app last followed: leave it first, from the lobby.
        app.launch()
        let lobby = element(app, "lobby.ready")
        for _ in 0..<40 where !lobby.exists && !app.buttons["table.leave"].exists { usleep(500_000) }
        if app.buttons["table.leave"].exists { app.buttons["table.leave"].tap() }
        XCTAssertTrue(lobby.waitForExistence(timeout: 20))
        let frame = app.windows.firstMatch.frame
        if window != nil && max(frame.width, frame.height) < 1000 { throw XCTSkip("windows are an iPad's") }
        app.terminate()
        if let window {
            app.launchEnvironment["RIVERMIND_WINDOW"] = "\(Int(window.width))x\(Int(window.height))"
        }
        app.launchEnvironment["RIVERMIND_TABLE_SEATS"] = "9"
        app.launchEnvironment["RIVERMIND_TABLE_BOTS"] = "calling_station"
        // A small buy-in, so chips left at an earlier run's tables never stop the seat.
        app.launchEnvironment["RIVERMIND_TABLE_BUY_IN"] = "40"
        app.launch()
        XCUIDevice.shared.orientation = orientation
        // Leaves at the end, and waits for the lobby, so the server hears it and the chips
        // come back for the next test's table.
        defer {
            if app.buttons["table.leave"].exists {
                app.buttons["table.leave"].tap()
                _ = element(app, "lobby.ready").waitForExistence(timeout: 20)
            }
        }
        XCTAssertTrue(element(app, "table.screen").waitForExistence(timeout: 30))
        // The main buttons: Fold is not offered when checking is free, so the call's place
        // (Check or Call) is the one always there on the guest's turn.
        let call = app.buttons["table.call"]
        XCTAssertTrue(call.waitForExistence(timeout: 60), "no turn came")
        // The panel fades in: wait until it stands still.
        var last = CGRect.null
        for _ in 0..<20 where call.frame != last {
            last = call.frame
            usleep(150_000)
        }

        let screen = window == nil ? app.windows.firstMatch.frame : element(app, "debug.window").frame
        print("LAYOUT \(name) screen \(screen) call \(call.frame)")
        let offered = ["table.fold", "table.call", "table.raise"].filter { app.buttons[$0].exists }
        let main = offered.map { app.buttons[$0].frame }
        for (id, frame) in zip(offered, main) {
            XCTAssertTrue(screen.contains(frame), "\(name): \(id) at \(frame) is off the screen \(screen)")
        }
        var seats: [(String, CGRect)] = []
        for seat in 0..<9 {
            let pod = element(app, "table.seat.\(seat)")
            XCTAssertTrue(pod.exists, "\(name): seat \(seat) is missing")
            seats.append(("seat \(seat)", pod.frame))
            print("LAYOUT \(name) seat \(seat) \(pod.frame)")
        }
        let bets = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'table.bet.'"))
        var things = seats
        for index in 0..<bets.count {
            let bet = bets.element(boundBy: index)
            things.append((bet.identifier, bet.frame))
        }
        things.append(("board", element(app, "table.board").frame))
        for (id, frame) in things {
            XCTAssertTrue(screen.contains(frame), "\(name): \(id) at \(frame) is off the screen \(screen)")
            for place in main {
                XCTAssertFalse(frame.intersects(place), "\(name): \(id) at \(frame) is under \(place)")
            }
        }
        // A pod's frame has a clear border of six points (`PodView.size`): plates may come that close.
        for (index, (id, frame)) in seats.enumerated() {
            for (other, rect) in seats[(index + 1)...] {
                XCTAssertFalse(
                    frame.insetBy(dx: 6, dy: 6).intersects(rect.insetBy(dx: 6, dy: 6)),
                    "\(name): \(id) at \(frame) overlaps \(other) at \(rect)")
            }
        }
        // `TEST_RUNNER_RIVERMIND_LAYOUT_HOLD=n` holds the table n seconds for a look from
        // outside (`xcrun simctl io <device> screenshot`): XCTest's own capture of a
        // sideways iPad comes back cropped.
        if let hold = ProcessInfo.processInfo.environment["RIVERMIND_LAYOUT_HOLD"].flatMap(UInt32.init) {
            print("LAYOUT \(name) holding")
            sleep(hold)
        }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "table-9-\(name)"
        shot.lifetime = .keepAlways
        add(shot)
    }
}
