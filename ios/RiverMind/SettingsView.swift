import RiverMindKit
import SwiftUI

/// The app's settings (P5D.13, P6.5): what the site keeps, the card back, the table's speed,
/// the keys and the voice settings, and what an app adds, its haptics and its sounds with
/// their mute. Opened from the
/// lobby's toolbar and from the table's bar, as a sheet over either.
///
/// Voice's settings are the voice page's own, kept in its storage as the site keeps them
/// in a browser's, so they read and change through a voice page: the table's when the
/// sheet is opened there, or one of the sheet's own from the lobby.
struct SettingsView: View {
    @Bindable var preferences: Preferences
    /// The table's voice, when the sheet is opened at a table.
    let voice: AppVoice?
    let client: APIClient
    @Environment(\.dismiss) private var dismiss
    @State private var own: AppVoice?
    @State private var page: VoicePage?

    var body: some View {
        NavigationStack {
            Form {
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
                    Text("Face-down cards show this back. The faces are always four-colour.")
                }
                Section {
                    Toggle("Haptics on your turn", isOn: $preferences.haptics)
                        .accessibilityIdentifier("settings.haptics")
                    Toggle("Sounds", isOn: $preferences.sounds)
                        .accessibilityIdentifier("settings.sounds")
                    Button("Play the turn sound") { TableSounds.shared.play(.turn, if: true) }
                        .disabled(!preferences.sounds)
                        .accessibilityIdentifier("settings.tryTurn")
                } header: {
                    Text("At the table")
                } footer: {
                    Text("A chime when your turn comes and another when you win a pot. Turning Sounds off mutes them; the phone's silent switch mutes them too.")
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
        // The sheet's own voice page, from the lobby: a transparent point, where WebKit runs it.
        .background(alignment: .topLeading) {
            if let page { VoicePageView(page: page).frame(width: 1, height: 1).allowsHitTesting(false) }
        }
        .onAppear {
            // “Play the turn sound” from the lobby: its player is made in the background.
            TableSounds.shared.prepare()
            guard voice == nil, page == nil, VoicePage.bundled != nil else { return }
            let mine = AppVoice()
            own = mine
            page = VoicePage(voice: mine, client: client)
        }
    }

    private var shown: AppVoice? { voice ?? own }

    @ViewBuilder private var voiceSection: some View {
        if VoicePage.bundled != nil {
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
                        "Each voice from its seat's side of the table",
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
}

extension EnvironmentValues {
    /// The card back the guest chose, for every face-down card (P5D.13).
    @Entry var cardBack: CardBack = .burgundy
}
