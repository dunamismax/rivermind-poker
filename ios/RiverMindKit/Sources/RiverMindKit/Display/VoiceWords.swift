import Foundation

/// The words and the input meter of table voice that the site's panel and seats and the app
/// both show (P5D.10), ported from `web/src/lib/nl/voice-words.ts` and held to it by the
/// display fixture.
public enum VoiceWords {
    /// The voice card's word on what voice is, with the 18+ note (Q-10).
    public static let about =
        "Talk with the people at this table. Voice is end-to-end encrypted: not even this site can listen, and nothing is recorded. Voice is for adults (18+)."

    public static let reconnecting = "Voice was cut off. Coming back…"

    public static let codeHint = "Voice code. Read it aloud: everyone here should see the same four words."

    public static let strangers =
        "Someone who is not seated at this table is in the voice group. Your microphone is off until they are gone."

    /// A speaking suspension (P4C.8), with its end as the screen writes a time.
    public static func silenced(until: String) -> String {
        "Other players reported what was said in voice, so nobody hears your microphone until \(until). You can still listen."
    }

    /// `good`, `fair` or `poor`, in words.
    public static func quality(_ quality: String) -> String {
        ["good": "Good connection", "fair": "Fair connection", "poor": "Poor connection"][quality] ?? quality
    }

    /// The bitrates a person may choose, in the order the site lists them.
    public static let bitrates: [(rate: Int, text: String)] = [
        (32000, "Saver (32 kbps)"), (64000, "Standard (64 kbps)"), (96000, "High (96 kbps)"),
    ]

    /// What a seat says of its person's place in voice.
    public static func seatState(_ state: String) -> String {
        [
            "talking": "In voice", "muted": "Muted", "deafened": "Deafened", "listening": "Listening only",
            "out": "Not in voice",
        ][state] ?? state
    }

    /// A seat's voice, in words: its state, and whether they speak and whether you muted them.
    public static func seatText(state: String, speaking: Bool, mutedByMe: Bool) -> String {
        seatState(state) + (speaking ? ", speaking" : "") + (mutedByMe ? ", muted by you" : "")
    }

    /// The input meter's lamps.
    public static let levelSegments = 12

    /// How many of the lamps a level lights: on a scale of decibels, from -60 dB to 0.
    /// JavaScript's `Math.round` takes a half up, as `floor(x + 0.5)` does.
    public static func lit(_ level: Double) -> Int {
        guard level > 0 else { return 0 }
        let scaled = ((20 * log10(level) + 60) / 60) * Double(levelSegments)
        return max(0, min(levelSegments, Int((scaled + 0.5).rounded(.down))))
    }
}
