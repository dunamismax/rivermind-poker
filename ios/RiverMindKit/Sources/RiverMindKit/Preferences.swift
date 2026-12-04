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

    /// A tap of the phone when the guest's turn comes.
    public var haptics: Bool {
        didSet { defaults.set(haptics, forKey: Keys.haptics) }
    }

    /// The table's sounds: a chime when the guest's turn comes and another when they win a
    /// pot. Off is their mute; the phone's silent switch mutes them too.
    public var sounds: Bool {
        didSet { defaults.set(sounds, forKey: Keys.sounds) }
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
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? true
        sounds = defaults.object(forKey: Keys.sounds) as? Bool ?? true
        speed = defaults.string(forKey: Keys.speed).flatMap(Speed.init(rawValue:)) ?? .normal
        shortcuts = defaults.object(forKey: Keys.shortcuts) as? Bool ?? true
        autoMuckLosing = defaults.object(forKey: Keys.autoMuckLosing) as? Bool ?? true
    }

    /// How long the table's moves take against their drawn length, or nil when nothing
    /// moves: at the speed “Off”, or when the system asks for reduced motion.
    public func motion(reduced: Bool) -> Double? {
        let factor = speed.factor
        return reduced || factor == 0 ? nil : factor
    }

    enum Keys {
        static let cardBack = "rivermind.cardBack"
        static let haptics = "rivermind.haptics"
        static let sounds = "rivermind.sounds"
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
