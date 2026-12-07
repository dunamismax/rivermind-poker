import RiverMindKit
import SwiftUI

/// The felt and everything on it: the seats around the map (`TableLayout`, ported from
/// layout.ts), their bets, the pot, the board and each pot's winner, with the guest's own
/// seat at the bottom centre and the others clockwise in seat order. A felt taller than wide
/// takes the tall map, as a phone or tablet held upright does on the site; one clearly wider
/// than tall (an iPad or an iPhone held sideways, P5D.12) takes the wide oval.
struct TableArena: View {
    let view: TableView
    let model: TableModel
    let table: TableConnection
    /// A phone held sideways (P5D.12): its felt is barely wider than tall, but only the wide
    /// map fits nine seats in so little height.
    var sideways = false
    /// Live PKO play-chip bounty per seat index (P16.2), rendered strictly as an overlay.
    var seatBounties: [Int: Int] = [:]
    let onSelect: (Int) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(Preferences.self) private var preferences
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?

    /// The settings' speed (P6.5) against reduced motion: nil when the table stands still.
    private var motion: Double? { preferences.motion(reduced: reduceMotion) }

    /// What hangs below the felt for the guest's own seat.
    static let hang = 44.0
    /// The map a felt of this size takes: the wide oval once it is clearly wider than tall.
    static func shape(_ stage: CGSize, sideways: Bool = false) -> TableLayout.Shape {
        sideways || stage.width > stage.height * 1.3 ? .wide : .tall
    }

    /// How much larger or smaller than their own size the other seats are drawn: on the wide
    /// map of a small felt (a phone held sideways) they shrink, never below three quarters, to
    /// fit nine; on a tablet's tall felt they grow, up to 1.4 times, so they read at its size.
    static func podScale(_ stage: CGSize, shape: TableLayout.Shape) -> Double {
        guard shape == .wide else { return min(1.4, max(1, min(stage.width / 700, stage.height / 700))) }
        return min(1, max(0.75, min(stage.width / 640, stage.height / 400)))
    }

    /// A length measured from a seat grows and shrinks with the seats; one measured from the
    /// board's cards does not.
    static func length(_ length: TableLayout.Length, shape: TableLayout.Shape, scale: Double) -> Double {
        switch length {
        case .boardBelow, .boardAbove, .points: Self.length(length, shape: shape)
        default: Self.length(length, shape: shape) * scale
        }
    }

    /// Where a spot of the map stands on the felt. The wide map puts seats on the rail itself,
    /// so its spots are inset by half a pod, which keeps every pod on the screen.
    static func point(_ spot: TableLayout.Spot, stage: CGSize, shape: TableLayout.Shape) -> CGPoint {
        guard shape == .wide else {
            return CGPoint(x: spot.left / 100 * stage.width, y: spot.top / 100 * stage.height)
        }
        let scale = podScale(stage, shape: shape)
        // A pod stands 71 points tall with the cards' tag above it.
        let inset = CGSize(width: PodView.size.width * scale / 2 + 2, height: (PodView.size.height + 8) * scale / 2 + 6)
        return CGPoint(
            x: inset.width + spot.left / 100 * (stage.width - 2 * inset.width),
            y: inset.height + spot.top / 100 * (stage.height - 2 * inset.height))
    }

    /// The lengths the page writes as CSS variables: for a phone (`phone:` in NlTable.svelte)
    /// on the tall map, and on the wide one the same rules measured for the app's pods, which
    /// are smaller than the site's wide seats.
    static func length(_ length: TableLayout.Length, shape: TableLayout.Shape = .tall) -> Double {
        if shape == .wide {
            switch length {
            case .seatDrop: return PodView.size.height / 2 + 22
            case .tagLevel: return PodView.size.height / 2 + 10
            case .tagSide: return PodView.size.width / 2 + 34
            case .boardBelow: return CardView.height * 0.7 / 2 + 24
            case .boardAbove: return -(CardView.height * 0.7 / 2 + 24)
            default: break
            }
        }
        return switch length {
        case .podDrop: 56
        case .podLift: -40
        case .seatDrop: 88
        case .tagLevel: 64
        case .tagSide: 92
        case .boardBelow: 86
        case .boardAbove: -82
        case let .points(value): Double(value)
        }
    }

    var body: some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            let stage = CGSize(width: width, height: max(200, geometry.size.height - Self.hang))
            let count = view.settings.seatCount
            let mine = view.you.seat
            let shape = Self.shape(stage, sideways: sideways)
            let spots = TableLayout.places(count, shape)
            let scale = Self.podScale(stage, shape: shape)
            // On the wide map the guest's seat stands between the two lowest seats.
            let mySeat = MySeatView.size(width: shape == .wide ? min(width, 336) : width)
            ZStack(alignment: .topLeading) {
                TableFelt(unit: 1.5)
                    .frame(width: width, height: stage.height)
                let winning = TableFeelDisplay.winningCards(in: view)
                centre(stage: stage, shape: shape, winning: winning)
                ForEach(Array(view.seats.enumerated()), id: \.offset) { seat, info in
                    let place = TableLayout.placeOf(seat, anchor: mine, count: count)
                    if place < spots.count {
                        let spot = spots[place]
                        let point = Self.point(spot, stage: stage, shape: shape)
                        if let info {
                            seatView(
                                info, seat: seat, place: place, spot: spot, at: point, stage: stage, mine: mySeat,
                                shape: shape, scale: scale, winning: winning)
                        } else {
                            // A tournament seats only those who register (P11.6): its empty seats are not for taking.
                            let kind = TableWords.emptySeat(view, seat)
                            EmptySeatView(
                                kind: view.tournament != nil && kind == .open ? .empty : kind, seat: seat,
                                busy: model.busy
                            ) {
                                Task { await model.holdSeat(seat) }
                            }
                            .scaleEffect(scale)
                            .position(point)
                        }
                    }
                }
            }
            .frame(width: width, height: geometry.size.height, alignment: .topLeading)
            // Chips move (P6.5): a bet lands, and at the street's end slides into the pot.
            .animation(motion.map { .easeInOut(duration: 0.36 * $0) }, value: view.seats.map { $0?.bet ?? 0 })
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Table")
    }

    // MARK: The centre

    @ViewBuilder private func centre(stage: CGSize, shape: TableLayout.Shape, winning: Set<Card>) -> some View {
        let hand = view.hand
        let result = hand?.result
        // The wide map leaves the board the felt's middle: narrower than the felt, and on a
        // phone held sideways short enough to clear the seats above and below it.
        let room = shape == .wide ? min(stage.width * 0.52, 400) : stage.width - 28
        // On a tablet's large felt the board grows with the seats (`podScale`).
        let k = min(
            0.95 * max(1, Self.podScale(stage, shape: shape)), room / (5 * CardView.width + 4 * 4),
            shape == .wide ? stage.height * 0.3 / CardView.height : 1)
        VStack(spacing: 6) {
            HStack(spacing: 8) {
                if let hand, result == nil {
                    let bb = view.settings.bigBlind
                    let potText = preferences.displayInBB
                        ? "Pot \(ChipFormat.bb(hand.pot, bigBlind: bb))"
                        : "Pot \(hand.pot)"
                    ArtView(named: "pot").frame(width: 40, height: 22)
                    Text(potText)
                        .contentTransition(motion == nil ? .identity : .numericText(value: Double(hand.pot)))
                        .animation(motion.map { .easeOut(duration: 0.3 * $0) }, value: hand.pot)
                        .font(.system(size: Metrics.textM, weight: .semibold))
                        .foregroundStyle(Palette.goldLight.color)
                        .inkShadow()
                        .accessibilityIdentifier("table.pot")
                }
            }
            .frame(height: 24)
            let secondBoard = hand?.secondBoard ?? []
            let hasSecondBoard = !secondBoard.isEmpty
            let rabbit = hand?.rabbitHunt
            let boardK = hasSecondBoard ? k * 0.78 : k
            VStack(spacing: hasSecondBoard ? 4 : 0) {
                HStack(spacing: 4) {
                    if hasSecondBoard {
                        Text("R1")
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(Palette.goldLight.color)
                    }
                    let dealtCount = hand?.board.count ?? 0
                    ForEach(0..<5, id: \.self) { index in
                        if let card = hand?.board[safe: index] {
                            CardView(card, k: boardK)
                                .winningCard(in: winning, card: card, k: boardK)
                                .transition(motion == nil ? .identity : .scale(scale: 0.8).combined(with: .opacity))
                        } else if let rabbit, index >= dealtCount, index - dealtCount < rabbit.cards.count {
                            let rCard = rabbit.cards[index - dealtCount]
                            CardView(rCard, k: boardK)
                                .opacity(0.82)
                                .overlay {
                                    RoundedRectangle(cornerRadius: 6 * boardK, style: .continuous)
                                        .strokeBorder(Palette.gold.color, style: StrokeStyle(lineWidth: 1.5, dash: [3, 2]))
                                }
                                .transition(motion == nil ? .identity : .scale(scale: 0.8).combined(with: .opacity))
                        } else {
                            CardView(.slot, k: boardK)
                        }
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel(boardLabel)
                .accessibilityIdentifier("table.board")

                if hasSecondBoard {
                    HStack(spacing: 4) {
                        Text("R2")
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(Palette.blueLight.color)
                        ForEach(0..<5, id: \.self) { index in
                            if let card = secondBoard[safe: index] {
                                CardView(card, k: boardK)
                                    .transition(motion == nil ? .identity : .scale(scale: 0.8).combined(with: .opacity))
                            } else {
                                CardView(.slot, k: boardK)
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("Second board: " + secondBoard.map(Wording.cardName).joined(separator: ", "))
                    .accessibilityIdentifier("table.secondBoard")
                }

                if let rabbit, !rabbit.cards.isEmpty {
                    Text("\(HomeGameWords.rabbitHuntLabel(rabbit)): \(rabbit.cards.map(Wording.shortCard).joined(separator: " "))")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.goldLight.color)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(Palette.ink.color.opacity(0.85), in: .capsule)
                        .overlay(Capsule().strokeBorder(Palette.gold.color.opacity(0.5), lineWidth: 0.75))
                        .padding(.top, 2)
                        .accessibilityIdentifier("table.rabbitReveal")
                }
            }
            VStack(spacing: 2) {
                if let result {
                    let lines: [String] = if let runs = result.runs, runs.count >= 2 {
                        HomeGameWords.runItTwiceResultLines(runs, bigBlind: view.settings.bigBlind, inBB: preferences.displayInBB) {
                            TableWords.nameOf(view, $0)
                        }
                    } else {
                        Bet.potLines(result, bigBlind: view.settings.bigBlind, inBB: preferences.displayInBB) {
                            TableWords.nameOf(view, $0)
                        }
                    }
                    ForEach(Array(lines.enumerated()), id: \.offset) {
                        Text($0.element)
                    }
                }
            }
            .font(.system(size: Metrics.textS, weight: .semibold))
            .foregroundStyle(Palette.gold.color)
            .inkShadow()
            .multilineTextAlignment(.center)
            .frame(minHeight: 36, alignment: .top)
            .frame(maxWidth: stage.width - 120)
            .accessibilityElement(children: .ignore)
            // One line per pot, as the page's result reads.
            .accessibilityLabel(
                result.map {
                    Bet.potLines($0, bigBlind: view.settings.bigBlind, inBB: preferences.displayInBB) {
                        TableWords.nameOf(view, $0)
                    }.joined(separator: "\n")
                } ?? "")
            .accessibilityHidden(result == nil)
            .accessibilityIdentifier("table.result")
        }
        .position(x: stage.width / 2, y: stage.height * (shape == .wide ? 0.46 : 0.5))
    }

    private var boardLabel: String {
        let cards = view.hand?.board ?? []
        return cards.isEmpty ? "Board: no cards" : "Board: " + cards.map(Wording.cardName).joined(separator: ", ")
    }

    // MARK: A seat

    @ViewBuilder private func seatView(
        _ info: SeatInfo, seat: Int, place: Int, spot: TableLayout.Spot, at point: CGPoint, stage: CGSize, mine: CGSize,
        shape: TableLayout.Shape, scale: Double, winning: Set<Card>
    ) -> some View {
        let hand = view.hand
        let result = hand?.result
        let turn = TableWords.inHand(view) ? view.turn : nil
        let won = result.flatMap { $0.winnings[safe: seat] } ?? 0
        let relation = Safety.relationText(model.relationOf(info.ref))
        let reaction = table.reactions[seat]?.text
        let actionBadge = table.seatActions[seat]
        let side = TableLayout.sideOf(spot, place: place)
        if place == 0 && seat == view.you.seat {
            let madeHand = TableFeelDisplay.madeHand(hole: info.cards, board: hand?.board, folded: info.folded)
            let timeBank = TableFeelDisplay.timeBankText(view.you.timeBank)
            MySeatView(
                info: info, avatar: preferences.avatarName(for: info), cards: info.cards,
                madeHand: madeHand, timeBank: timeBank, winning: winning, button: hand?.button == seat, turn: turn,
                clockOffset: table.clockOffset, won: won, reaction: reaction, actionBadge: actionBadge, width: mine.width,
                bigBlind: view.settings.bigBlind, displayInBB: preferences.displayInBB,
                bounty: seatBounties[seat]
            )
            .position(x: point.x, y: stage.height + Self.hang - mine.height / 2)
        } else {
            let seatNote = info.kind == .human ? notes?.note(forRef: info.ref) : nil
            PodView(
                info: info, side: side, button: hand?.button == seat, turn: turn, clockOffset: table.clockOffset,
                won: won, reaction: reaction, actionBadge: actionBadge, relation: relation, winning: winning,
                bigBlind: view.settings.bigBlind, displayInBB: preferences.displayInBB,
                noteTag: seatNote?.tag, hasNote: seatNote != nil,
                bounty: seatBounties[seat]
            )
            .seatVoice(seat)
            .scaleEffect(scale)
            .position(point)
            .onTapGesture { if info.kind == .human { onSelect(seat) } }
            .accessibilityAddTraits(info.kind == .human ? .isButton : [])
            .accessibilityAction { if info.kind == .human { onSelect(seat) } }
        }
        if info.bet > 0 && result == nil {
            let bet = TableLayout.betSpot(spot, place: place, shape: shape)
            let at = Self.point(TableLayout.Spot(left: bet.left, top: bet.top), stage: stage, shape: shape)
            let y = at.y + (bet.shift.map { Self.length($0, shape: shape, scale: scale) } ?? 0)
            let x = Self.betLeft(bet, at: at.x, seat: point.x, shape: shape, scale: scale)
            // The guest's bet stands clear of their own cards, which are larger than a pod.
            let top = place == 0 ? min(y, stage.height + Self.hang - mine.height - 16) : y
            // Landing, it pops in; collected, it slides to the pot, where the pot's line stands.
            let pot = CGPoint(x: stage.width / 2, y: stage.height * (shape == .wide ? 0.46 : 0.5) - 70)
            BetChip(amount: info.bet, bigBlind: view.settings.bigBlind, displayInBB: preferences.displayInBB)
                .scaleEffect(scale)
                .position(x: x, y: top)
                .transition(
                    motion == nil
                        ? .identity
                        : .asymmetric(
                            insertion: .scale(scale: 0.6).combined(with: .opacity),
                            removal: .offset(x: pot.x - x, y: pot.y - top).combined(with: .opacity)))
                .accessibilityIdentifier("table.bet.\(seat)")
        }
    }
}

extension TableArena {
    /// A bet's left edge as layout.ts writes it: kept clear of its seat's side, or moved
    /// `aside` of a top-rail seat's tags.
    static func betLeft(
        _ bet: TableLayout.BetSpot, at x: Double, seat: Double, shape: TableLayout.Shape, scale: Double
    ) -> Double {
        let clear = (PodView.size.width / 2 + 34) * scale
        switch bet.beside {
        case .right?: return max(x, seat + clear)
        case .left?: return min(x, seat - clear)
        default: return x + (bet.aside.map { length($0, shape: shape, scale: scale) } ?? 0)
        }
    }
}

/// A bet in front of a seat: its chip and amount.
struct BetChip: View {
    let amount: Int
    let bigBlind: Int
    var displayInBB = false

    private var label: String {
        displayInBB ? "Bet \(ChipFormat.bb(amount, bigBlind: bigBlind))" : "Bet \(amount)"
    }

    var body: some View {
        HStack(spacing: 3) {
            ArtView(named: Faces.chip(amount, bigBlind: bigBlind)).frame(width: 14, height: 14)
            Text(label)
                .font(.system(size: Metrics.textXS, weight: .semibold))
                .foregroundStyle(Palette.paper.color)
                .monospacedDigit()
        }
        .padding(.leading, 3)
        .padding(.trailing, 6)
        .padding(.vertical, 1)
        .background(Palette.ink.color.opacity(0.94), in: .capsule)
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
    }
}

/// A place nobody sits in: a dashed outline, held for someone, or a button to take it.
struct EmptySeatView: View {
    let kind: TableWords.EmptySeat
    let seat: Int
    let busy: Bool
    let take: () -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Metrics.radiusM)
        let colour: RGB =
            switch kind {
            case .open: Palette.gold
            case .mine, .held: Palette.amberDark
            case .empty: Palette.feltLight
            }
        let label = Text(kind.text)
            .font(.system(size: Metrics.textXS, weight: kind == .open ? .semibold : .regular))
            .foregroundStyle(kind == .open ? Palette.goldLight.color : kind == .empty ? Palette.haze.text : Palette.amber.color)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(Palette.ink.color.opacity(kind == .open ? 0.6 : 0.35), in: shape)
            .overlay(shape.strokeBorder(colour.color, style: StrokeStyle(lineWidth: 1.5, dash: [4, 3])))
        if kind == .open {
            Button(action: take) { label }
                .buttonStyle(.plain)
                .disabled(busy)
                .accessibilityLabel("Sit here, seat \(seat + 1)")
                .accessibilityIdentifier("table.sitHere.\(seat)")
        } else {
            label
                .accessibilityLabel("Seat \(seat + 1): \(kind.text)")
                .accessibilityIdentifier("table.seat.\(seat)")
        }
    }
}

// MARK: - Seats

/// The words a seat says for VoiceOver: its name, the stack and how it stands.
func seatLabel(_ info: SeatInfo, me: Bool) -> String {
    var words = [Faces.label(info, me: me), "\(ConfigResponse.chips(info.stack)) chips"]
    let status = Faces.status(info)
    if !status.isEmpty { words.append(status) }
    return words.joined(separator: ", ")
}

/// The turn's clock: a bar that shortens, gold, then red once the time bank runs.
struct TurnClock: View {
    let turn: Turn
    let clockOffset: Double
    let width: Double
    var showsSeconds = false

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { context in
            let left = TableLayout.clockLeft(turn, now: context.date.timeIntervalSince1970 - clockOffset)
            HStack(spacing: 4) {
                Capsule()
                    .fill(Palette.ink.color.opacity(0.6))
                    .frame(width: width, height: 4)
                    .overlay(alignment: .leading) {
                        Capsule()
                            .fill(left.bank ? Palette.red.color : Palette.greenLight.color)
                            .frame(width: max(4, width * left.fraction), height: 4)
                    }
                if showsSeconds {
                    Text(left.bank ? "bank \(left.seconds)s" : "\(left.seconds)s")
                        .font(.system(size: Metrics.textXS).monospacedDigit())
                        .foregroundStyle(left.bank ? Palette.redLight.color : Palette.greenLight.color)
                }
            }
            .accessibilityElement()
            .accessibilityLabel(left.bank ? "Time bank, \(left.seconds) seconds" : "\(left.seconds) seconds")
        }
    }
}

/// Subtle showdown winning-card highlight (P13.2): uses only an overlay stroke and gentle
/// dimming of non-winning cards so no card box ever shifts.
private struct WinningCardModifier: ViewModifier {
    let winning: Set<Card>
    let card: Card
    let k: Double

    func body(content: Content) -> some View {
        let active = !winning.isEmpty
        let isWinner = winning.contains(card)
        content
            .overlay {
                if isWinner {
                    RoundedRectangle(cornerRadius: 6 * k, style: .continuous)
                        .strokeBorder(Palette.goldLight.color, lineWidth: max(1.5, 2.2 * k))
                        .shadow(color: Palette.gold.color.opacity(0.65), radius: 4 * k)
                        .accessibilityHidden(true)
                }
            }
            .opacity(active && !isWinner ? 0.68 : 1)
    }
}

private extension View {
    func winningCard(in winning: Set<Card>, card: Card, k: Double) -> some View {
        modifier(WinningCardModifier(winning: winning, card: card, k: k))
    }
}

/// Brief transient seat action pill (`Check`, `Call`, `Bet`, `Raise`, `Fold`, `All-in`).
struct ActionBadgePill: View {
    let action: ShownAction

    var body: some View {
        Text(action.text)
            .font(.system(size: 10, weight: .bold))
            .foregroundStyle(ink.color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(fill.color, in: .capsule)
            .overlay(Capsule().strokeBorder(ink.color.opacity(0.35), lineWidth: 0.75))
            .fixedSize()
            .accessibilityLabel("Action: \(action.text)")
    }

    private var fill: RGB {
        if action.allIn { return Palette.redDeep }
        switch action.kind {
        case .fold: return Palette.slate
        case .check: return Palette.greenDeep
        case .call: return Palette.blueDeep
        case .bet, .raise: return Palette.amberDeep
        default: return Palette.slate
        }
    }

    private var ink: RGB {
        if action.allIn { return Palette.redLight }
        switch action.kind {
        case .fold: return Palette.mist
        case .check: return Palette.greenLight
        case .call: return Palette.blueLight
        case .bet, .raise: return Palette.goldLight
        default: return Palette.paper
        }
    }
}

/// A reaction showing beside a seat for a few seconds.
struct ReactionBubble: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: Metrics.textXS, weight: .semibold))
            .foregroundStyle(Palette.ink.color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Palette.paper.color, in: .capsule)
            .fixedSize()
            .accessibilityLabel("Reaction: \(text)")
    }
}

/// Another player's seat on a phone: a compact pod of a fixed size centred on its place, so
/// nothing that comes and goes in it moves it. The cards they show sit beside it, towards
/// the middle, and a small card-back badge says they hold cards.
struct PodView: View {
    let info: SeatInfo
    let side: TableLayout.Side
    let button: Bool
    let turn: Turn?
    let clockOffset: Double
    let won: Int
    let reaction: String?
    var actionBadge: ShownAction? = nil
    let relation: String
    var winning: Set<Card> = []
    var bigBlind: Int = 100
    var displayInBB = false
    /// Private opponent color tag (P14.2), drawn strictly as overlays so `PodView.size` never shifts.
    var noteTag: PlayerNoteTag? = nil
    /// Whether any private note exists for this seat (P14.2).
    var hasNote = false
    /// Live PKO play-chip bounty (P16.2), drawn strictly as an overlay so `PodView.size` never shifts.
    var bounty: Int? = nil

    /// The pod's outer size; its frame's border takes six points of each side.
    static let size = CGSize(width: 86, height: 64)
    static let inner = CGSize(width: size.width - 12, height: size.height - 12)

    var body: some View {
        let acting = turn?.seat == info.seat
        let dim = info.folded || info.sittingOut
        VStack(spacing: 2) {
            HStack(spacing: 4) {
                ArtView(named: Faces.avatar(info))
                    .frame(width: 20, height: 20)
                    .overlay(alignment: .bottomTrailing) {
                        if let noteTag {
                            Circle()
                                .fill(noteTag.color.color)
                                .frame(width: 7, height: 7)
                                .overlay(Circle().strokeBorder(Palette.ink.color, lineWidth: 1))
                                .offset(x: 2, y: 2)
                                .accessibilityHidden(true)
                        } else if hasNote {
                            Circle()
                                .fill(Palette.paper.color)
                                .frame(width: 6, height: 6)
                                .overlay(Circle().strokeBorder(Palette.ink.color, lineWidth: 1))
                                .offset(x: 2, y: 2)
                                .accessibilityHidden(true)
                        }
                    }
                Text(name)
                    .font(.system(size: Metrics.textXS, weight: .semibold))
                    .foregroundStyle(Palette.paper.color)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
            Text(ChipFormat.amount(info.stack, bigBlind: bigBlind, inBB: displayInBB))
                .font(.system(size: Metrics.textXS).monospacedDigit())
                .foregroundStyle(Palette.goldLight.color)
                .lineLimit(1)
                .minimumScaleFactor(0.75)
            HStack(spacing: 3) {
                if info.host == true { SmallTag(text: "Host", colour: Palette.amberDeep, ink: Palette.goldLight) }
                if info.kind == .bot { SmallTag(text: "Bot", colour: Palette.violetDeep, ink: Palette.violetLight) }
                let status = Faces.status(info)
                if !status.isEmpty { SmallTag(text: status, colour: Palette.ink, ink: Palette.paperShade) }
                else if info.sitOutNextBB == true { SmallTag(text: "Next BB", colour: Palette.ink, ink: Palette.goldLight) }
                if !relation.isEmpty { SmallTag(text: relation, colour: Palette.redDeep, ink: Palette.redLight) }
            }
            .frame(height: 13)
        }
        .frame(width: Self.inner.width, height: Self.inner.height)
        .kitFrame(acting ? .glow : .panel)
        .overlay {
            if let noteTag {
                RoundedRectangle(cornerRadius: Metrics.radiusS + 2, style: .continuous)
                    .strokeBorder(noteTag.color.color.opacity(acting ? 0.65 : 0.9), lineWidth: 1.5)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .opacity(dim ? 0.6 : 1)
        .overlay(alignment: .bottom) {
            if let turn, acting {
                TurnClock(turn: turn, clockOffset: clockOffset, width: Self.size.width - 16).offset(y: 6)
            }
        }
        .overlay(alignment: badgeCorner) {
            if info.hasCards && info.cards == nil && !info.folded {
                ArtView(named: "mini-cards").frame(width: 18, height: 14).offset(x: badgeX, y: -6)
            }
        }
        .overlay(alignment: buttonCorner) {
            if button { ArtView(named: "dealer").frame(width: 16, height: 16).offset(x: buttonX, y: buttonY) }
        }
        .overlay(alignment: bountyCorner) {
            if let bounty, bounty > 0 {
                BountyBadgePill(chips: bounty)
                    .offset(x: bountyCorner == .bottomLeading ? -4 : 4, y: 7)
                    .allowsHitTesting(false)
                    .accessibilityIdentifier("table.bounty.\(info.seat)")
            }
        }
        .overlay(alignment: shownAlignment) {
            if let cards = info.cards, !cards.isEmpty {
                HStack(spacing: -8) {
                    ForEach(Array(cards.enumerated()), id: \.offset) {
                        CardView($0.element, k: 0.42)
                            .winningCard(in: winning, card: $0.element, k: 0.42)
                    }
                }
                .offset(shownOffset)
            }
        }
        .overlay(alignment: .top) {
            VStack(spacing: 2) {
                if let reaction { ReactionBubble(text: reaction) }
                if let actionBadge, won == 0 {
                    ActionBadgePill(action: actionBadge)
                        .transition(.opacity)
                        .accessibilityIdentifier("table.action.\(info.seat)")
                }
                if won > 0 {
                    Text(ChipFormat.signed(won, bigBlind: bigBlind, inBB: displayInBB))
                        .font(.system(size: Metrics.textS, weight: .bold))
                        .foregroundStyle(Palette.goldLight.color)
                        .inkShadow()
                        .fixedSize()
                }
            }
            .offset(y: -16)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(seatLabel(info, me: false) + noteWords + bountyWords + shownWords + (won > 0 ? ", wins \(won)" : ""))
        .accessibilityIdentifier("table.seat.\(info.seat)")
    }

    private var bountyCorner: Alignment {
        side == .lowRight ? .bottomLeading : .bottomTrailing
    }

    private var bountyWords: String {
        guard let bounty, bounty > 0 else { return "" }
        return ", bounty \(ConfigResponse.chips(bounty)) play chips"
    }

    private var noteWords: String {
        if let noteTag { return ", tagged \(noteTag.label)" }
        return hasNote ? ", has note" : ""
    }

    /// The cards they show, in words.
    private var shownWords: String {
        guard let cards = info.cards, !cards.isEmpty else { return "" }
        return ", shows " + cards.map(Wording.cardName).joined(separator: " and ")
    }

    /// A bot's pod shows the part of its name that tells it from the others (D-7: the tag
    /// says it is a bot); a person's shows their whole handle.
    private var name: String {
        info.kind == .bot ? Faces.podName(info.name).filter(\.pod).map(\.text).joined() : info.name
    }

    private var badgeCorner: Alignment {
        switch side {
        case .right, .lowLeft: .topLeading
        default: .topTrailing
        }
    }

    private var badgeX: Double { badgeCorner == .topLeading ? -8 : 8 }

    private var buttonCorner: Alignment {
        switch side {
        case .right: .topTrailing
        case .lowLeft: .bottomLeading
        case .lowRight: .bottomTrailing
        default: .topLeading
        }
    }

    private var buttonX: Double { buttonCorner == .topTrailing || buttonCorner == .bottomTrailing ? 6 : -6 }
    private var buttonY: Double { buttonCorner == .bottomLeading || buttonCorner == .bottomTrailing ? 6 : -8 }

    private var shownAlignment: Alignment {
        switch side {
        case .left: .trailing
        case .right: .leading
        case .top: .bottom
        default: .top
        }
    }

    private var shownOffset: CGSize {
        switch side {
        case .left: CGSize(width: 50, height: 0)
        case .right: CGSize(width: -50, height: 0)
        case .top: CGSize(width: 0, height: 44)
        default: CGSize(width: 0, height: -36)
        }
    }
}

struct SmallTag: View {
    let text: String
    let colour: RGB
    let ink: RGB

    var body: some View {
        Text(text)
            .font(.system(size: 9, weight: .semibold))
            .lineLimit(1)
            .padding(.horizontal, 3)
            .background(colour.color, in: .rect(cornerRadius: 3))
            .foregroundStyle(ink.color)
    }
}

/// Compact play-chip PKO bounty badge overlaid on a seat pod or player plate (P16.2, D-1).
/// Always drawn inside an `.overlay` so `PodView.size` and `MySeatView.size` never change.
struct BountyBadgePill: View {
    let chips: Int

    var body: some View {
        HStack(spacing: 2) {
            Image(systemName: "scope")
                .font(.system(size: 8, weight: .bold))
            Text(TournamentProWords.bountyBadge(chips))
                .font(.system(size: 9, weight: .bold).monospacedDigit())
                .lineLimit(1)
        }
        .foregroundStyle(Palette.goldLight.color)
        .padding(.horizontal, 5)
        .padding(.vertical, 1.5)
        .background(Palette.amberDeep.color.opacity(0.95), in: .capsule)
        .overlay(Capsule().strokeBorder(Palette.gold.color.opacity(0.8), lineWidth: 0.75))
        .fixedSize()
        .accessibilityLabel("Bounty \(ConfigResponse.chips(chips)) play chips")
    }
}

/// The guest's own seat at the bottom centre: their cards, larger than a pod, over a plate
/// with their name and stack, and the turn's clock hanging under it.
struct MySeatView: View {
    let info: SeatInfo
    let avatar: String
    let cards: [Card]?
    let madeHand: String?
    let timeBank: String?
    let winning: Set<Card>
    let button: Bool
    let turn: Turn?
    let clockOffset: Double
    let won: Int
    let reaction: String?
    var actionBadge: ShownAction? = nil
    let width: Double
    var bigBlind: Int = 100
    var displayInBB = false
    /// Live PKO play-chip bounty (P16.2), drawn strictly as an overlay so `MySeatView.size` never shifts.
    var bounty: Int? = nil

    static let cardK = 0.8
    /// The plate's outer height; its frame's border takes six points of each side.
    static let plate = 48.0
    /// How far the cards sink behind the plate.
    static let tuck = CardView.height * cardK * 0.22
    /// Room under the plate for the turn's clock.
    static let clockRoom = 18.0

    static func size(width: Double) -> CGSize {
        CGSize(width: min(220, width * 0.75 - 92), height: CardView.height * cardK - tuck + plate + clockRoom)
    }

    var body: some View {
        let acting = turn?.seat == info.seat
        VStack(spacing: -Self.tuck) {
            HStack(spacing: -CardView.width * Self.cardK * 0.35) {
                if let cards, !cards.isEmpty {
                    ForEach(Array(cards.enumerated()), id: \.offset) { index, card in
                        CardView(card, k: Self.cardK)
                            .winningCard(in: winning, card: card, k: Self.cardK)
                            .rotationEffect(.degrees(index == 0 ? -4 : 4), anchor: .bottom)
                    }
                } else {
                    Color.clear.frame(width: CardView.width * Self.cardK, height: CardView.height * Self.cardK)
                }
            }
            .opacity(info.folded ? 0.5 : 1)
            .overlay(alignment: .top) {
                if let madeHand {
                    Text(madeHand)
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Palette.goldLight.color)
                        .lineLimit(1)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(Palette.ink.color.opacity(0.9), in: .capsule)
                        .overlay(Capsule().strokeBorder(Palette.gold.color.opacity(0.45), lineWidth: 0.75))
                        .fixedSize()
                        .offset(y: -18)
                        .allowsHitTesting(false)
                        .accessibilityLabel("Your hand: \(madeHand)")
                        .accessibilityIdentifier("table.madeHand")
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel(cardsLabel)
            .accessibilityIdentifier("table.myCards")
            HStack(spacing: 6) {
                ArtView(named: avatar).frame(width: 24, height: 24)
                VStack(alignment: .leading, spacing: 0) {
                    Text(info.name)
                        .font(.system(size: Metrics.textS, weight: .semibold))
                        .foregroundStyle(Palette.goldLight.color)
                        .lineLimit(1)
                    HStack(spacing: 4) {
                        Text(ChipFormat.amount(info.stack, bigBlind: bigBlind, inBB: displayInBB))
                            .font(.system(size: Metrics.textS).monospacedDigit())
                            .foregroundStyle(Palette.paper.color)
                            .lineLimit(1)
                            .minimumScaleFactor(0.75)
                            .accessibilityIdentifier("table.myStack")
                        let status = Faces.status(info)
                        if !status.isEmpty { SmallTag(text: status, colour: Palette.ink, ink: Palette.paperShade) }
                        else if info.sitOutNextBB == true { SmallTag(text: "Next BB", colour: Palette.ink, ink: Palette.goldLight) }
                        if info.host == true { SmallTag(text: "Host", colour: Palette.amberDeep, ink: Palette.goldLight) }
                    }
                }
                Spacer(minLength: 0)
                if let timeBank {
                    HStack(spacing: 2) {
                        Image(systemName: "clock")
                            .font(.system(size: 8, weight: .semibold))
                        Text(timeBank)
                            .font(.system(size: 9, weight: .semibold).monospacedDigit())
                    }
                    .foregroundStyle(Palette.mist.text)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 2)
                    .background(Palette.ink.color.opacity(0.75), in: .capsule)
                    .fixedSize()
                    .accessibilityLabel("Time bank \(timeBank)")
                    .accessibilityIdentifier("table.timeBank")
                }
            }
            .padding(.horizontal, 2)
            .frame(width: width - 12, height: Self.plate - 12)
            .kitFrame(acting ? .glow : .gold)
            .overlay(alignment: .topTrailing) {
                if button { ArtView(named: "dealer").frame(width: 16, height: 16).offset(x: 6, y: -6) }
            }
            .overlay(alignment: .topLeading) {
                if let bounty, bounty > 0 {
                    BountyBadgePill(chips: bounty)
                        .offset(x: -4, y: -10)
                        .allowsHitTesting(false)
                        .accessibilityIdentifier("table.bounty.\(info.seat)")
                }
            }
            .overlay(alignment: .bottom) {
                if let turn, acting {
                    TurnClock(turn: turn, clockOffset: clockOffset, width: width - 60, showsSeconds: true)
                        .offset(y: Self.clockRoom)
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                seatLabel(info, me: true)
                    + (bounty.map { $0 > 0 ? ", bounty \(ConfigResponse.chips($0)) play chips" : "" } ?? "")
                    + (won > 0 ? ", wins \(won)" : ""))
            .accessibilityIdentifier("table.seat.\(info.seat)")
        }
        .overlay(alignment: .topTrailing) {
            VStack(alignment: .trailing, spacing: 2) {
                if let reaction { ReactionBubble(text: reaction) }
                if let actionBadge, won == 0 {
                    ActionBadgePill(action: actionBadge)
                        .transition(.opacity)
                        .accessibilityIdentifier("table.action.\(info.seat)")
                }
                if won > 0 {
                    Text(ChipFormat.signed(won, bigBlind: bigBlind, inBB: displayInBB))
                        .font(.system(size: Metrics.textM, weight: .bold))
                        .foregroundStyle(Palette.goldLight.color)
                        .inkShadow()
                        .fixedSize()
                        .accessibilityIdentifier("table.myWin")
                }
            }
            .offset(x: 8, y: 4)
        }
        .padding(.bottom, Self.clockRoom)
        .frame(width: width)
    }

    private var cardsLabel: String {
        guard let cards, !cards.isEmpty else { return "Your cards: none" }
        return "Your cards: " + cards.map(Wording.cardName).joined(separator: ", ")
    }
}
