import Foundation
import Observation

/// An all-in runout, street by street (P6A.16), ported from `web/src/lib/engine/runout.ts`
/// and the runout part of `web/src/lib/nl/table.ts`. The engine deals the rest of the
/// board in the step that ends the hand, so the view that arrives is already over: the
/// table shows it as it stood after the last action, with the shown hands up, then each
/// street a beat apart, and the result last. The server waits the beats out before the
/// next deal. `display.json`'s `runout` holds the two sides to each other.
public enum Runout {
    /// Seconds between the streets of an all-in runout.
    public static let beat: Double = 1.2

    /// Board cards on the table once each street is dealt: pre-flop, flop, turn, river.
    private static let boardAt = [0, 3, 4, 5]
    private static let streets: [Street] = [.preFlop, .flop, .turn, .river]
    private static let streetAt: [Street] = [.preFlop, .preFlop, .preFlop, .flop, .turn, .river]

    /// The board's length after each street a runout dealt, in the order they are shown.
    /// `lastStreet` is the street of the hand's last action; nil when nobody acted.
    public static func steps(lastStreet: Street?, board: Int) -> [Int] {
        let street = lastStreet.map { streets.firstIndex(of: $0) ?? -1 } ?? 0
        guard (0 ... 3).contains(street) else { return [] }
        return (street + 1 ..< 4).map { boardAt[$0] }.filter { $0 <= board }
    }

    /// The board's length when the hand's last action was taken.
    public static func boardBefore(lastStreet: Street?, board: Int) -> Int {
        guard let first = steps(lastStreet: lastStreet, board: board).first else { return board }
        return first == 3 ? 0 : first - 1
    }

    /// The boards a runout shows, a beat apart, for a hand that has just ended: the board
    /// as the last action left it, then each street the engine dealt after it but the last.
    public static func boards(_ view: TableView) -> [Int] {
        guard let hand = view.hand, let result = hand.result, result.showdown else { return [] }
        let last = hand.actions.last?.street
        let steps = steps(lastStreet: last, board: hand.board.count)
        guard !steps.isEmpty else { return [] }
        return [boardBefore(lastStreet: last, board: hand.board.count)] + steps.dropLast()
    }

    /// A finished hand's view as it stood partway through its runout, with `board` cards
    /// dealt: the shown hands up, the bets in the pot, and the result and the chips it paid
    /// still to come.
    public static func view(_ view: TableView, board: Int) -> TableView {
        guard var hand = view.hand, let result = hand.result, board < hand.board.count else { return view }
        var staged = view
        staged.seats = view.seats.map { seat in
            guard var seat else { return nil }
            seat.stack -= seat.seat < result.winnings.count ? result.winnings[seat.seat] : 0
            seat.bet = 0
            return seat
        }
        hand.board = Array(hand.board.prefix(board))
        hand.street = streetAt[board]
        hand.result = nil
        staged.hand = hand
        return staged
    }

    /// The hand log while a runout is shown: up to the hand's last action.
    public static func log(_ log: [LoggedEvent]) -> [LoggedEvent] {
        guard let last = log.lastIndex(where: { $0.event.kind == .action }) else { return [] }
        return Array(log[...last])
    }
}

/// What the table shows of a runout as it happens: give it every view with `follow`, and
/// draw `shown(_:)`. Only a hand seen under way is staged, and the next hand's view ends
/// it at once.
@MainActor @Observable
public final class RunoutStage {
    /// The hand being staged and the board it shows now.
    public private(set) var stage: (hand: Int, board: Int)?
    @ObservationIgnored private var openHand: Int?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private let beat: Double

    public init(beat: Double = Runout.beat) {
        self.beat = beat
    }

    /// Whether a runout is being shown.
    public var active: Bool { stage != nil }

    public func follow(_ view: TableView?) {
        guard let hand = view?.hand else {
            openHand = nil
            return
        }
        if let stage, stage.hand != hand.handNo { end() }
        guard hand.result != nil else {
            openHand = hand.handNo
            return
        }
        guard openHand == hand.handNo, let view else { return }
        openHand = nil
        let boards = Runout.boards(view)
        guard let first = boards.first else { return }
        let handNo = hand.handNo
        stage = (handNo, first)
        task?.cancel()
        let beat = beat
        task = Task { [weak self] in
            for next in boards.dropFirst().map(Optional.some) + [nil] {
                try? await Task.sleep(for: .seconds(beat))
                guard !Task.isCancelled, let self, self.stage?.hand == handNo else { return }
                self.stage = next.map { (handNo, $0) }
            }
        }
    }

    /// The view to draw: `view` itself, or as it stood partway through its runout.
    public func shown(_ view: TableView) -> TableView {
        guard let stage, view.hand?.handNo == stage.hand else { return view }
        return Runout.view(view, board: stage.board)
    }

    private func end() {
        task?.cancel()
        task = nil
        stage = nil
    }
}
