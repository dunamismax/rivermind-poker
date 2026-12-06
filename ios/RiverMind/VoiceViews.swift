import AVFoundation
import AVKit
import RiverMindKit
import SwiftUI

// Table voice at the table (P5D.10), drawn natively over the page's TableVoice: the card
// that offers it, the panel with the voice code and every control, the seat tools'
// buttons, and what each seat shows. The words are the site's (NlVoice.svelte). Nothing
// here opens over the zone at the foot, so the action panel's buttons never move.

/// The seat tools' voice buttons: “Voice” to join or open the panel, and the microphone's
/// own button while talking.
struct VoiceButtons: View {
    let voice: AppVoice
    @Binding var showing: Bool

    var body: some View {
        if let state = voice.state, state.phase != "idle" {
            if state.inVoice {
                if state.mode == "talk" {
                    if state.pushToTalk {
                        TalkButton(voice: voice, talking: state.talking)
                            .disabled(state.deafened)
                            .opacity(state.deafened ? 0.5 : 1)
                    } else {
                        Button {
                            voice.send(.toggleSelfMute)
                        } label: {
                            ArtView(named: state.deafened ? "voice-phones-muted" : state.selfMuted || !state.live ? "voice-mic-muted" : "voice-mic")
                                .frame(width: 18, height: 18)
                        }
                        .buttonStyle(.kit(state.selfMuted ? .red : .slate, small: true))
                        .disabled(state.deafened)
                        .accessibilityLabel(state.selfMuted ? "Unmute microphone" : "Mute microphone")
                        .accessibilityIdentifier("voice.mute")
                    }
                }
                Button {
                    voice.send(.toggleDeafen)
                } label: {
                    ArtView(named: state.deafened ? "voice-phones-muted" : "voice-phones")
                        .frame(width: 18, height: 18)
                }
                .buttonStyle(.kit(state.deafened ? .red : .slate, small: true))
                .accessibilityLabel(state.deafened ? "Undeafen" : "Deafen")
                .accessibilityValue(state.deafened ? "on" : "off")
                .accessibilityIdentifier("voice.barDeafen")
                if state.live {
                    HStack(spacing: 3) {
                        Circle().fill(Palette.redLight.color).frame(width: 7, height: 7)
                        Text("Live")
                            .font(.system(size: Metrics.textXS, weight: .semibold))
                            .foregroundStyle(Palette.redLight.color)
                    }
                    .fixedSize()
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("Microphone live")
                    .accessibilityIdentifier("voice.live")
                }
            }
            Button {
                showing = true
            } label: {
                HStack(spacing: 4) {
                    if let quality = state.quality, state.inVoice {
                        Circle().fill(Self.lamp(quality).color).frame(width: 7, height: 7)
                    }
                    Text(state.inVoice ? "Voice" : state.phase == "offer" ? "Join voice" : "Voice")
                }
            }
            .buttonStyle(.kit(state.phase == "offer" ? .amber : .slate, small: true))
            .accessibilityLabel(state.inVoice ? "Table voice" : "Table voice: not joined")
            .accessibilityIdentifier("voice.open")
        }
    }

    static func lamp(_ quality: String) -> RGB {
        switch quality {
        case "good": Palette.greenLight
        case "fair": Palette.gold
        default: Palette.redLight
        }
    }
}

/// Push-to-talk: the microphone sends while the button is held.
struct TalkButton: View {
    let voice: AppVoice
    let talking: Bool

    var body: some View {
        Text("Talk")
            .font(.system(size: Metrics.textS, weight: .semibold))
            .foregroundStyle(talking ? Palette.ink.color : Palette.paper.color)
            .padding(.horizontal, 12)
            .frame(height: ButtonPalette.smallHeight)
            .background(talking ? Palette.gold.color : Palette.slate.color, in: .rect(cornerRadius: 6))
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in if !talking { voice.send(.press) } }
                    .onEnded { _ in voice.send(.release) }
            )
            .accessibilityLabel("Hold to talk")
            .accessibilityAddTraits(.isButton)
            .accessibilityIdentifier("voice.talk")
    }
}

/// The voice card and the panel, in one sheet: the card while out of voice, the panel in it.
struct VoiceSheet: View {
    let voice: AppVoice
    let view: TableView
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let state = voice.state {
                        if state.inVoice { panel(state) } else { card(state) }
                    } else {
                        ProgressView()
                    }
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .navigationTitle("Table voice")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Close") { dismiss() }.accessibilityIdentifier("voice.close")
                }
            }
        }
        .kitPage()
        .accessibilityIdentifier("voice.sheet")
    }

    // MARK: The card

    @ViewBuilder private func card(_ state: VoiceState) -> some View {
        if let failure = state.failure {
            Text(failure).kitFont(Metrics.textS).foregroundStyle(Palette.redLight.color)
                .accessibilityIdentifier("voice.failure")
        }
        Text(VoiceWords.about)
            .kitFont(Metrics.textS)
            .foregroundStyle(Palette.mist.text)
            .accessibilityIdentifier("voice.about")
        HStack(spacing: 10) {
            Button("Join voice") { voice.send(.choose("join")) }
                .buttonStyle(.kit(.amber))
                .disabled(state.phase == "joining")
                .accessibilityIdentifier("voice.join")
            Button("Listen only") { voice.send(.choose("listen")) }
                .buttonStyle(.kit())
                .disabled(state.phase == "joining")
                .accessibilityIdentifier("voice.listen")
            Button("Not now") {
                voice.send(.choose("not-now"))
                dismiss()
            }
            .buttonStyle(.kit(small: true))
            .accessibilityIdentifier("voice.notNow")
        }
        if state.phase == "joining" {
            ProgressView("Joining voice").accessibilityIdentifier("voice.joining")
        }
        Toggle(
            "Ask each time (otherwise this phone remembers your choice)",
            isOn: Binding(get: { state.ask }, set: { voice.send(.setAsk($0)) })
        )
        .kitFont(Metrics.textS)
        .accessibilityIdentifier("voice.ask")
    }

    // MARK: The panel

    @ViewBuilder private func panel(_ state: VoiceState) -> some View {
        if state.phase == "reconnecting" {
            line(VoiceWords.reconnecting, Palette.gold)
        } else if let quality = state.quality {
            HStack(spacing: 6) {
                Circle().fill(VoiceButtons.lamp(quality).color).frame(width: 8, height: 8)
                line(VoiceWords.quality(quality), Palette.mist)
            }
            .accessibilityIdentifier("voice.quality")
        }
        if let until = state.silencedUntil {
            warning(
                VoiceWords.silenced(
                    until: Date(timeIntervalSince1970: until / 1000).formatted(
                        .dateTime.weekday(.abbreviated).hour().minute())))
        }
        if state.strangers {
            warning(VoiceWords.strangers)
            .accessibilityIdentifier("voice.strangers")
        }
        if state.needsGesture {
            Button("Turn on sound") { voice.send(.resumeSound) }.buttonStyle(.kit(.amber, small: true))
        }
        if let notice = state.notice { line(notice, Palette.gold) }
        if let problem = state.micProblem { line(problem, Palette.redLight) }
        if let problem = state.denoiseProblem { line(problem, Palette.mist) }
        if let code = state.code {
            VStack(alignment: .leading, spacing: 4) {
                line(VoiceWords.codeHint, Palette.paperShade)
                Text(code.joined(separator: " · "))
                    .kitFont(Metrics.textM, weight: .semibold)
                    .foregroundStyle(Palette.goldLight.color)
                    .accessibilityLabel("Voice code \(code.joined(separator: " "))")
                    .accessibilityIdentifier("voice.code")
            }
        }
        FlowRow {
            if state.mode == "talk" {
                Button(state.selfMuted ? "Unmute" : "Mute") { voice.send(.toggleSelfMute) }
                    .buttonStyle(.kit(state.selfMuted ? .red : .slate, small: true))
                    .accessibilityIdentifier("voice.panelMute")
            }
            Button("Deafen") { voice.send(.toggleDeafen) }
                .buttonStyle(.kit(state.deafened ? .red : .slate, chosen: state.deafened, small: true))
                .accessibilityValue(state.deafened ? "on" : "off")
                .accessibilityIdentifier("voice.deafen")
            if state.mode == "talk" {
                Button("Listen only") { voice.send(.listenOnly) }
                    .buttonStyle(.kit(small: true))
                    .accessibilityIdentifier("voice.listenOnly")
            } else {
                Button("Use my microphone") { voice.send(.speak) }
                    .buttonStyle(.kit(small: true))
                    .accessibilityIdentifier("voice.speak")
            }
            Button("Leave voice") { voice.send(.leave) }
                .buttonStyle(.kit(.red, small: true))
                .accessibilityIdentifier("voice.leave")
        }
        if state.mode == "talk" {
            LevelMeter(lit: VoiceWords.lit(voice.level))
            Toggle(
                "Push to talk (hold the talk button)",
                isOn: Binding(get: { state.pushToTalk }, set: { voice.send(.setPushToTalk($0)) })
            )
            .kitFont(Metrics.textS)
            .accessibilityIdentifier("voice.pushToTalk")
            Toggle(
                "Stronger noise suppression",
                isOn: Binding(get: { state.denoise }, set: { voice.send(.setDenoise($0)) })
            )
            .kitFont(Metrics.textS)
            .accessibilityIdentifier("voice.denoise")
            Picker(
                "Quality",
                selection: Binding(get: { state.bitrate }, set: { voice.send(.setBitrate($0)) })
            ) {
                ForEach(VoiceWords.bitrates, id: \.rate) { Text($0.text).tag($0.rate) }
            }
            .kitFont(Metrics.textS)
            .accessibilityIdentifier("voice.bitrate")
        }
        Toggle(
            "Spatial audio (voices by seat)",
            isOn: Binding(get: { state.spatial }, set: { voice.send(.setSpatial($0)) })
        )
        .kitFont(Metrics.textS)
        .accessibilityIdentifier("voice.spatial")
        AudioRouteRow()
        people(state)
        #if DEBUG
            if let heard = voice.heard {
                line("Heard: " + heard.map(\.text).joined(separator: "; "), Palette.paperShade)
                    .accessibilityIdentifier("voice.heard")
            }
        #endif
    }

    @ViewBuilder private func people(_ state: VoiceState) -> some View {
        let mine = view.you.seat
        let others = state.seats.filter { $0.seat != mine }
        if !others.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                line("People at the table", Palette.paperShade)
                ForEach(others, id: \.seat) { person in
                    PersonRow(voice: voice, person: person, name: view.seats[safe: person.seat]??.name ?? "Seat \(person.seat + 1)")
                }
            }
        }
    }

    private func line(_ text: String, _ colour: RGB) -> some View {
        Text(text).kitFont(Metrics.textS).foregroundStyle(colour.text)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func warning(_ text: String) -> some View {
        Text(text)
            .kitFont(Metrics.textS)
            .foregroundStyle(Palette.paper.color)
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.redDeep.color, in: .rect(cornerRadius: 6))
    }

}

/// Native iOS audio route picker (P16.3): lets the player switch Speaker, Earpiece,
/// AirPods or Bluetooth headset right from the voice panel.
struct AudioRouteRow: View {
    @State private var routeName = AudioRouteRow.currentOutputName()

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Audio output")
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.paper.color)
                Text(routeName)
                    .kitFont(Metrics.textXS)
                    .foregroundStyle(Palette.mist.text)
            }
            Spacer()
            AudioRoutePicker()
                .frame(width: 34, height: 34)
                .accessibilityLabel("Choose audio output")
                .accessibilityIdentifier("voice.routePicker")
        }
        .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification)) { _ in
            routeName = Self.currentOutputName()
        }
    }

    private static func currentOutputName() -> String {
        AVAudioSession.sharedInstance().currentRoute.outputs.first?.portName ?? "Speaker"
    }
}

struct AudioRoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView()
        picker.tintColor = UIColor(Palette.paper.color)
        picker.activeTintColor = UIColor(Palette.goldLight.color)
        picker.prioritizesVideoDevices = false
        return picker
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}

/// The input meter: twelve lamps on a scale of decibels, as the site's panel draws them.
struct LevelMeter: View {
    let lit: Int

    var body: some View {
        HStack(spacing: 8) {
            Text("Input").kitFont(Metrics.textS).foregroundStyle(Palette.paper.color)
            HStack(spacing: 2) {
                ForEach(0 ..< VoiceWords.levelSegments, id: \.self) { i in
                    RoundedRectangle(cornerRadius: 1).fill(Self.colour(i, lit: lit).color).frame(width: 10, height: 8)
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Microphone level")
        .accessibilityValue("\(lit) of \(VoiceWords.levelSegments)")
        .accessibilityIdentifier("voice.level")
    }

    static func colour(_ i: Int, lit: Int) -> RGB {
        let segments = VoiceWords.levelSegments
        guard i < lit else { return Palette.deepSlate }
        return i >= segments - 2 ? Palette.redLight : i >= segments - 4 ? Palette.warn : Palette.greenLight
    }
}

/// One person in voice: their state, their mute and their volume, which only this phone hears.
struct PersonRow: View {
    let voice: AppVoice
    let person: SeatVoiceState
    let name: String
    @State private var volume = 1.0

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(name).kitFont(Metrics.textS, weight: .semibold).foregroundStyle(Palette.paper.color)
                Text(VoiceWords.seatState(person.state)).kitFont(Metrics.textXS).foregroundStyle(Palette.mist.text)
                Spacer()
                Button(person.mutedByMe ? "Unmute" : "Mute") { voice.send(.toggleMute(ref: person.ref)) }
                    .buttonStyle(.kit(person.mutedByMe ? .red : .slate, small: true))
                    .accessibilityLabel(person.mutedByMe ? "Unmute \(name)" : "Mute \(name)")
                    .accessibilityIdentifier("voice.person.\(person.seat).mute")
            }
            // Every change goes to the page, as the site's slider sends each input: a drag
            // ends with no editing callback when VoiceOver or a UI test adjusts it.
            Slider(value: $volume, in: 0...2)
                .onChange(of: volume) { _, value in
                    if value != person.volume { voice.send(.setVolume(ref: person.ref, volume: value)) }
                }
                .disabled(person.mutedByMe)
            .accessibilityLabel("\(name)'s volume")
            .accessibilityIdentifier("voice.person.\(person.seat).volume")
        }
        .onAppear { volume = person.volume }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("voice.person.\(person.seat)")
    }

}

/// Buttons that wrap onto the next line when the row is full.
struct FlowRow: Layout {
    var spacing = 8.0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = rows(subviews, width: proposal.width ?? .infinity)
        let height = rows.reduce(0) { $0 + $1.height } + spacing * Double(max(0, rows.count - 1))
        return CGSize(width: proposal.width ?? rows.map(\.width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(subviews, width: bounds.width) {
            var x = bounds.minX
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row { var items: [Int] = []; var width = 0.0; var height = 0.0 }

    private func rows(_ subviews: Subviews, width: Double) -> [Row] {
        var rows: [Row] = [Row()]
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            if !rows[rows.count - 1].items.isEmpty, rows[rows.count - 1].width + spacing + size.width > width {
                rows.append(Row())
            }
            var row = rows[rows.count - 1]
            row.width += (row.items.isEmpty ? 0 : spacing) + size.width
            row.height = max(row.height, size.height)
            row.items.append(index)
            rows[rows.count - 1] = row
        }
        return rows
    }
}

/// Each seat's voice, for the pods: whoever is in voice, and a ring while they speak.
struct SeatVoices: EnvironmentKey {
    static let defaultValue: [Int: SeatVoiceState] = [:]
}

extension EnvironmentValues {
    var seatVoices: [Int: SeatVoiceState] {
        get { self[SeatVoices.self] }
        set { self[SeatVoices.self] = newValue }
    }
}

/// A seat's voice mark: a glyph in its corner and a gold ring while they speak. An
/// overlay, so the pod keeps its size.
struct SeatVoiceMark: ViewModifier {
    let seat: Int
    let corner: Double
    @Environment(\.seatVoices) private var voices

    func body(content: Content) -> some View {
        let voice = voices[seat]
        content
            .overlay {
                if voice?.speaking == true {
                    RoundedRectangle(cornerRadius: corner).strokeBorder(Palette.goldLight.color, lineWidth: 2)
                        .accessibilityHidden(true)
                }
            }
            .overlay(alignment: .topLeading) {
                if let voice, let glyph = Self.glyph(voice) {
                    ArtView(named: glyph).frame(width: 14, height: 14).offset(x: -4, y: -4)
                        .accessibilityLabel(
                            VoiceWords.seatText(state: voice.state, speaking: voice.speaking, mutedByMe: voice.mutedByMe))
                        .accessibilityIdentifier("voice.seat.\(seat)")
                }
            }
    }

    static func glyph(_ voice: SeatVoiceState) -> String? {
        switch voice.state {
        case "talking": voice.mutedByMe ? "voice-mic-muted" : "voice-mic"
        case "muted": "voice-mic-muted"
        case "deafened": "voice-phones-muted"
        case "listening": "voice-phones"
        default: nil
        }
    }
}

extension View {
    func seatVoice(_ seat: Int, corner: Double = 8) -> some View {
        modifier(SeatVoiceMark(seat: seat, corner: corner))
    }
}
