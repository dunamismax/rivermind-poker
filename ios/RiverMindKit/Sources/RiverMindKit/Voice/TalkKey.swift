// The table's keys on a hardware keyboard (P5D.12, P6A.10), as the page's: `tableKey` in
// web/src/lib/nl/shortcuts.ts and voice's `keydown` in voice.svelte.ts.
//
// F, C, R, 1 to 5, M and D act on a key's press, so the app gives them SwiftUI shortcuts,
// which act once a press and never while a field has the keyboard (tried by hand with the
// Simulator's keyboard, P6A.10). V is held: it talks from its press to its release, and a
// shortcut gives no release. So the app reads V alone from the GameController keyboard,
// which reports each key going down and coming up whatever has the focus, and `TalkKey`
// decides what the voice page is told.

import Foundation

/// What a key does at the table, or nil. `key` is the key's characters, without modifiers.
public enum TableKey: Equatable, Sendable {
    case fold, call, raise
    /// One of the sizes, 0 to 4: the minimum, ½ pot, ¾ pot, pot or all-in.
    case size(Int)
    case mute, deafen
    /// Held to talk, with push to talk on.
    case talk

    public init?(_ key: String) {
        switch key.lowercased() {
        case "f": self = .fold
        case "c": self = .call
        case "r": self = .raise
        case "1", "2", "3", "4", "5": self = .size(Int(key)! - 1)
        case "m": self = .mute
        case "d": self = .deafen
        case "v": self = .talk
        default: return nil
        }
    }

    /// Read from the key's press and release rather than as a shortcut: V alone. Each key
    /// acts by one path only, so none acts twice for one press.
    public var held: Bool { self == .talk }
}

/// V held to talk (P6A.10): the voice page's `press` as the key goes down and its `release`
/// as it comes up, where the page's own keydown would press (voice.svelte.ts). Whatever ends
/// a hold (the key's release, the app losing the keyboard or going to the background, the
/// keyboard going away, a field taking the keys) lets go of what it pressed, so the
/// microphone is never left open.
public struct TalkKey: Sendable, Equatable {
    /// What stands around a press of V.
    public struct Context: Sendable, Equatable {
        public var inVoice: Bool
        public var pushToTalk: Bool
        /// The settings' “Keyboard shortcuts”, which turns voice's keys off too.
        public var shortcuts: Bool
        /// A text field has the keyboard: the key is typed there.
        public var editing: Bool
        /// Command, Control or Option is held: the key belongs to the system.
        public var modified: Bool

        public init(inVoice: Bool, pushToTalk: Bool, shortcuts: Bool, editing: Bool, modified: Bool) {
            self.inVoice = inVoice
            self.pushToTalk = pushToTalk
            self.shortcuts = shortcuts
            self.editing = editing
            self.modified = modified
        }

        var talks: Bool { inVoice && pushToTalk && shortcuts && !editing && !modified }
    }

    /// V is down and the page was told to press.
    public private(set) var held = false

    public init() {}

    /// The key went down: `.press`, or nil where V does nothing or is already held.
    public mutating func down(_ context: Context) -> VoiceCommand? {
        guard !held, context.talks else { return nil }
        held = true
        return .press
    }

    /// The key came up, or the hold was cancelled: `.release` if this key pressed.
    public mutating func up() -> VoiceCommand? {
        guard held else { return nil }
        held = false
        return .release
    }
}
