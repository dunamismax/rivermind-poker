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

    /// Waits, at most 15 s, while the system shows a notification banner.
    func waitOutBanners() {
        let banner = XCUIApplication(bundleIdentifier: "com.apple.springboard")
            .otherElements["NotificationShortLookView"]
        for _ in 0..<30 where banner.exists { usleep(500_000) }
    }
}
