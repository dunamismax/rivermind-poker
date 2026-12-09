import RiverMindKit
import SwiftUI

/// A finished hand to step through (the site's `HandReplay.svelte`, P6.1, upgraded in P15.1):
/// starting & live stacks, live SPR per street, street jump buttons, Next decision jump,
/// Play/Pause auto-stepper, and a clickable full-hand Coach verdict overview strip.
/// It opens on the result, so the hand reads as it ended. The steps are `Replay.steps`, held
/// to the page's by the display fixture; they hold only the cards the guest may see.
struct HandReplayView: View {
    let detail: HandDetail
    @Environment(\.cardBack) private var cardBack
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(Preferences.self) private var preferences
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?
    /// On a screen of its own: larger cards.
    var roomy = false
    /// Optional client for on-demand "What would Hard do?" coaching (P8.6, P10.6, P15.1).
    var client: APIClient?
    /// Whether the server currently serves `RiverMind Lifelike` for heads-up replay setup.
    var lifelikeAvailable = false
    /// Optional seat-index → public ref mapping from a live table view (P14.2).
    var seatRefs: [Int: String] = [:]
    /// Optional handler for "Play it again from here" (heads-up decisions), with optional bot kind.
    var onReplay: ((Int, String?) async -> Void)?

    @State private var chosen: (hand: String, index: Int)?
    @State private var playing = false
    @State private var playingHandID: String?
    @State private var coachCache: (hand: String, data: DeepHandCoachResponse)?
    @State private var coachOpenHand: String?
    @State private var coachLoading = false
    @State private var solvingActionIndex: Int?
    @State private var coachError: String?
    @State private var replaying = false

    private var steps: [ReplayStep] { Replay.steps(detail) }
    private var startingStacks: [Int: Int] { HandStudio.parseStartingStacks(detail) }
    private var viewerSeat: Int? { detail.seats.first(where: { $0.you })?.seat }

    private var index: Int {
        let last = max(0, steps.count - 1)
        guard let chosen, chosen.hand == detail.hand.handID else { return last }
        return min(chosen.index, last)
    }

    private func viewerActionIndex(in steps: [ReplayStep], at stepIndex: Int) -> Int? {
        guard stepIndex < steps.count, steps[stepIndex].kind == .action else { return nil }
        guard let viewerSeat, steps[stepIndex].acting == viewerSeat else { return nil }
        var count = 0
        for i in 0..<stepIndex where steps[i].kind == .action { count += 1 }
        return count
    }

    var body: some View {
        let steps = steps
        if steps.isEmpty {
            Text("This hand has nothing to step through.").foregroundStyle(Palette.mist.text)
        } else {
            let step = steps[index]
            let stacks = startingStacks
            let spr = HandStudio.stepSpr(step: step, startingStacks: stacks)
            let jumps = HandStudio.streetJumpTargets(steps)
            let activeStage = HandStudio.activeJumpStage(step)
            let nextDecision = HandStudio.nextDecisionStep(steps, currentIndex: index, viewerSeat: viewerSeat)
            let cachedCoach = coachCache?.hand == detail.hand.handID ? coachCache?.data : nil
            let overview = cachedCoach.map { HandStudio.coachOverviewItems(steps, decisions: $0.decisions.map(\.base)) } ?? []

            VStack(alignment: .leading, spacing: 10) {
                controls(count: steps.count)
                transportRow(steps: steps, nextDecision: nextDecision)
                streetJumpRow(jumps: jumps, activeStage: activeStage, count: steps.count)
                if !overview.isEmpty {
                    coachOverviewStrip(overview, count: steps.count)
                }
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text("\(Replay.stage(step)) · step \(index + 1) of \(steps.count)")
                        .foregroundStyle(Palette.paperShade.text)
                        .accessibilityIdentifier("replay.stage")
                    Spacer()
                    if let spr {
                        Text("SPR \(spr.label)")
                            .foregroundStyle(Palette.blueLight.color)
                            .accessibilityIdentifier("replay.spr")
                    }
                    Text("Pot \(ChipFormat.amount(step.pot, bigBlind: detail.hand.bigBlind, inBB: preferences.displayInBB))")
                        .foregroundStyle(Palette.goldLight.color)
                        .accessibilityIdentifier("replay.pot")
                }
                .font(.system(size: Metrics.textS))
                // Room for three lines, so a short step and a long one leave the board where it is.
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(step.lines.enumerated()), id: \.offset) { _, line in
                        Text(line)
                    }
                }
                .font(.system(size: Metrics.textS))
                .foregroundStyle(Palette.paper.color)
                .frame(maxWidth: .infinity, minHeight: 58, alignment: .topLeading)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("replay.lines")
                board(step)
                VStack(spacing: 2) {
                    ForEach(step.seats, id: \.seat) { seat in
                        seatRow(
                            seat, acting: step.acting == seat.seat,
                            startStack: stacks[seat.seat],
                            liveStack: HandStudio.liveSeatStack(step: step, seat: seat.seat, startingStacks: stacks)
                        )
                    }
                }
                if let actionIndex = viewerActionIndex(in: steps, at: index), client != nil || onReplay != nil {
                    coachSection(actionIndex: actionIndex)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("replay")
            .task(id: detail.hand.handID) {
                stopPlay()
                guard let client,
                      coachCache?.hand != detail.hand.handID,
                      !HandStudio.heroDecisionSteps(Replay.steps(detail), viewerSeat: viewerSeat).isEmpty
                else { return }
                // Non-blocking background overview fetch (P15.1, P15.3); errors surface only on explicit tap.
                if let data = try? await client.handCoachDeep(detail.hand.handID),
                   !Task.isCancelled
                {
                    coachCache = (detail.hand.handID, data)
                }
            }
            .task(id: playTaskID) {
                guard playing, playingHandID == detail.hand.handID else { return }
                let delayMs: UInt64 = (reduceMotion || preferences.speed == .off) ? 1600 : 1000
                let last = max(0, Replay.steps(detail).count - 1)
                while !Task.isCancelled && playing && playingHandID == detail.hand.handID {
                    try? await Task.sleep(for: .milliseconds(delayMs))
                    guard !Task.isCancelled, playing, playingHandID == detail.hand.handID else { return }
                    let current = index
                    if current >= last {
                        stopPlay()
                        return
                    }
                    chosen = (detail.hand.handID, min(last, current + 1))
                }
            }
        }
    }

    private var playTaskID: String {
        "\(detail.hand.handID):\(playing):\(playingHandID ?? "")"
    }

    private func stopPlay() {
        playing = false
        playingHandID = nil
    }

    private func togglePlay(count: Int) {
        if playing {
            stopPlay()
            return
        }
        guard count > 1 else { return }
        if index >= count - 1 {
            chosen = (detail.hand.handID, 0)
        }
        playingHandID = detail.hand.handID
        playing = true
    }

    private func transportRow(steps: [ReplayStep], nextDecision: Int?) -> some View {
        HStack(spacing: 6) {
            Button {
                togglePlay(count: steps.count)
            } label: {
                Label(playing ? "Pause" : "Play", systemImage: playing ? "pause.fill" : "play.fill")
            }
            .buttonStyle(.kit(chosen: playing, small: true, wide: true))
            .disabled(steps.count <= 1)
            .accessibilityIdentifier("replay.play")

            Button {
                if let nextDecision {
                    stopPlay()
                    go(nextDecision, count: steps.count)
                }
            } label: {
                Label("Next decision", systemImage: "forward.end.alt")
            }
            .buttonStyle(.kit(small: true, wide: true))
            .disabled(nextDecision == nil)
            .accessibilityIdentifier("replay.nextDecision")
        }
    }

    private func streetJumpRow(
        jumps: [HandStudio.StreetJumpTarget],
        activeStage: HandStudio.JumpStageId?,
        count: Int
    ) -> some View {
        HStack(spacing: 4) {
            ForEach(jumps) { target in
                let isCurrent = activeStage == target.id
                Button(target.label) {
                    if let stepIndex = target.stepIndex {
                        stopPlay()
                        go(stepIndex, count: count)
                    }
                }
                .buttonStyle(.kit(chosen: isCurrent, small: true, wide: true))
                // “Showdown” is twice the others' length: in a fifth of the row its label
                // shrank beside theirs. It takes its own width and the four share the rest.
                .fixedSize(horizontal: target.id == .showdown, vertical: false)
                .layoutPriority(target.id == .showdown ? 1 : 0)
                .disabled(target.stepIndex == nil)
                .accessibilityIdentifier("replay.jump.\(target.id.rawValue)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Jump to street")
    }

    private func coachOverviewStrip(_ items: [HandStudio.CoachOverviewItem], count: Int) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                Text("Coach")
                    .font(.system(size: Metrics.textXS, weight: .semibold))
                    .foregroundStyle(Palette.paperShade.text)
                ForEach(items) { item in
                    let active = index == item.stepIndex
                    Button {
                        stopPlay()
                        go(item.stepIndex, count: count)
                        coachOpenHand = detail.hand.handID
                    } label: {
                        HStack(spacing: 4) {
                            Circle()
                                .fill(ratingColour(item.rating))
                                .frame(width: 7, height: 7)
                            Text("\(item.streetLabel) · \(item.ratingLabel)")
                                .font(.system(size: Metrics.textXS, weight: .semibold))
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(
                            active ? Palette.deepSlate.color : Palette.ink.color.opacity(0.6),
                            in: .capsule)
                        .overlay(
                            Capsule().strokeBorder(
                                active ? Palette.gold.color : ratingColour(item.rating).opacity(0.6),
                                lineWidth: active ? 1.5 : 1))
                        .foregroundStyle(Palette.paper.color)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(item.streetLabel), \(item.actionLabel), \(item.ratingLabel)")
                    .accessibilityIdentifier("replay.coachPill.\(item.actionIndex)")
                }
            }
            .padding(.vertical, 2)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("replay.coachOverview")
    }

    private func ratingColour(_ rating: CoachRating) -> Color {
        switch rating {
        case .solid: Palette.greenLight.color
        case .mixed: Palette.amber.color
        case .unusual: Palette.redLight.color
        default: Palette.mist.color
        }
    }

    @ViewBuilder private func coachSection(actionIndex: Int) -> some View {
        let cached = coachCache?.hand == detail.hand.handID ? coachCache?.data : nil
        let advice = cached?.decisions.first { $0.actionIndex == actionIndex }
        let showingCard = coachOpenHand == detail.hand.handID
        let canReplay = (2...9).contains(detail.seats.count)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                if let client, !showingCard {
                    Button(coachLoading ? "Checking…" : "What would Hard do?") {
                        if let advice {
                            coachOpenHand = detail.hand.handID
                            if advice.street != .preFlop && advice.solver == nil && advice.solverNote == nil {
                                Task { await solveAction(actionIndex, using: client) }
                            }
                        } else {
                            Task { await loadCoach(actionIndex: actionIndex, using: client) }
                        }
                    }
                    .buttonStyle(.kit(.blue, small: true))
                    .disabled(coachLoading)
                    .accessibilityIdentifier("replay.coachAsk")
                }
                if canReplay, let onReplay {
                    Button(replaying ? "Setting up…" : CoachWords.replayButton) {
                        Task {
                            replaying = true
                            defer { replaying = false }
                            await onReplay(actionIndex, nil)
                        }
                    }
                    .buttonStyle(.kit(.amber, small: true))
                    .disabled(replaying)
                    .accessibilityIdentifier("replay.playAgain")
                    if lifelikeAvailable {
                        Button(replaying ? "Setting up…" : CoachWords.replayLifelikeButton) {
                            Task {
                                replaying = true
                                defer { replaying = false }
                                await onReplay(actionIndex, "lifelike")
                            }
                        }
                        .buttonStyle(.kit(small: true))
                        .disabled(replaying)
                        .accessibilityIdentifier("replay.playAgainLifelike")
                    }
                }
            }
            if let coachError {
                Text(coachError)
                    .kitFont(Metrics.textS)
                    .foregroundStyle(Palette.redLight.color)
            }
            if showingCard, let advice {
                CoachCardView(
                    advice: advice,
                    server: client?.server ?? .live,
                    solvingExact: solvingActionIndex == actionIndex,
                    onExactSolve: client.map { c in
                        { await solveAction(actionIndex, using: c) }
                    }
                )
            }
        }
        .padding(.top, 6)
    }

    private func loadCoach(actionIndex: Int, using client: APIClient) async {
        coachLoading = true
        coachError = nil
        defer { coachLoading = false }
        do {
            let data = try await client.handCoachDeep(detail.hand.handID)
            coachCache = (detail.hand.handID, data)
            coachOpenHand = detail.hand.handID
            if let hit = data.decisions.first(where: { $0.actionIndex == actionIndex }),
               hit.street != .preFlop, hit.solver == nil, hit.solverNote == nil
            {
                await solveAction(actionIndex, using: client)
            }
        } catch {
            coachError = error.localizedDescription
        }
    }

    private func solveAction(_ actionIndex: Int, using client: APIClient) async {
        solvingActionIndex = actionIndex
        coachError = nil
        defer { solvingActionIndex = nil }
        do {
            let solved = try await client.handCoachSolve(detail.hand.handID, actionIndex: actionIndex, solve: true)
            if let updated = solved.decisions.first(where: { $0.actionIndex == actionIndex }) {
                if var existing = coachCache, existing.hand == detail.hand.handID {
                    if let pos = existing.data.decisions.firstIndex(where: { $0.actionIndex == actionIndex }) {
                        existing.data.decisions[pos] = updated
                    } else {
                        existing.data.decisions.append(updated)
                    }
                    coachCache = existing
                } else {
                    coachCache = (detail.hand.handID, solved)
                }
            }
        } catch {
            coachError = error.localizedDescription
        }
    }

    private func go(_ to: Int, count: Int) {
        chosen = (detail.hand.handID, max(0, min(count - 1, to)))
    }

    private func controls(count: Int) -> some View {
        let last = count - 1
        return HStack(spacing: 6) {
            // A hardware keyboard has the site's keys (`stepForKey`, P5D.12): Home, the
            // arrows and End, as each button's shortcut.
            control("First", "first", .home, disabled: index == 0) {
                stopPlay()
                go(0, count: count)
            }
            control("Back", "back", .leftArrow, disabled: index == 0) {
                stopPlay()
                go(index - 1, count: count)
            }
            control("Next", "next", .rightArrow, disabled: index == last) {
                stopPlay()
                go(index + 1, count: count)
            }
            control("Last", "last", .end, disabled: index == last) {
                stopPlay()
                go(last, count: count)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Steps of the hand")
    }

    private func control(
        _ title: String, _ name: String, _ key: KeyEquivalent, disabled: Bool, perform: @escaping () -> Void
    ) -> some View {
        Button(title, action: perform)
            .buttonStyle(.kit(small: true, wide: true))
            .keyboardShortcut(key, modifiers: [])
            .disabled(disabled)
            .accessibilityIdentifier("replay.\(name)")
    }

    private var cardK: Double { roomy ? 0.62 : 0.5 }

    private func board(_ step: ReplayStep) -> some View {
        HStack(spacing: 4) {
            ForEach(0..<5, id: \.self) { place in
                if place < step.board.count {
                    CardView(step.board[place], k: cardK)
                } else {
                    CardView(.slot, k: cardK)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Board")
        .accessibilityIdentifier("replay.board")
    }

    private func seatRow(_ seat: ReplaySeat, acting: Bool, startStack: Int?, liveStack: Int?) -> some View {
        let bb = detail.hand.bigBlind
        let inBB = preferences.displayInBB
        let seatNote = (seat.kind == .human && !seat.you)
            ? notes?.note(forRef: seatRefs[seat.seat], name: seat.name)
            : nil
        return HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    if acting { Text("→").foregroundStyle(Palette.goldLight.color).accessibilityHidden(true) }
                    if let tag = seatNote?.tag {
                        Circle()
                            .fill(tag.color.color)
                            .frame(width: 8, height: 8)
                            .overlay(Circle().strokeBorder(Palette.ink.color, lineWidth: 0.75))
                            .accessibilityLabel("Tagged \(tag.label)")
                    } else if seatNote != nil {
                        Image(systemName: "note.text")
                            .font(.system(size: 10))
                            .foregroundStyle(Palette.haze.text)
                            .accessibilityLabel("Has private note")
                    }
                    Text(seat.name)
                        .foregroundStyle(seat.you ? Palette.goldLight.color : Palette.paper.color)
                        .lineLimit(1)
                        .opacity(seat.folded ? 0.55 : 1)
                }
                if let liveStack {
                    let liveText = ChipFormat.amount(liveStack, bigBlind: bb, inBB: inBB)
                    let startText = startStack.map { ChipFormat.amount($0, bigBlind: bb, inBB: inBB) }
                    Text(startText != nil && startStack != liveStack ? "\(liveText) (start \(startText!))" : liveText)
                        .font(.system(size: Metrics.textXS).monospacedDigit())
                        .foregroundStyle(Palette.paperShade.text)
                        .lineLimit(1)
                        .accessibilityIdentifier("replay.seatStack.\(seat.seat)")
                }
                HStack(spacing: 4) {
                    if seat.kind == .bot { Tag(text: "Bot", colour: Palette.deepSlate, ink: Palette.violetLight) }
                    if seat.you { Tag(text: "You", colour: Palette.gold, ink: Palette.ink) }
                    if let tag = seatNote?.tag {
                        Tag(text: tag.label, colour: tag.deepColor, ink: tag.ink)
                    }
                    if detail.button == seat.seat { Tag(text: "Button", colour: Palette.deepSlate, ink: Palette.violetLight) }
                    if seat.folded {
                        Tag(text: "Folded", colour: Palette.deepSlate, ink: Palette.paperShade)
                    } else if seat.allIn {
                        Tag(text: "All-in", colour: Palette.deepSlate, ink: Palette.paperShade)
                    } else if seat.mucked {
                        Tag(text: "Mucked", colour: Palette.deepSlate, ink: Palette.paperShade)
                    }
                }
            }
            .font(.system(size: Metrics.textS))
            .frame(maxWidth: .infinity, alignment: .leading)
            hole(seat)
            amount(seat)
                .frame(width: 72, alignment: .trailing)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(acting ? Palette.deepSlate.color : .clear, in: .rect(cornerRadius: 4))
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("replay.seat.\(seat.seat)")
    }

    /// The guest's cards as they held them; anyone else's face down until shown.
    @ViewBuilder private func hole(_ seat: ReplaySeat) -> some View {
        let k = roomy ? 0.42 : 0.36
        if let cards = seat.cards {
            HStack(spacing: -CardView.width * k * 0.5) {
                ForEach(Array(cards.enumerated()), id: \.offset) { CardView($0.element, k: k) }
            }
            .opacity(seat.folded ? 0.55 : 1)
            .accessibilityLabel("Cards")
        } else if !seat.folded {
            HStack(spacing: -CardView.width * k * 0.5) {
                CardView(.back(cardBack), k: k)
                CardView(.back(cardBack), k: k)
            }
            .accessibilityElement()
            .accessibilityLabel("Cards not shown")
        }
    }

    @ViewBuilder private func amount(_ seat: ReplaySeat) -> some View {
        let bb = detail.hand.bigBlind
        let inBB = preferences.displayInBB
        if let net = seat.net {
            Text(ChipFormat.signed(net, bigBlind: bb, inBB: inBB))
                .foregroundStyle(HandTone.colour(net))
                .accessibilityLabel(net > 0 ? "Won \(net)" : net < 0 ? "Lost \(-net)" : "Even")
        } else if seat.bet > 0 {
            HStack(spacing: 4) {
                ArtView(named: "chip-gold").frame(width: 14, height: 14)
                Text(ChipFormat.amount(seat.bet, bigBlind: bb, inBB: inBB)).foregroundStyle(Palette.paper.color)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Bet \(seat.bet)")
        }
    }
}

/// A result's colour: won, lost or even.
enum HandTone {
    static func colour(_ net: Int) -> Color {
        switch HandWords.tone(net) {
        case .won: Palette.greenLight.color
        case .lost: Palette.redLight.color
        case .even: Palette.paperShade.text
        }
    }
}
