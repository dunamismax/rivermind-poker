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
        #expect(preferences.feltTheme == .emerald)
        #expect(preferences.deckColors == .twoColor)
        #expect(preferences.avatarIndex == nil)
        #expect(preferences.haptics)
        #expect(preferences.sounds)
        #expect(preferences.soundVolume == 0.8)
        #expect(preferences.speed == .normal)
        #expect(preferences.shortcuts)
        #expect(preferences.autoMuckLosing)
        #expect(preferences.motion(reduced: false) == 1)
    }

    @Test func choicesAreKept() {
        let store = defaults()
        let preferences = Preferences(defaults: store)
        preferences.cardBack = .green
        preferences.feltTheme = .burgundy
        preferences.deckColors = .fourColor
        preferences.avatarIndex = 3
        preferences.haptics = false
        preferences.sounds = false
        preferences.soundVolume = 0.45
        preferences.speed = .fast
        preferences.shortcuts = false
        preferences.autoMuckLosing = false
        let again = Preferences(defaults: store)
        #expect(again.cardBack == .green)
        #expect(again.feltTheme == .burgundy)
        #expect(again.deckColors == .fourColor)
        #expect(again.avatarIndex == 3)
        #expect(!again.haptics)
        #expect(!again.sounds)
        #expect(again.soundVolume == 0.45)
        #expect(again.speed == .fast)
        #expect(!again.shortcuts)
        #expect(!again.autoMuckLosing)
    }

    @Test func themeDeckAndAvatarDefaultsValidateBadInput() {
        let store = defaults()
        store.set("neon", forKey: Preferences.Keys.feltTheme)
        store.set("rainbow", forKey: Preferences.Keys.deckColors)
        store.set(99, forKey: Preferences.Keys.avatarIndex)
        store.set(3.5, forKey: Preferences.Keys.soundVolume)
        let prefs = Preferences(defaults: store)
        #expect(prefs.feltTheme == .emerald)
        #expect(prefs.deckColors == .twoColor)
        #expect(prefs.avatarIndex == nil)
        #expect(prefs.soundVolume == 1.0)
        #expect(Set(FeltTheme.allCases.map(\.title)).count == 4)
        #expect(DeckColors.twoColor.mapped(Palette.suitClubs) == Palette.suitSpades)
        #expect(DeckColors.twoColor.mapped(Palette.suitDiamonds) == Palette.suitHearts)
        #expect(DeckColors.fourColor.mapped(Palette.suitClubs) == Palette.suitClubs)
        #expect(DeckColors.fourColor.mapped(Palette.suitDiamonds) == Palette.suitDiamonds)
    }

    /// The speed scales the table's motion (P6.5); off, or reduced motion, stills it.
    @Test func theSpeedScalesTheTablesMotion() {
        let preferences = Preferences(defaults: defaults())
        preferences.speed = .fast
        #expect(preferences.motion(reduced: false) == 0.5)
        #expect(preferences.motion(reduced: true) == nil)
        preferences.speed = .off
        #expect(preferences.motion(reduced: false) == nil)
        let store = defaults()
        store.set("slow", forKey: Preferences.Keys.speed)
        #expect(Preferences(defaults: store).speed == .normal)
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
