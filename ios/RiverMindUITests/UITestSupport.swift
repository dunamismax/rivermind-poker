import XCTest

/// How long the UI tests wait (P6A.13). CI's macOS runner is sometimes many times slower
/// than this Mac: it once took 23 s to set up a launch's automation session, and 50 s for
/// one accessibility snapshot of a table that had just opened, while a test waited 20 s.
/// A wait returns as soon as its element comes, so a long one costs only a failing test.
enum UIWait {
    /// A screen: the lobby after a launch, a table after a tap, a label a server changes.
    static let screen: TimeInterval = 60
    /// A sheet or card a tap opens on a screen already there.
    static let sheet: TimeInterval = 30
}

extension XCUIApplication {
    /// Launches the app and starts from the lobby: a launch rejoins the table the app
    /// followed when it last ran (AGENTS.md), and an earlier test, a failed one above all,
    /// may have left it at one.
    func launchToLobby(file: StaticString = #filePath, line: UInt = #line) {
        launch()
        toLobby(file: file, line: line)
    }

    /// Leaves the table the app shows, if it shows one, and waits for the lobby. A lobby
    /// that could not reach the server is tried again, as a person would, three times at
    /// most: CI's runner once took longer than the app's request timeout (P6A.13).
    func toLobby(file: StaticString = #filePath, line: UInt = #line) {
        let lobby = descendants(matching: .any)["lobby.ready"].firstMatch
        let failed = descendants(matching: .any)["lobby.failed"].firstMatch
        let retry = buttons["Try again"]
        let leave = buttons["table.leave"]
        var retries = 0
        let end = Date().addingTimeInterval(UIWait.screen * 2)
        while !lobby.exists && Date() < end {
            if leave.exists {
                leave.tap()
                break
            }
            if failed.exists && retry.exists && retries < 3 {
                retries += 1
                retry.tap()
            }
            usleep(500_000)
        }
        XCTAssertTrue(lobby.waitForExistence(timeout: UIWait.screen), "the lobby did not come", file: file, line: line)
    }

    /// Taps `button` until `target` is there, three times at most. A tap can land on a
    /// banner from the system over the app's bar (CI's simulator showed “Ready for Apple
    /// Intelligence” there, and a tap on the hand log opened Settings), so the app is brought
    /// back to the front before each try, and a banner is waited out.
    @discardableResult
    func tap(
        _ button: XCUIElement, until target: XCUIElement, file: StaticString = #filePath, line: UInt = #line
    ) -> Bool {
        for _ in 0..<3 {
            if target.exists { return true }
            if state != .runningForeground {
                activate()
                _ = wait(for: .runningForeground, timeout: UIWait.sheet)
            }
            waitOutBanners()
            if button.waitForExistence(timeout: UIWait.sheet) && button.isHittable { button.tap() }
            if target.waitForExistence(timeout: UIWait.sheet) { return true }
        }
        XCTFail("\(target) did not come after tapping \(button)", file: file, line: line)
        return false
    }

    /// Scrolls until `element` stands whole on the screen, below the navigation bar and above
    /// the home indicator's strip, and says whether it does. XCUITest calls an element hittable
    /// when any sliver of it shows, and taps that sliver: a row swiped up under the bar took a
    /// tap meant for it (CI's run 46487637012), and so did “Your hands” left at 862 to 915
    /// points of an 874-point screen, where the tap went to the strip and nothing opened (run
    /// 46527423658). A row near its place is dragged there slowly, so the list stops where
    /// it is put; one far below is swiped up to.
    @discardableResult
    func reveal(_ element: XCUIElement, swipes: Int = 12) -> Bool {
        var last: CGRect?
        for attempt in 0...swipes {
            let shown = element.exists && element.isHittable
            var offset: CGFloat?
            if shown {
                let screen = windows.firstMatch.frame
                let bar = navigationBars.firstMatch
                let top = (bar.exists ? bar.frame.maxY : screen.minY) + 16
                let bottom = screen.maxY - 44
                let frame = element.frame
                if frame.minY >= top && frame.maxY <= bottom { return true }
                // Taller than the room between them: shown is as far as it goes.
                if frame.height > bottom - top && frame.minY < bottom && frame.maxY > top { return true }
                // A drag left it where it was: the list is at its end. Shown, if the middle of
                // it, where a tap lands, is clear of the bar and the strip (CI's run 47589046476,
                // where the tournament form's last button sat at the list's end on CI's simulator).
                if frame == last && frame.midY > top && frame.midY < bottom { return true }
                last = frame
                // Up (negative) when it hangs below the bottom, down when it is under the bar.
                offset = frame.maxY > bottom ? bottom - 24 - frame.maxY : top + 24 - frame.minY
            }
            if attempt == swipes { break }
            if let offset {
                let middle = coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                middle.press(
                    forDuration: 0.05,
                    thenDragTo: middle.withOffset(CGVector(dx: 0, dy: max(-300, min(300, offset)))),
                    withVelocity: .slow, thenHoldForDuration: 0.3)
            } else {
                swipeUp()
            }
        }
        return false
    }

    /// Waits, at most 15 s, while the system shows a notification banner.
    func waitOutBanners() {
        let banner = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            .otherElements["NotificationShortLookView"]
        for _ in 0..<30 where banner.exists { usleep(500_000) }
    }
}
