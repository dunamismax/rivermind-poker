// What the guest chose in the app's settings (P5D.13): the card back, and what the app adds
// to the site, its haptics and sounds. They stay on the phone, in the app's defaults, as a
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

    @ObservationIgnored private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        cardBack = defaults.string(forKey: Keys.cardBack).flatMap(CardBack.init(rawValue:)) ?? .burgundy
        haptics = defaults.object(forKey: Keys.haptics) as? Bool ?? true
        sounds = defaults.object(forKey: Keys.sounds) as? Bool ?? true
    }

    enum Keys {
        static let cardBack = "rivermind.cardBack"
        static let haptics = "rivermind.haptics"
        static let sounds = "rivermind.sounds"
    }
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
