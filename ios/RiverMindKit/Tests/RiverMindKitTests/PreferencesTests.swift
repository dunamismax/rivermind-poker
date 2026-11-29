import Foundation
import Testing
@testable import RiverMindKit

/// The app's settings (P5D.13): their defaults, and that they are kept across launches.
@MainActor struct PreferencesTests {
    private func defaults() -> UserDefaults {
        let name = "PreferencesTests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    @Test func aNewGuestHasTheSitesBackWithHapticsAndSounds() {
        let preferences = Preferences(defaults: defaults())
        #expect(preferences.cardBack == .burgundy)
        #expect(preferences.haptics)
        #expect(preferences.sounds)
    }

    @Test func choicesAreKept() {
        let store = defaults()
        let preferences = Preferences(defaults: store)
        preferences.cardBack = .green
        preferences.haptics = false
        preferences.sounds = false
        let again = Preferences(defaults: store)
        #expect(again.cardBack == .green)
        #expect(!again.haptics)
        #expect(!again.sounds)
    }

    @Test func anUnknownBackIsTheDefault() {
        let store = defaults()
        store.set("lattice-purple", forKey: Preferences.Keys.cardBack)
        #expect(Preferences(defaults: store).cardBack == .burgundy)
    }

    @Test func everyBackHasAName() {
        #expect(Set(CardBack.allCases.map(\.title)).count == CardBack.allCases.count)
    }
}
