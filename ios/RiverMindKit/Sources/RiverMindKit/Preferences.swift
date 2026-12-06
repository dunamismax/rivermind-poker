// What the guest chose in the app's settings (P5D.13, P6.5): the card back, the table's
// speed and keys as the site keeps them (web/src/lib/nl/preferences.ts), and what the app
// adds to the site, its haptics, and its sounds. They stay on the phone, in the app's defaults, as a
// browser keeps the site's in its storage; nothing here is sent anywhere. Voice's settings
// are the voice page's own (`VoiceState`), kept where the site keeps them.

import Foundation
import Observation

@MainActor @Observable public final class Preferences {
    /// The back of a face-down card, the site's default first.
    public var cardBack: CardBack {
        didSet { defaults.set(cardBack.rawValue, forKey: Keys.cardBack) }
    }

    /// Clean-2D felt palette (P13.2, D-41); defaults to Classic Emerald.
    public var feltTheme: FeltTheme {
        didSet { defaults.set(feltTheme.rawValue, forKey: Keys.feltTheme) }
    }

    /// Card suit colour mode (P13.2, D-41); defaults to 2-color deck.
    public var deckColors: DeckColors {
        didSet { defaults.set(deckColors.rawValue, forKey: Keys.deckColors) }
    }

    /// Chosen hand-drawn avatar index (`0..<Faces.personAvatars`), or nil for automatic by name.
    public var avatarIndex: Int? {
        didSet {
            if let avatarIndex, (0..<Faces.personAvatars).contains(avatarIndex) {
                defaults.set(avatarIndex, forKey: Keys.avatarIndex)
            } else {
                defaults.removeObject(forKey: Keys.avatarIndex)
            }
        }
    }

    /// Tactile haptics at the table (turn, deal, slider ticks, ≤10 s warning, all-in, pot win).
    public var haptics: Bool {
        didSet { defaults.set(haptics, forKey: Keys.haptics) }
    }

    /// The table's synthesized sounds; off mutes them, and the phone's silent switch mutes them too.
    public var sounds: Bool {
        didSet { defaults.set(sounds, forKey: Keys.sounds) }
    }

    /// Master volume for table sound cues, 0 to 1 (P13.2).
    public var soundVolume: Double {
        didSet {
            let clamped = Self.clampVolume(soundVolume)
            if clamped != soundVolume {
                soundVolume = clamped
                return
            }
            defaults.set(clamped, forKey: Keys.soundVolume)
        }
    }

    /// How fast the table moves (P6.5): as drawn, twice as fast, or not at all.
    public var speed: Speed {
        didSet { defaults.set(speed.rawValue, forKey: Keys.speed) }
    }

    /// A hardware keyboard's keys at the table (P6.5, P5D.12), voice's included.
    public var shortcuts: Bool {
        didSet { defaults.set(shortcuts, forKey: Keys.shortcuts) }
    }

    /// Auto-muck losing hands at non-all-in showdowns (P8.1).
    public var autoMuckLosing: Bool {
        didSet { defaults.set(autoMuckLosing, forKey: Keys.autoMuckLosing) }
    }

    nonisolated public static let autoMuckHint =
        "Hide losing hands automatically at showdown (you can still choose Show cards before the next hand). Winning hands and all-in showdowns are always shown."

    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        cardBack = defaults.string(forKey: Keys.cardBack).flatMap(CardBack.init(rawValue:)) ?? .burgundy
        feltTheme = defaults.string(forKey: Keys.feltTheme).flatMap(FeltTheme.init(rawValue:)) ?? .emerald
        deckColors = defaults.string(forKey: Keys.deckColors).flatMap(DeckColors.init(rawValue:)) ?? .twoColor
        if let rawAvatar = defaults.object(forKey: Keys.avatarIndex) as? Int,
           (0..<Faces.personAvatars).contains(rawAvatar)
        {
            avatarIndex = rawAvatar
        } else {
            avatarIndex = nil
        }
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? true
        sounds = defaults.object(forKey: Keys.sounds) as? Bool ?? true
        if let rawVol = defaults.object(forKey: Keys.soundVolume) as? Double {
            soundVolume = Self.clampVolume(rawVol)
        } else {
            soundVolume = 0.8
        }
        speed = defaults.string(forKey: Keys.speed).flatMap(Speed.init(rawValue:)) ?? .normal
        shortcuts = defaults.object(forKey: Keys.shortcuts) as? Bool ?? true
        autoMuckLosing = defaults.object(forKey: Keys.autoMuckLosing) as? Bool ?? true
    }

    /// Resolves the viewer's own avatar asset name, respecting their local picker choice.
    public func avatarName(for seat: SeatInfo) -> String {
        if seat.kind == .human, let avatarIndex, (0..<Faces.personAvatars).contains(avatarIndex) {
            return "avatar-person-\(avatarIndex)"
        }
        return Faces.avatar(seat)
    }

    public static func clampVolume(_ value: Double) -> Double {
        value.isFinite ? min(1, max(0, (value * 100).rounded() / 100)) : 0.8
    }

    /// How long the table's moves take against their drawn length, or nil when nothing
    /// moves: at the speed “Off”, or when the system asks for reduced motion.
    public func motion(reduced: Bool) -> Double? {
        let factor = speed.factor
        return reduced || factor == 0 ? nil : factor
    }

    enum Keys {
        static let cardBack = "rivermind.cardBack"
        static let feltTheme = "rivermind.feltTheme"
        static let deckColors = "rivermind.deckColors"
        static let avatarIndex = "rivermind.avatarIndex"
        static let haptics = "rivermind.haptics"
        static let sounds = "rivermind.sounds"
        static let soundVolume = "rivermind.soundVolume"
        static let speed = "rivermind.speed"
        static let shortcuts = "rivermind.shortcuts"
        static let autoMuckLosing = "rivermind.autoMuckLosing"
    }
}

/// The table's speed (P6.5), as the site's settings name it.
public enum Speed: String, CaseIterable, Sendable, Hashable, Codable {
    case normal, fast, off

    public var title: String {
        switch self {
        case .normal: "Normal"
        case .fast: "Fast"
        case .off: "Off"
        }
    }

    /// Each duration of the table's motion is multiplied by this; at zero nothing moves.
    public var factor: Double {
        switch self {
        case .normal: 1
        case .fast: 0.5
        case .off: 0
        }
    }

    public static let hint =
        "How quickly cards are dealt and chips move. Off leaves them still, as a system that asks for reduced motion does."
}

extension CardBack {
    /// The back's name in the settings.
    public var title: String {
        switch self {
        case .burgundy: "Burgundy lattice"
        case .navy: "Navy lattice"
        case .green: "Green lattice"
        }
    }
}
