// Table voice in the app (P5D.10, D-24): the site's own TableVoice runs in a web view the
// person never sees (`web/voice/app/bridge.svelte.ts`), and this is the app's side of the
// bridge to it. The app hands the page the table and the guest's relations as protocol v2
// JSON and each tap as a command; the page sends back what the table shows of voice. So
// voice decides nothing here: joining, the group, the keys, the voice code, who is heard
// and how loud are the page's, as they are on the site.
//
// What the app adds is the phone's: voice ends when the app goes to the background or a
// call takes the audio (Q-16 as D-24 changed it), and the table then says so and offers
// voice again with one tap.

import Foundation
import Observation

/// What the page says of voice: TableVoice's own fields, and each seat's voice.
public struct VoiceState: Decodable, Sendable, Equatable {
    /// `idle` (not offered here), `offer` (the card is up), `joining`, `in`, `reconnecting`,
    /// `out` (offered, and the person is out of it) or `failed`.
    public var phase: String
    public var offered: Bool
    /// `talk` or `listen`.
    public var mode: String
    public var inVoice: Bool
    /// The microphone is open and sending.
    public var live: Bool
    public var speakingSelf: Bool
    public var selfMuted: Bool
    public var deafened: Bool
    public var talking: Bool
    public var pushToTalk: Bool
    public var micProblem: String?
    public var denoiseProblem: String?
    public var failure: String?
    /// The table voice code's four words, the same on every screen in one group.
    public var code: [String]?
    /// Someone in the group is not seated: the microphone is held.
    public var strangers: Bool
    /// The person may not speak until then (a moderator's suspension), in milliseconds.
    public var silencedUntil: Double?
    /// `good`, `fair` or `poor`.
    public var quality: String?
    public var needsGesture: Bool
    public var announcement: String
    public var notice: String?
    public var denoise: Bool
    public var bitrate: Int
    /// The voice card asks at every table, rather than doing what it was told last.
    public var ask: Bool
    /// Each voice from its seat's side of the table.
    public var spatial: Bool
    public var seats: [SeatVoiceState]

    public func seat(_ seat: Int) -> SeatVoiceState? { seats.first { $0.seat == seat } }
}

/// What one seat shows of its person's voice.
public struct SeatVoiceState: Decodable, Sendable, Equatable {
    public var seat: Int
    public var ref: String
    /// `talking`, `muted`, `deafened`, `listening` or `out`.
    public var state: String
    public var speaking: Bool
    /// The guest muted them.
    public var mutedByMe: Bool
    public var volume: Double
}

/// A tap, for the page's TableVoice.
public enum VoiceCommand: Equatable, Sendable {
    /// The voice card's buttons: `join`, `listen` or `not-now`.
    case choose(String)
    case offer, leave, speak, listenOnly, resumeSound
    case toggleSelfMute, toggleDeafen, press, release
    case toggleMute(ref: String)
    case setVolume(ref: String, volume: Double)
    case setPushToTalk(Bool)
    case setDenoise(Bool)
    case setBitrate(Int)
    case setAsk(Bool)
    case setSpatial(Bool)
    /// Run RFC 9605's vectors in the page (a debug build's UI tests).
    case vectors
    /// What the page hears of each stream (a debug build's UI tests).
    case diagnostics

    /// The command as the page reads it.
    public var json: [String: any Sendable] {
        switch self {
        case let .choose(choice): ["name": "choose", "choice": choice]
        case .offer: ["name": "offer"]
        case .leave: ["name": "leave"]
        case .speak: ["name": "speak"]
        case .listenOnly: ["name": "listenOnly"]
        case .resumeSound: ["name": "resumeSound"]
        case .toggleSelfMute: ["name": "toggleSelfMute"]
        case .toggleDeafen: ["name": "toggleDeafen"]
        case .press: ["name": "press"]
        case .release: ["name": "release"]
        case let .toggleMute(ref): ["name": "toggleMute", "ref": ref]
        case let .setVolume(ref, volume): ["name": "setVolume", "ref": ref, "volume": volume]
        case let .setPushToTalk(value): ["name": "setPushToTalk", "value": value]
        case let .setDenoise(value): ["name": "setDenoise", "value": value]
        case let .setBitrate(value): ["name": "setBitrate", "value": value]
        case let .setAsk(value): ["name": "setAsk", "value": value]
        case let .setSpatial(value): ["name": "setSpatial", "value": value]
        case .vectors: ["name": "vectors"]
        case .diagnostics: ["name": "diagnostics"]
        }
    }
}

/// What the page's run of RFC 9605's vectors found (`sframe-vectors.ts`'s `VectorCheck`).
public struct VectorCheck: Decodable, Sendable, Equatable {
    public var headers: Int
    public var frames: Int
    public var otherSuites: Int
    public var failures: [String]
}

public enum VectorResult: Sendable, Equatable {
    case checked(VectorCheck)
    case failed(String)

    /// One line, for a debug build's panel.
    public var text: String {
        switch self {
        case let .checked(check):
            "SFrame vectors: \(check.headers) headers, \(check.frames) frames, \(check.failures.count) failures"
        case let .failed(error): "SFrame vectors failed: \(error)"
        }
    }
}

/// One stream the page hears (`TableVoice.diagnostics()`'s `heard`): whose seat, the gain
/// its person's volume gives it, and whether sound is arriving in it now.
public struct HeardVoice: Decodable, Sendable, Equatable {
    public var seat: Int?
    public var gain: Double?
    public var speaking: Bool

    /// One line, for a debug build's panel: `seat 2 speaking gain 1.00`.
    public var text: String {
        let gain = gain.map { String(format: "%.2f", $0) } ?? "none"
        return "seat \(seat.map(String.init) ?? "none") \(speaking ? "speaking" : "quiet") gain \(gain)"
    }
}

/// Why voice ended without the person leaving it.
public enum VoiceEnding: String, Sendable, Equatable {
    case background, interruption
}

@MainActor @Observable public final class AppVoice {
    /// The page's newest word on voice; nil until it has said anything.
    public private(set) var state: VoiceState?
    /// The page has loaded and takes the table.
    public private(set) var ready = false
    /// The page's last error, for the panel and the logs.
    public private(set) var problem: String?
    /// Voice ended by itself, and the table says so until the person joins again or
    /// dismisses it.
    public private(set) var ended: VoiceEnding?
    /// The microphone's level as the page measures what it sends, 0 to 1, while in voice
    /// with the microphone; the panel's meter lights `VoiceWords.lit(level)` lamps.
    public private(set) var level = 0.0
    /// What RFC 9605's vectors gave in the page, once asked (`VoiceCommand.vectors`).
    public private(set) var vectors: VectorResult?
    /// What the page hears of each stream, once asked (`VoiceCommand.diagnostics`).
    public private(set) var heard: [HeardVoice]?

    /// Runs a script in the page; the web view's host sets it.
    @ObservationIgnored public var run: (@MainActor (String) -> Void)?

    @ObservationIgnored private var sent: String?
    @ObservationIgnored private var waiting: String?

    public init() {}

    /// The table changed: who is seated, and whether the guest may be in voice.
    public func update(view: TableView?, relations: [RelationItem]) {
        guard let view, let script = try? Self.updateScript(view: view, relations: relations) else { return }
        guard script != sent else { return }
        if ready, let run {
            sent = script
            run(script)
        } else {
            waiting = script
        }
    }

    public func send(_ command: VoiceCommand) {
        guard ready, let run, let script = Self.commandScript(command) else { return }
        if case .choose = command { ended = nil }
        run(script)
    }

    /// A message the page posted to the `voice` handler, as JSON.
    public func receive(_ data: Data) {
        guard let message = try? JSONDecoder().decode(Message.self, from: data) else { return }
        switch message.kind {
        case "ready":
            ready = true
            if let script = waiting, let run {
                waiting = nil
                sent = script
                run(script)
            }
        case "state":
            if let next = message.state { state = next }
        case "vectors":
            vectors = message.check.map { .checked($0) } ?? .failed(message.error ?? "no answer")
        case "diagnostics":
            heard = message.heard ?? []
        case "level":
            level = message.level ?? 0
        case "interrupted":
            end(.interruption)
        case "error":
            problem = message.message
        default:
            break
        }
    }

    /// The page was loaded again (its process ended, or the app reloaded it): nothing it
    /// was told before stands.
    public func reloaded() {
        ready = false
        waiting = sent ?? waiting
        sent = nil
        state = nil
        level = 0
        heard = nil
    }

    /// The app went to the background, or a call took the audio: WebKit stops the page's
    /// audio and ends its microphone, so leave voice cleanly, and say so on return.
    public func end(_ why: VoiceEnding) {
        guard let state, state.inVoice || state.phase == "joining" else { return }
        guard ended == nil else { return }
        send(.leave)
        ended = why
    }

    /// “Join voice” after it ended by itself: back in as the person was, talking or not.
    public func joinAgain(talking: Bool) {
        ended = nil
        send(.choose(talking ? "join" : "listen"))
    }

    public func dismissEnded() { ended = nil }

    /// What the table says once voice ended by itself.
    public static func endedText(_ why: VoiceEnding) -> String {
        switch why {
        case .background: "Voice ended when RiverMind went to the background."
        case .interruption: "Voice ended for a call."
        }
    }

    /// `rivermind.update(view, relations)`, with both as JSON.
    public static func updateScript(view: TableView, relations: [RelationItem]) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let viewText = String(decoding: try encoder.encode(view), as: UTF8.self)
        let relationsText = String(decoding: try encoder.encode(relations), as: UTF8.self)
        return "window.rivermind.update(\(viewText), \(relationsText))"
    }

    /// `rivermind.command(command)`, as JSON.
    public static func commandScript(_ command: VoiceCommand) -> String? {
        guard let data = try? JSONSerialization.data(withJSONObject: command.json, options: [.sortedKeys]) else {
            return nil
        }
        return "window.rivermind.command(\(String(decoding: data, as: UTF8.self)))"
    }

    private struct Message: Decodable {
        var kind: String
        var state: VoiceState?
        var message: String?
        var level: Double?
        var check: VectorCheck?
        var error: String?
        var heard: [HeardVoice]?
    }
}
