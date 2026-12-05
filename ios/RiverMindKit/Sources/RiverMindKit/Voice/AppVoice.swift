// Table voice in the app (P5D.10, P8.2): what the table's screens draw from and send their
// taps to. Since P8.2 voice is native: `NativeTableVoice` (the site's TableVoice ported to
// Swift) over the native voice room, and this is the screens' handle on it. P5D.10 ran the
// site's own voice code in a web view the person never saw, which ended voice whenever the
// app went to the background (Q-16); the state and commands below are still that bridge's
// shapes, which the native voice keeps, so the screens did not change.

import Foundation
import Observation

/// What the table shows of voice: TableVoice's own fields, and each seat's voice.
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

/// A tap, for TableVoice.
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
}

/// One stream voice hears (`TableVoice.diagnostics()`'s `heard`): whose seat, the gain its
/// person's volume gives it, and whether sound is arriving in it now.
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

@MainActor @Observable public final class AppVoice {
    /// Table voice in the app's own code, once the table has one.
    public private(set) var native: NativeTableVoice?
    /// Show what voice hears of each stream (a debug build's checks).
    public var diagnosing = false

    public init() {}

    /// What the table shows of voice; nil until the table has a voice.
    public var state: VoiceState? { native?.state }
    /// The microphone's level, 0 to 1, while in voice with it: the panel's meter lights
    /// `VoiceWords.lit(level)` lamps.
    public var level: Double { native?.level ?? 0 }
    /// What voice hears of each stream, while `diagnosing`.
    public var heard: [HeardVoice]? { diagnosing ? native?.heard : nil }

    public func use(_ voice: NativeTableVoice) {
        native = voice
    }

    /// The table changed: who is seated, and whether the guest may be in voice.
    public func update(view: TableView?, relations: [RelationItem]) {
        guard let view else { return }
        native?.update(view: view, relations: relations)
    }

    public func send(_ command: VoiceCommand) {
        native?.command(command)
    }
}
