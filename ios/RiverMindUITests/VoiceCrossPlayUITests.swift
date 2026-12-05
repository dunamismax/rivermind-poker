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
        app.launchEnvironment["RIVERMIND_VOICE_DIAGNOSTICS"] = "1"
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
        let tapped = Date()
        app.buttons["voice.join"].tap()

        // In voice: the panel shows the voice code. Every code it shows, in order, from the
        // first, until it has shown a second one for five seconds: the browsers' side has one
        // of them leave voice once it hears the app.
        let code = any["voice.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 60), "no voice code: \(any["voice.failure"].label)")
        Self.joined(since: tapped)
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
        // RFC 9605's vectors: the app's SFrame is Swift (SFrame.swift), held to the same 289
        // headers and frames by SFrameTests, and every frame it sends is opened by the
        // site's sframe.ts at the voice checks' Router (ios/voice/test.sh).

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

    /// `ios/voice-crossplay.sh controls`: people in Firefox (on its fake microphone) and
    /// Chromium (listening) are in voice before the app joins. Once the app is in, the
    /// browsers' side kills the voice service's media worker, and the app must come back into
    /// a new group by itself (the recovery order's first rung, close code 1012). Then the
    /// app works each control in turn, saying when (`VOICE-STEP name ms`), while Firefox
    /// records what it shows of the app's seat and whether it hears the app; the script
    /// matches the two. What the app hears of Firefox is checked here, from the page's
    /// diagnostics (`RIVERMIND_VOICE_DIAGNOSTICS`): sound arrives, and stops when the app
    /// deafens or mutes Firefox, and a volume of nothing turns its gain to nothing.
    func testControlsReachTheBrowser() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_CONTROLS"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh controls") }
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launchEnvironment["RIVERMIND_VOICE_DIAGNOSTICS"] = "1"
        app.launchEnvironment["RIVERMIND_VOICE_TONE"] = environment["RIVERMIND_VOICE_TONE"] ?? "733"
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.buttons["voice.open"].waitForExistence(timeout: 30), "voice is not offered")
        Self.openVoice(app)
        let tapped = Date()
        app.buttons["voice.join"].tap()

        // In voice, then the media worker dies: every code the panel shows, until it has
        // shown a second one for five seconds.
        let code = any["voice.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 60), "no voice code: \(any["voice.failure"].label)")
        Self.joined(since: tapped)
        var codes: [String] = []
        var since = Date()
        var reconnecting = false
        let deadline = Date().addingTimeInterval(240)
        while Date() < deadline {
            if code.exists, let words = Self.words(code.label), codes.last != words {
                codes.append(words)
                since = Date()
                print("VOICE-CODE \(words) \(Self.now())")
            }
            if !reconnecting, any.matching(NSPredicate(format: "label BEGINSWITH %@", "Voice was cut off")).firstMatch.exists {
                reconnecting = true
                print("VOICE-RECONNECTING \(Self.now())")
            }
            if codes.count >= 2, Date().timeIntervalSince(since) > 5 { break }
            usleep(200_000)
        }
        XCTAssertGreaterThanOrEqual(codes.count, 2, "voice never came back into a new group: \(codes)")
        print("VOICE-CODES " + Self.json(codes))

        // What the app hears: Firefox's stream, with sound in it.
        let heard = any["voice.heard"]
        XCTAssertTrue(heard.waitForExistence(timeout: 30), "the page's diagnostics never answered")
        XCTAssertTrue(Self.hears(heard) { $0.contains { $0.speaking && $0.seat != nil } }, "the app hears nobody: \(heard.label)")
        let fox = try XCTUnwrap(Self.streams(heard.label).first { $0.speaking }?.seat)
        print("VOICE-FIREFOX \(fox)")

        let step = { (name: String) in print("VOICE-STEP \(name) \(Self.now())") }
        let hold = { _ = usleep(8_000_000) }
        let mute = app.buttons["voice.panelMute"]
        step("talking")
        hold()

        // Muted: the app sends nothing, and Firefox shows its seat muted.
        mute.tap()
        XCTAssertTrue(Self.label(of: mute, becomes: "Unmute"))
        step("muted")
        hold()
        mute.tap()
        XCTAssertTrue(Self.label(of: mute, becomes: "Mute"))

        // Deafened: the app hears nobody and sends nothing.
        let deafen = app.buttons["voice.deafen"]
        deafen.tap()
        XCTAssertTrue(Self.value(of: deafen, becomes: "on"))
        step("deafened")
        XCTAssertTrue(Self.hears(heard) { !$0.contains(where: \.speaking) }, "deafened, the app still hears: \(heard.label)")
        hold()
        deafen.tap()
        XCTAssertTrue(Self.value(of: deafen, becomes: "off"))
        XCTAssertTrue(Self.hears(heard) { $0.contains { $0.seat == fox && $0.speaking } }, "undeafened, the app hears nobody: \(heard.label)")
        step("talking")
        hold()

        // The app mutes Firefox: it no longer hears Firefox, and Firefox still hears it.
        let foxMute = app.buttons["voice.person.\(fox).mute"]
        XCTAssertTrue(foxMute.waitForExistence(timeout: 10))
        foxMute.tap()
        XCTAssertTrue(Self.label(of: foxMute, startsWith: "Unmute "), foxMute.label)
        step("mutedFirefox")
        XCTAssertTrue(Self.hears(heard) { !$0.contains { $0.seat == fox && $0.speaking } }, "the app still hears Firefox: \(heard.label)")
        hold()
        foxMute.tap()
        XCTAssertTrue(Self.label(of: foxMute, startsWith: "Mute "), foxMute.label)
        XCTAssertTrue(Self.hears(heard) { $0.contains { $0.seat == fox && $0.speaking } }, "unmuted, Firefox is not heard: \(heard.label)")

        // Firefox's volume to nothing, then back to the middle (1): only the app's gain moves.
        let volume = app.sliders["voice.person.\(fox).volume"]
        XCTAssertTrue(volume.waitForExistence(timeout: 10))
        Self.reveal(volume, in: app)
        volume.adjust(toNormalizedSliderPosition: 0)
        step("quietFirefox")
        XCTAssertTrue(
            Self.hears(heard) { $0.contains { $0.seat == fox && ($0.gain ?? 1) < 0.05 } },
            "Firefox's gain stayed up: \(heard.label); the slider \(volume.value ?? "none"), hittable \(volume.isHittable)")
        hold()
        volume.adjust(toNormalizedSliderPosition: 0.5)
        XCTAssertTrue(
            Self.hears(heard) { $0.contains { $0.seat == fox && abs(($0.gain ?? 0) - 1) < 0.1 } },
            "Firefox's gain did not come back: \(heard.label)")

        // Listen only: the microphone closes; then back to talking with it.
        Self.reveal(app.buttons["voice.listenOnly"], in: app)
        app.buttons["voice.listenOnly"].tap()
        XCTAssertTrue(app.buttons["voice.speak"].waitForExistence(timeout: 10))
        step("listening")
        hold()
        app.buttons["voice.speak"].tap()
        XCTAssertTrue(mute.waitForExistence(timeout: 20))
        step("talking")
        hold()

        // Push to talk: nothing is sent until the talk button is held.
        let push = app.switches["voice.pushToTalk"]
        XCTAssertTrue(push.waitForExistence(timeout: 10))
        Self.reveal(push, in: app)
        push.switches.firstMatch.tap()
        XCTAssertTrue(Self.value(of: push, becomes: "1"), "push to talk is \(push.value ?? "")")
        step("pushIdle")
        app.buttons["voice.close"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 10))
        hold()
        let talk = Self.talkButton(app)
        step("pushHeld")
        talk.press(forDuration: 8)
        step("pushReleased")
        hold()
        step("end")

        // Push to talk off again, out of voice, and away from the table.
        Self.openVoice(app)
        Self.reveal(push, in: app)
        push.switches.firstMatch.tap()
        XCTAssertTrue(Self.value(of: push, becomes: "0"))
        app.buttons["voice.leave"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 20))
        sleep(3)
        app.buttons["table.leave"].tap()
    }

    /// `ios/voice-crossplay.sh background` (P8.2): the app joins voice with Firefox and
    /// Chromium, then goes to the background for twenty seconds, as when the screen locks,
    /// comes back and leaves voice, saying when (`VOICE-STEP name ms`) while Firefox records
    /// whether it hears the app; the script matches the two. Back in front, the app is in the
    /// same group, on the same code, and still hears Firefox.
    func testKeepsTalkingInTheBackground() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_BACKGROUND"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh background") }
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launchEnvironment["RIVERMIND_VOICE_DIAGNOSTICS"] = "1"
        app.launchEnvironment["RIVERMIND_VOICE_TONE"] = environment["RIVERMIND_VOICE_TONE"] ?? "733"
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.buttons["voice.open"].waitForExistence(timeout: 30), "voice is not offered")
        Self.openVoice(app)
        let tapped = Date()
        app.buttons["voice.join"].tap()
        let code = any["voice.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 60), "no voice code: \(any["voice.failure"].label)")
        Self.joined(since: tapped)
        let heard = any["voice.heard"]
        XCTAssertTrue(heard.waitForExistence(timeout: 30), "the diagnostics never answered")
        XCTAssertTrue(Self.hears(heard) { $0.contains { $0.speaking && $0.seat != nil } }, "the app hears nobody: \(heard.label)")
        // Wait for the group to settle on the code the browsers share with the app in it.
        var codes: [String] = []
        var since = Date()
        let deadline = Date().addingTimeInterval(60)
        while Date() < deadline {
            if code.exists, let words = Self.words(code.label), codes.last != words {
                codes.append(words)
                since = Date()
            }
            if !codes.isEmpty, Date().timeIntervalSince(since) > 6 { break }
            usleep(200_000)
        }
        let before = try XCTUnwrap(codes.last)

        let step = { (name: String) in print("VOICE-STEP \(name) \(Self.now())") }
        step("talking")
        usleep(8_000_000)
        XCUIDevice.shared.press(.home)
        step("background")
        sleep(20)
        app.activate()
        step("back")
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 20))
        if !any["voice.sheet"].exists { Self.openVoice(app) }
        XCTAssertTrue(code.waitForExistence(timeout: 20), "out of voice after the background: \(any["voice.failure"].label)")
        let after = try XCTUnwrap(Self.words(code.label))
        print("VOICE-CODES " + Self.json([before, after]))
        XCTAssertEqual(after, before, "voice was left and joined again in the background")
        XCTAssertTrue(Self.hears(heard) { $0.contains { $0.speaking && $0.seat != nil } }, "back in front, the app hears nobody: \(heard.label)")
        usleep(6_000_000)
        Self.reveal(app.buttons["voice.leave"], in: app)
        step("leaving")
        app.buttons["voice.leave"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 20))
        usleep(1_000_000)
        step("left")
        usleep(10_000_000)
        step("end")
        app.buttons["table.leave"].tap()
    }

    /// `ios/voice-crossplay.sh network`: the audio goes through a relay, which the browsers'
    /// side cuts for a few seconds once Firefox hears the app, and which then reaches the
    /// voice service from new addresses, as after a move to another network. The app is told
    /// nothing; it records every code it shows for ninety seconds from joining, and must end
    /// in voice, hearing Firefox, on the code the browsers share (the script compares).
    func testComesBackAfterTheNetworkChanges() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_NETWORK"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh network") }
        continueAfterFailure = false

        let app = XCUIApplication()
        app.launchEnvironment["RIVERMIND_SERVER"] = server
        app.launchEnvironment["RIVERMIND_JOIN_TABLE"] = id
        app.launchEnvironment["RIVERMIND_VOICE_DIAGNOSTICS"] = "1"
        app.launchEnvironment["RIVERMIND_VOICE_TONE"] = environment["RIVERMIND_VOICE_TONE"] ?? "733"
        app.launch()
        let any = app.descendants(matching: .any)
        XCTAssertTrue(any["table.screen"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.buttons["voice.open"].waitForExistence(timeout: 30), "voice is not offered")
        Self.openVoice(app)
        app.buttons["voice.join"].tap()

        let code = any["voice.code"]
        XCTAssertTrue(code.waitForExistence(timeout: 60), "no voice code: \(any["voice.failure"].label)")
        var codes: [String] = []
        var cutOff = false
        let until = Date().addingTimeInterval(90)
        while Date() < until {
            if code.exists, let words = Self.words(code.label), codes.last != words {
                codes.append(words)
                print("VOICE-CODE \(words) \(Self.now())")
            }
            if !cutOff, any.matching(NSPredicate(format: "label BEGINSWITH %@", "Voice was cut off")).firstMatch.exists {
                cutOff = true
                print("VOICE-RECONNECTING \(Self.now())")
            }
            XCTAssertFalse(any["voice.failure"].exists, "voice ended: \(any["voice.failure"].label)")
            usleep(200_000)
        }
        print("VOICE-CODES " + Self.json(codes))
        XCTAssertTrue(code.exists, "out of voice at the end")
        let heard = any["voice.heard"]
        XCTAssertTrue(
            Self.hears(heard) { $0.contains { $0.speaking && $0.seat != nil } },
            "the app hears nobody after the network came back: \(heard.label)")
        app.buttons["voice.leave"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 20))
        sleep(3)
        app.buttons["table.leave"].tap()
    }

    /// `ios/voice-crossplay.sh full`: the voice service takes two people, and people in
    /// Firefox and Chromium are in voice before the app joins. The service refuses the app's
    /// hello as full (close code 4503's word): the app says voice is full, and the table
    /// plays on.
    func testSaysWhenVoiceIsFull() throws {
        let environment = ProcessInfo.processInfo.environment
        guard environment["RIVERMIND_VOICE_FULL"] == "1", let id = environment["RIVERMIND_JOIN_TABLE"],
              let server = environment["RIVERMIND_SERVER"]
        else { throw XCTSkip("run by ios/voice-crossplay.sh full") }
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
        app.buttons["voice.join"].tap()
        let failure = any["voice.failure"]
        XCTAssertTrue(failure.waitForExistence(timeout: 60), "voice never said it was full")
        print("VOICE-FAILURE \(failure.label)")
        XCTAssertTrue(failure.label.contains("Table voice is full right now"), failure.label)
        XCTAssertTrue(failure.label.contains("The table plays as before."), failure.label)
        // Refused for good: the card offers voice again, and no code ever came.
        XCTAssertTrue(app.buttons["voice.join"].exists)
        XCTAssertFalse(any["voice.code"].exists)
        app.buttons["voice.close"].tap()
        XCTAssertTrue(any["voice.sheet"].waitForNonExistence(timeout: 10))
        try Self.playsOn(app)
        app.buttons["table.leave"].tap()
    }

    /// A later hand is dealt, the app acting on its turns.
    private static func playsOn(_ app: XCUIApplication) throws {
        let hand = app.descendants(matching: .any)["table.hand"]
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
    }

    /// The talk button, clear of the action panel: on the guest's turn the panel covers the
    /// seat tools, so the turn is taken first.
    private static func talkButton(_ app: XCUIApplication) -> XCUIElement {
        let talk = app.buttons["voice.talk"]
        let call = app.buttons["table.call"]
        for _ in 0 ..< 20 {
            if call.exists, call.isHittable {
                call.tap()
                usleep(500_000)
                continue
            }
            if talk.exists, talk.isHittable { break }
            usleep(300_000)
        }
        XCTAssertTrue(talk.isHittable, "the talk button is covered")
        return talk
    }

    /// Scrolls the voice panel until `element` can be touched: down first, then back up.
    private static func reveal(_ element: XCUIElement, in app: XCUIApplication) {
        let panel = app.descendants(matching: .any)["voice.sheet"].scrollViews.firstMatch
        for swipe in [false, false, false, false, true, true, true, true, true, true] where !element.isHittable {
            if swipe { panel.swipeDown() } else { panel.swipeUp() }
        }
        XCTAssertTrue(element.isHittable, "\(element.identifier) is out of reach")
    }

    /// The streams of the panel's debug line, “Heard: seat 2 speaking gain 1.00; …”.
    private static func streams(_ label: String) -> [(seat: Int?, speaking: Bool, gain: Double?)] {
        guard label.hasPrefix("Heard: ") else { return [] }
        return label.dropFirst("Heard: ".count).split(separator: "; ").compactMap { one in
            let parts = one.split(separator: " ")
            guard parts.count == 5 else { return nil }
            return (Int(parts[1]), parts[2] == "speaking", Double(parts[4]))
        }
    }

    /// Whether what the app hears meets `test` within fifteen seconds.
    private static func hears(
        _ line: XCUIElement, _ test: ([(seat: Int?, speaking: Bool, gain: Double?)]) -> Bool
    ) -> Bool {
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline {
            if line.exists, test(streams(line.label)) { return true }
            usleep(250_000)
        }
        return false
    }

    private static func label(of element: XCUIElement, startsWith text: String) -> Bool {
        let expectation = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "label BEGINSWITH %@", text), object: element)
        return XCTWaiter().wait(for: [expectation], timeout: 10) == .completed
    }

    private static func value(of element: XCUIElement, becomes text: String) -> Bool {
        let expectation = XCTNSPredicateExpectation(
            predicate: NSPredicate(format: "value == %@", text), object: element)
        return XCTWaiter().wait(for: [expectation], timeout: 10) == .completed
    }

    /// Milliseconds since 1970, by the clock the browsers' side also reads.
    /// How long joining took, from the tap to the first voice code (P6A.9 compares it).
    private static func joined(since tapped: Date) {
        print("VOICE-JOINED \(Int(Date().timeIntervalSince(tapped) * 1000)) ms after the tap")
    }

    private static func now() -> Int { Int(Date().timeIntervalSince1970 * 1000) }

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
