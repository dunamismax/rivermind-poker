import RiverMindKit
import SwiftUI

/// The turn's actions (the site's `ActionPanel.svelte`): the size presets, a slider and an
/// exact amount above, and Fold, Call and Raise in a row at the foot. The panel is as tall
/// as the zone it covers whether or not it offers sizing, so the main buttons stand in the
/// same place at every turn.
struct ActionPanelView: View {
    let legal: Legal
    let hand: HandInfo
    let turnSeq: Int
    let disabled: Bool
    var bigBlind: Int = 100
    var myStack: Int = 0
    /// A hardware keyboard's keys (P6.5, P5D.12): F, C, R and 1 to 5, as the page's.
    var keys = false
    let act: (ActionKind, Int?) -> Void

    @State private var sizing = ActionSizing()
    @State private var pendingAllIn: (action: ActionKind, amount: Int?)?
    /// Inside the frame's own six-point border: the rows fill the rest of the zone exactly
    /// (two rows of small buttons, the main row and the gaps between them).
    static let inset = (TableMetrics.zone - 12 - 2 * ButtonPalette.smallHeight - TableMetrics.main - 2 * TableMetrics.gap) / 2
    @FocusState private var typing: Bool
    @Environment(Preferences.self) private var preferences

    /// Quantized slider detent (in ~5% increments across the legal range) for tactile ticks.
    private func sliderTick(_ target: Int) -> Int {
        let span = max(1, legal.maxTo - legal.minTo)
        let bucket = max(1, span / 20)
        return (target - legal.minTo) / bucket
    }

    private func submitAction(_ action: ActionKind, amount: Int?) {
        let isAllInRaise = (action == .bet || action == .raise) && (amount ?? 0) >= legal.maxTo
        let isAllInCall = action == .call && myStack > 0 && legal.call >= myStack
        if preferences.confirmAllIn && (isAllInRaise || isAllInCall) {
            pendingAllIn = (action, amount)
        } else {
            act(action, amount)
        }
    }

    var body: some View {
        let presets = Bet.streetPresets(
            legal, hand: hand, bigBlind: bigBlind,
            preflopBBs: preferences.preflopPresets,
            postflopFractions: preferences.postflopPresets)
        let target = sizing.target(legal)
        let lit = sizing.lit(presets, legal)
        let inBB = preferences.displayInBB
        // No spacing of the stack's own: a spacer is one of its children, and spacing around
        // it made the panel taller than the zone, which moved the main row (P5D.7).
        VStack(spacing: 0) {
            if ActionSizing.hasSizing(legal) {
                VStack(spacing: TableMetrics.gap) {
                    presetsRow(presets: presets, lit: lit, inBB: inBB)
                    sliderRow(target: target, inBB: inBB)
                }
            }
            Spacer(minLength: TableMetrics.gap)
            // Three fixed places, so each button stands in its own at every turn: where the
            // guest may check there is no Fold, and its place stays empty.
            HStack(spacing: TableMetrics.gap) {
                if legal.canFold {
                    Button("Fold") { act(.fold, nil) }
                        .buttonStyle(MainActionStyle(kind: .red))
                        .accessibilityIdentifier("table.fold")
                } else {
                    Color.clear.frame(maxWidth: .infinity)
                }
                Button(Bet.callLabel(legal, bigBlind: bigBlind, inBB: inBB)) {
                    submitAction(legal.canCheck ? .check : .call, amount: nil)
                }
                    .buttonStyle(MainActionStyle(kind: .blue))
                    .accessibilityIdentifier("table.call")
                if ActionSizing.canRaise(legal), let kind = legal.raiseKind {
                    Button(Bet.raiseLabel(legal, target, bigBlind: bigBlind, inBB: inBB)) {
                        typing = false
                        submitAction(kind == .bet ? .bet : .raise, amount: target)
                    }
                    .buttonStyle(MainActionStyle(kind: .amber))
                    .accessibilityIdentifier("table.raise")
                } else {
                    Color.clear.frame(maxWidth: .infinity)
                }
            }
            .frame(height: TableMetrics.main)
        }
        .disabled(disabled)
        .background { if keys && !disabled { shortcuts(presets: presets, target: target) } }
        .padding(Self.inset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .kitFrame(.panel)
        // Exactly the zone's height whatever it offers, so the main row stands at its foot.
        .frame(height: TableMetrics.zone)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Your action")
        .accessibilityIdentifier("table.actions")
        .onAppear { sizing.follow(turnSeq: turnSeq, legal: legal) }
        .onChange(of: turnSeq) { _, seq in
            pendingAllIn = nil
            sizing.follow(turnSeq: seq, legal: legal)
        }
        .confirmationDialog(
            "Go all-in?",
            isPresented: Binding(get: { pendingAllIn != nil }, set: { if !$0 { pendingAllIn = nil } }),
            titleVisibility: .visible
        ) {
            if let pending = pendingAllIn {
                let amt = pending.amount ?? legal.call
                Button(
                    "Confirm all-in (\(ChipFormat.amount(amt, bigBlind: bigBlind, inBB: inBB)))",
                    role: .destructive
                ) {
                    let chosen = pending
                    pendingAllIn = nil
                    act(chosen.action, chosen.amount)
                }
                .accessibilityIdentifier("table.confirmAllIn")
            }
            Button("Cancel", role: .cancel) { pendingAllIn = nil }
        } message: {
            Text("All-in confirmation is on in Settings.")
        }
        .toolbar {
            // The keyboard covers the panel: the amount being typed is shown above it.
            ToolbarItemGroup(placement: .keyboard) {
                Text(Bet.raiseLabel(legal, target, bigBlind: bigBlind, inBB: inBB))
                    .foregroundStyle(Palette.goldLight.color)
                Spacer()
                Button("Done") { typing = false }
            }
        }
    }
}

extension ActionPanelView {
    fileprivate func presetsRow(presets: [BetPreset], lit: String?, inBB: Bool) -> some View {
        HStack(spacing: 4) {
            ForEach(presets, id: \.label) { preset in
                let isSelected = preset.label == lit
                let spoken = "\(preset.label): \(ChipFormat.amount(preset.amount, bigBlind: bigBlind, inBB: inBB))"
                Button(ActionSizing.face(preset.label)) { sizing.pick(preset) }
                    .buttonStyle(.kit(chosen: isSelected, small: true, wide: true))
                    .accessibilityLabel(spoken)
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                    .accessibilityIdentifier("table.preset.\(preset.label)")
            }
        }
        .frame(height: ButtonPalette.smallHeight)
    }

    fileprivate func sliderRow(target: Int, inBB: Bool) -> some View {
        HStack(spacing: 10) {
            Slider(
                value: Binding(
                    get: { Double(target) },
                    set: { sizing.set(Double(Bet.snapToBigBlind($0, legal: legal, bigBlind: bigBlind))) }),
                in: Double(legal.minTo)...Double(legal.maxTo), step: 1
            )
            .sensoryFeedback(.selection, trigger: sliderTick(target)) { old, new in
                preferences.haptics && old != new
            }
            .accessibilityLabel(legal.raiseKind == .bet ? "Bet amount" : "Raise to")
            .accessibilityValue(ChipFormat.amount(target, bigBlind: bigBlind, inBB: inBB))
            .accessibilityIdentifier("table.slider")
            TextField(
                "Amount",
                value: Binding(get: { target }, set: { sizing.set(Double($0)) }),
                format: .number.grouping(.never)
            )
            .keyboardType(.numberPad)
            .multilineTextAlignment(.trailing)
            .textFieldStyle(KitFieldStyle())
            .focused($typing)
            .frame(width: 96)
            .accessibilityLabel(legal.raiseKind == .bet ? "Bet amount in chips" : "Raise to, in chips")
            .accessibilityIdentifier("table.amount")
        }
        // The field is a little taller than the row and draws into the gaps; the
        // row itself keeps its height, so the main row never moves.
        .frame(height: ButtonPalette.smallHeight)
    }

    /// The keys as shortcuts that need no focus, each acting as its button would and only
    /// where that button is offered.
    @ViewBuilder fileprivate func shortcuts(presets: [BetPreset], target: Int) -> some View {
        Group {
            if legal.canFold {
                Button("Fold") { act(.fold, nil) }.keyboardShortcut("f", modifiers: [])
            }
            Button("Check or call") { act(legal.canCheck ? .check : .call, nil) }
                .keyboardShortcut("c", modifiers: [])
            if ActionSizing.canRaise(legal), let kind = legal.raiseKind {
                Button("Bet or raise") { act(kind == .bet ? .bet : .raise, target) }
                    .keyboardShortcut("r", modifiers: [])
            }
            if ActionSizing.hasSizing(legal) {
                ForEach(Array(presets.prefix(5).enumerated()), id: \.offset) { index, preset in
                    Button(preset.label) { sizing.pick(preset) }
                        .keyboardShortcut(KeyEquivalent(Character(String(index + 1))), modifiers: [])
                }
            }
        }
        .opacity(0)
        .accessibilityHidden(true)
    }
}

/// Fold, Call and Raise: tall, with room for a label on two lines, filling their share of
/// the row.
struct MainActionStyle: ButtonStyle {
    let kind: ButtonKind
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        KitButtonFace(
            kind: kind, wide: true,
            state: !isEnabled ? .disabled : configuration.isPressed ? .pressed : .normal
        ) {
            configuration.label
                .lineLimit(2)
                .multilineTextAlignment(.center)
                .frame(maxHeight: .infinity)
        }
    }
}
