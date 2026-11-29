import XCTest

/// Table voice between the app and browsers (P5D.10), run by `ios/voice-crossplay.sh`,
/// which seats people in Chromium, Firefox and WebKit at a table with no bots, puts them in
/// voice and names the table. The app takes a seat, joins voice on a tone (the Simulator's
/// microphone gives no audio on a Mac), and records every voice code it shows while one of
/// the browsers leaves voice; the script compares them with the browsers'. Then the app
/// leaves voice and the table.
@MainActor
final class VoiceCrossPlayUITests: XCTestCase {
    func testTalksWithPeopleInBrowsers() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_CROSSPLAY"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh") }
        let names = (environment["RIVERMIND_CROSSPLAY_NAMES"] ?? "").split(separator: "|").map(String.init)
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launchEnvironment["RIVERMIND_VOICE_VECTORS"] = "1"
        app.launchEnvironment["RIVERMIND_VOICE_TONE"] = environment["RIVERMIND_VOICE_TONE"] ?? "733"
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        for name in names {
            let seat = any.matching(NSPredicate(format: "label CONTAINS %@", ": \(name),")).firstMatch
            XCTAssertTrue(seat.waitForExistence(timeout: 30), "\(name) is not at the table")
        }

        // Voice is offered: the card, with what voice is and the 18+ note.
        let open = app.buttons["voice.open"]
        XCTAssertTrue(open.waitForExistence(timeout: 30), "voice is not offered")
        Self.openVoice(app)
        XCTAssertTrue(any["voice.about"].waitForExistence(timeout: 10))
        XCTAssertTrue(any["voice.about"].label.contains("end-to-end encrypted"))
        XCTAssertTrue(any["voice.about"].label.contains("18+"))
        app.buttons["voice.join"].tap()

        // In voice: the panel shows the voice code. Every code it shows, in order, from the
        // first, until it has shown a second one for five seconds: the browsers' side has one
        // of them leave voice once it hears the app.
        let code = any["voice.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 60), "no voice code: \(any["voice.failure"].label)")
        var codes: [String] = []
        var since = Date()
        let deadline = Date().addingTimeInterval(240)
        while Date() < deadline {
            if code.exists, let words = Self.words(code.label), codes.last != words {
                codes.append(words)
                since = Date()
                print("VOICE-CODE \(words)")
            }
            if codes.count >= 2, Date().timeIntervalSince(since) > 5 { break }
            usleep(200_000)
        }
        XCTAssertGreaterThanOrEqual(codes.count, 2, "the voice code never changed: \(codes)")
        print("VOICE-CODES " + Self.json(codes))

        // The quality lamp, the meter, and the people at the table with their own mute.
        XCTAssertTrue(any["voice.quality"].waitForExistence(timeout: 30))
        XCTAssertTrue(any["voice.level"].exists)
        let people = (0 ..< 4).filter { any["voice.person.\($0)"].exists }
        XCTAssertGreaterThanOrEqual(people.count, 2, "the panel lists \(people)")
        for seat in people {
            XCTAssertTrue(app.buttons["voice.person.\(seat).mute"].exists)
        }
        // RFC 9605's vectors pass in the app's own voice page, as on the voice checks' page.
        let vectors = any["voice.vectors"]
        XCTAssertTrue(vectors.waitForExistence(timeout: 30), "the vectors never answered")
        XCTAssertTrue(vectors.label.hasSuffix(" 0 failures"), vectors.label)
        XCTAssertTrue(vectors.label.hasPrefix("SFrame vectors: 289 headers"), vectors.label)
        print("VOICE-VECTORS \(vectors.label)")

        // Mute and unmute the microphone, then leave: the sheet closes and the table offers
        // voice again.
        let mute = app.buttons["voice.panelMute"]
        mute.tap()
        XCTAssertTrue(Self.label(of: mute, becomes: "Unmute"), "muting showed \(mute.label)")
        mute.tap()
        XCTAssertTrue(Self.label(of: mute, becomes: "Mute"), "unmuting showed \(mute.label)")
        app.buttons["voice.leave"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 20))
        XCTAssertTrue(open.waitForExistence(timeout: 20))
        // Some time in voice's departure before the table goes too, so the others' group
        // moves on without the app first.
        sleep(5)
        app.buttons["table.leave"].tap()
    }

    /// `ios/voice-crossplay.sh unreachable`: the voice service announces an address nothing
    /// answers at, as a network that blocks voice's port leaves it (and as an IPv6-only
    /// network would, were WebKit unable to reach the voice service's IPv4 address through
    /// NAT64). The app tries voice, says why it cannot connect, and the table plays on.
    func testSaysWhenVoiceCannotConnect() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_UNREACHABLE"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh unreachable") }
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launchEnvironment["RIVERMIND_VOICE_TONE"] = "733"
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.buttons["voice.open"].waitForExistence(timeout: 30), "voice is not offered")
        Self.openVoice(app)
        XCTAssertTrue(app.buttons["voice.join"].waitForExistence(timeout: 10))
        app.buttons["voice.join"].tap()

        // Each try gives up on its own; after two whose audio never reached the media server,
        // the room ends (4504) and the card says why, with the table still there.
        let failure = any["voice.failure"]
        XCTAssertTrue(failure.waitForExistence(timeout: 120), "voice never said it could not connect")
        print("VOICE-FAILURE \(failure.label)")
        XCTAssertTrue(failure.label.contains("could not connect from this network"), failure.label)
        XCTAssertTrue(failure.label.contains("The table plays as before."), failure.label)
        app.buttons["voice.close"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 10))

        // The table plays on: a later hand is dealt, the app acting on its turns.
        let hand = any["table.hand"]
        func handNumber() -> Int? {
            guard let match = hand.label.firstMatch(of: /Hand #(\d+)/) else { return nil }
            return Int(match.1)
        }
        XCTAssertTrue(hand.waitForExistence(timeout: 30))
        let first = handNumber() ?? 0
        let call = app.buttons["table.call"]
        let deadline = Date().addingTimeInterval(120)
        while Date() < deadline, (handNumber() ?? 0) < first + 2 {
            if call.exists, call.isEnabled, call.isHittable { call.tap() }
            usleep(300_000)
        }
        XCTAssertGreaterThanOrEqual(handNumber() ?? 0, first + 2, "the table stopped at hand \(first)")
        print("VOICE-HANDS \(first) to \(handNumber() ?? 0)")
        app.buttons["table.leave"].tap()
    }

    /// Opens the voice card from the seat tools. On the guest's turn the action panel covers
    /// them, as it does on the site, so the turn is taken first (check or call).
    private static func openVoice(_ app: XCUIApplication) {
        let sheet = app.descendants(matching: .any)["voice.sheet"]
        let call = app.buttons["table.call"]
        for _ in 0 ..< 20 where !sheet.exists {
            if call.exists, call.isHittable {
                call.tap()
                usleep(500_000)
                continue
            }
            app.buttons["voice.open"].tap()
            _ = sheet.waitForExistence(timeout: 3)
        }
        XCTAssertTrue(sheet.exists, "the voice card did not open")
    }

    private static func label(of element: XCUIElement, becomes text: String) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", text), object: element)
        return XCTWaiter().wait(for: [expectation], timeout: 10) == .completed
    }

    /// The four words of “Voice code w1 w2 w3 w4”.
    private static func words(_ label: String) -> String? {
        guard label.hasPrefix("Voice code ") else { return nil }
        let words = label.dropFirst("Voice code ".count).split(separator: " ")
        return words.count == 4 ? words.joined(separator: " ") : nil
    }

    private static func json(_ codes: [String]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: codes), as: UTF8.self)
    }
}
