import RiverMindKit
import SwiftUI

/// The app's settings (P5D.13, P6.5): what the site keeps, the card back, the table's speed,
/// the keys and the voice settings, and what an app adds, its haptics and its sounds with
/// their mute. Opened from the
/// lobby's toolbar and from the table's bar, as a sheet over either.
///
/// Voice's settings are table voice's own, kept on the phone as the site keeps them in a
/// browser's storage, so they read and change through a table voice: the table's when the
/// sheet is opened there, or one of the sheet's own from the lobby.
struct SettingsView: View {
    @Bindable var preferences: Preferences
    /// The table's voice, when the sheet is opened at a table.
    let voice: AppVoice?
    let client: APIClient
    @Environment(\.dismiss) private var dismiss
    /// Push notifications (P11.5); absent in the gallery and other debug roots.
    @Environment(AppPush.self) private var push: AppPush?
    @State private var own: AppVoice?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Deck colours", selection: $preferences.deckColors) {
                        ForEach(DeckColors.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("settings.deckColors")
                    HStack(spacing: 6) {
                        ForEach(
                            [Card(rank: 14, suit: .spades), Card(rank: 14, suit: .hearts),
                             Card(rank: 14, suit: .diamonds), Card(rank: 14, suit: .clubs)],
                            id: \.self
                        ) { card in
                            CardView(card, k: 0.42)
                                .environment(\.deckColors, preferences.deckColors)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 4)
                    .accessibilityHidden(true)
                } header: {
                    Text("Deck")
                } footer: {
                    Text("Two-colour uses classic red and black; four-colour draws clubs green and diamonds blue.")
                }
                Section {
                    Picker("Felt palette", selection: $preferences.feltTheme) {
                        ForEach(FeltTheme.allCases, id: \.self) { theme in
                            HStack(spacing: 12) {
                                Circle()
                                    .fill(theme.felt.color)
                                    .overlay(Circle().stroke(theme.feltLight.color, lineWidth: 2))
                                    .frame(width: 24, height: 24)
                                Text(theme.title)
                            }
                            .tag(theme)
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(theme.title)
                        }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                    .accessibilityIdentifier("settings.feltTheme")
                } header: {
                    Text("Felt")
                }
                Section {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            Button {
                                preferences.avatarIndex = nil
                            } label: {
                                VStack(spacing: 4) {
                                    ZStack {
                                        Circle()
                                            .fill(Palette.slate.color)
                                            .frame(width: 40, height: 40)
                                        Image(systemName: "sparkles")
                                            .foregroundStyle(Palette.goldLight.color)
                                    }
                                    .overlay(
                                        Circle().stroke(
                                            preferences.avatarIndex == nil ? Palette.gold.color : .clear,
                                            lineWidth: 2.5))
                                    Text("Auto")
                                        .kitFont(Metrics.textXS)
                                        .foregroundStyle(
                                            preferences.avatarIndex == nil ? Palette.goldLight.color : Palette.mist.text)
                                }
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Automatic avatar")
                            .accessibilityIdentifier("settings.avatar.auto")
                            ForEach(0..<Faces.personAvatars, id: \.self) { index in
                                let chosen = preferences.avatarIndex == index
                                Button {
                                    preferences.avatarIndex = index
                                } label: {
                                    VStack(spacing: 4) {
                                        ArtView(named: "avatar-person-\(index)")
                                            .frame(width: 40, height: 40)
                                            .clipShape(Circle())
                                            .overlay(
                                                Circle().stroke(
                                                    chosen ? Palette.gold.color : .clear,
                                                    lineWidth: 2.5))
                                        Text("#\(index + 1)")
                                            .kitFont(Metrics.textXS)
                                            .foregroundStyle(chosen ? Palette.goldLight.color : Palette.mist.text)
                                    }
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("Avatar \(index + 1)")
                                .accessibilityAddTraits(chosen ? .isSelected : [])
                                .accessibilityIdentifier("settings.avatar.\(index)")
                            }
                        }
                        .padding(.vertical, 4)
                    }
                } header: {
                    Text("Avatar")
                } footer: {
                    Text("Shown on your seat at the table. Auto picks one from your name.")
                }
                Section {
                    Picker("Card back", selection: $preferences.cardBack) {
                        ForEach(CardBack.allCases, id: \.self) { back in
                            HStack(spacing: 12) {
                                CardView(.back(back), k: 0.32)
                                Text(back.title)
                            }
                            .tag(back)
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(back.title)
                        }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                    .accessibilityIdentifier("settings.back")
                } header: {
                    Text("Card back")
                } footer: {
                    Text("Face-down cards show this back.")
                }
                Section {
                    Toggle("Haptics", isOn: $preferences.haptics)
                        .accessibilityIdentifier("settings.haptics")
                    Toggle("Sounds", isOn: $preferences.sounds)
                        .accessibilityIdentifier("settings.sounds")
                    if preferences.sounds {
                        HStack(spacing: 10) {
                            Text("Volume")
                            Slider(value: $preferences.soundVolume, in: 0...1, step: 0.05)
                                .accessibilityLabel("Sound volume")
                                .accessibilityValue("\(Int((preferences.soundVolume * 100).rounded())) percent")
                                .accessibilityIdentifier("settings.soundVolume")
                        }
                    }
                    Button("Play the turn sound") {
                        TableSounds.shared.play(.turn, if: true, volume: preferences.soundVolume)
                    }
                        .disabled(!preferences.sounds)
                        .accessibilityIdentifier("settings.tryTurn")
                } header: {
                    Text("At the table")
                } footer: {
                    Text("Tactile feedback and synthesized cardroom cues for dealing, betting, your turn, low clock and winning pots. The phone's silent switch mutes sounds too.")
                }
                Section {
                    Picker("Speed", selection: $preferences.speed) {
                        ForEach(Speed.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("settings.speed")
                } header: {
                    Text("Speed")
                } footer: {
                    Text(Speed.hint)
                }
                Section {
                    Toggle("Keyboard shortcuts", isOn: $preferences.shortcuts)
                        .accessibilityIdentifier("settings.shortcuts")
                    ForEach(TableKeys.shortcuts, id: \.keys) { shortcut in
                        LabeledContent(shortcut.text, value: shortcut.keys)
                            .foregroundStyle(preferences.shortcuts ? Palette.mist.text : Palette.haze.text)
                    }
                } header: {
                    Text("Keyboard")
                } footer: {
                    Text("With a keyboard attached: the table's keys work on your turn, voice's while you are in voice.")
                }
                Section {
                    Toggle("Auto-muck losing hands", isOn: $preferences.autoMuckLosing)
                        .accessibilityIdentifier("settings.autoMuckLosing")
                } header: {
                    Text("Showdown")
                } footer: {
                    Text(Preferences.autoMuckHint)
                }
                voiceSection
                bettingSection
                liveActivitiesSection
                if let push, push.offered { notificationsSection(push) }
            }
            .scrollContentBackground(.hidden)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("settings.done")
                }
            }
            .kitPage()
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("settings")
        }
        .onAppear {
            // “Play the turn sound” from the lobby: its player is made in the background.
            TableSounds.shared.prepare()
            guard voice == nil, own == nil else { return }
            let mine = AppVoice()
            mine.use(NativeVoice.make(client: client))
            own = mine
        }
    }

    /// Notifications on this phone (P11.5): off until turned on here; which kinds come is
    /// the player's choice on every device of theirs.
    @ViewBuilder private func notificationsSection(_ push: AppPush) -> some View {
        Section {
            Toggle(
                "Notifications on this phone",
                isOn: Binding(
                    get: { push.enabled },
                    set: { on in Task { if on { await push.turnOn() } else { await push.turnOff() } } })
            )
            .accessibilityIdentifier("settings.push")
            if push.enabled, let preferences = push.preferences {
                Toggle("Your turn while you are away", isOn: pushBinding(push, preferences, \.turn))
                    .accessibilityIdentifier("settings.push.turn")
                Toggle("Friend requests", isOn: pushBinding(push, preferences, \.friends))
                    .accessibilityIdentifier("settings.push.friends")
                Toggle("Invites to a table", isOn: pushBinding(push, preferences, \.invites))
                    .accessibilityIdentifier("settings.push.invites")
                Toggle(
                    "Club games",
                    isOn: Binding(
                        get: { push.clubAlerts },
                        set: { on in Task { await push.setClub(on) } })
                )
                .accessibilityIdentifier("settings.push.club")
                Toggle(
                    "Tournaments (5-min start & table moves)",
                    isOn: Binding(
                        get: { push.tournamentAlerts },
                        set: { on in Task { await push.setTournament(on) } })
                )
                .accessibilityIdentifier("settings.push.tournament")
                Toggle(
                    "Waitlist seat ready",
                    isOn: Binding(
                        get: { push.waitlistAlerts },
                        set: { on in Task { await push.setWaitlist(on) } })
                )
                .accessibilityIdentifier("settings.push.waitlist")
            }
            if let error = push.error {
                Text(error).foregroundStyle(Palette.haze.text)
            }
        } header: {
            Text("Notifications")
        } footer: {
            Text(AppPush.note)
        }
    }

    private func pushBinding(
        _ push: AppPush, _ preferences: PushPreferences, _ kind: WritableKeyPath<PushPreferences, Bool>
    ) -> Binding<Bool> {
        Binding(
            get: { preferences[keyPath: kind] },
            set: { on in
                var next = preferences
                next[keyPath: kind] = on
                Task { await push.set(next) }
            })
    }

    private var shown: AppVoice? { voice ?? own }

    @ViewBuilder private var bettingSection: some View {
        Section {
            Toggle("Display amounts in BB", isOn: $preferences.displayInBB)
                .accessibilityIdentifier("settings.displayInBB")
            Toggle("Confirm all-in", isOn: $preferences.confirmAllIn)
                .accessibilityIdentifier("settings.confirmAllIn")
            Toggle("Auto-jump to turn (multi-table)", isOn: $preferences.autoJumpTurn)
                .accessibilityIdentifier("settings.autoJumpTurn")
            NavigationLink("Bet presets") {
                BetPresetsSettingsView(preferences: preferences)
            }
            .accessibilityIdentifier("settings.betPresets")
        } header: {
            Text("Betting & display")
        } footer: {
            Text("Switch stacks, pots and action buttons between chips and big blinds, customize preflop and postflop bet buttons, or guard all-in taps.")
        }
    }

    @ViewBuilder private var liveActivitiesSection: some View {
        Section {
            Toggle("Live Activities & Dynamic Island", isOn: $preferences.liveActivities)
                .accessibilityIdentifier("settings.liveActivities")
        } header: {
            Text("Live Activities")
        } footer: {
            Text(Preferences.liveActivitiesHint)
        }
    }

    @ViewBuilder private var voiceSection: some View {
        Section {
            if let voice = shown, let state = voice.state {
                Toggle(
                    "Ask each time (otherwise the app remembers your choice)",
                    isOn: Binding(get: { state.ask }, set: { voice.send(.setAsk($0)) })
                )
                .accessibilityIdentifier("settings.voice.ask")
                Toggle(
                    "Push to talk (hold the talk button)",
                    isOn: Binding(get: { state.pushToTalk }, set: { voice.send(.setPushToTalk($0)) })
                )
                .accessibilityIdentifier("settings.voice.pushToTalk")
                Toggle(
                    "Stronger noise suppression",
                    isOn: Binding(get: { state.denoise }, set: { voice.send(.setDenoise($0)) })
                )
                .accessibilityIdentifier("settings.voice.denoise")
                Picker(
                    "Quality",
                    selection: Binding(get: { state.bitrate }, set: { voice.send(.setBitrate($0)) })
                ) {
                    ForEach(VoiceWords.bitrates, id: \.rate) { Text($0.text).tag($0.rate) }
                }
                .accessibilityIdentifier("settings.voice.bitrate")
                Toggle(
                    "Spatial audio (voices by seat)",
                    isOn: Binding(get: { state.spatial }, set: { voice.send(.setSpatial($0)) })
                )
                .accessibilityIdentifier("settings.voice.spatial")
            } else {
                ProgressView("Reading the voice settings")
                    .accessibilityIdentifier("settings.voice.loading")
            }
        } header: {
            Text("Table voice")
        } footer: {
            Text("The same settings as the voice panel at a table. They stay on this phone.")
        }
    }
}

extension EnvironmentValues {
    /// The card back the guest chose, for every face-down card (P5D.13).
    @Entry var cardBack: CardBack = .burgundy
}

/// Customizable preflop BB multipliers and postflop pot-fraction presets (P13.1).
struct BetPresetsSettingsView: View {
    @Bindable var preferences: Preferences

    var body: some View {
        Form {
            Section {
                ForEach(preferences.preflopPresets.indices, id: \.self) { index in
                    let value = preferences.preflopPresets[index]
                    Stepper(
                        "Open #\(index + 1): \(Bet.preflopMultiplierLabel(value)) BB",
                        value: Binding(
                            get: { preferences.preflopPresets[index] },
                            set: { next in
                                var copy = preferences.preflopPresets
                                copy[index] = min(20.0, max(1.5, (next * 10).rounded() / 10))
                                preferences.preflopPresets = copy
                            }
                        ),
                        in: 1.5...20.0,
                        step: 0.5
                    )
                    .accessibilityIdentifier("settings.preset.preflop.\(index)")
                }
            } header: {
                Text("Preflop open sizes (BB)")
            } footer: {
                Text("Used when opening an unopened pot preflop. Facing a raise automatically offers 3-bet sizing.")
            }

            Section {
                ForEach(preferences.postflopPresets.indices, id: \.self) { index in
                    let value = preferences.postflopPresets[index]
                    Stepper(
                        "Postflop #\(index + 1): \(Bet.postflopFractionLabel(value))",
                        value: Binding(
                            get: { preferences.postflopPresets[index] },
                            set: { next in
                                var copy = preferences.postflopPresets
                                copy[index] = min(5.0, max(0.1, (next * 100).rounded() / 100))
                                preferences.postflopPresets = copy
                            }
                        ),
                        in: 0.1...5.0,
                        step: 0.05
                    )
                    .accessibilityIdentifier("settings.preset.postflop.\(index)")
                }
            } header: {
                Text("Postflop pot fractions")
            } footer: {
                Text("Duplicate clamped sizes are hidden automatically, and All-in stays at the end.")
            }

            Section {
                Button("Reset to defaults") {
                    preferences.resetBetPresets()
                }
                .accessibilityIdentifier("settings.presets.reset")
            }
        }
        .scrollContentBackground(.hidden)
        .navigationTitle("Bet presets")
        .navigationBarTitleDisplayMode(.inline)
        .kitPage()
    }
}
