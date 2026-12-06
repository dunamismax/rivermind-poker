import Foundation

// Pure display helpers for P13.2 table feel on iOS: live made-hand readout, showdown
// winning-card highlight, transient seat action pills, time-bank display and enriched
// hand log lines. Strictly display-only (D-19): the server owns every rule and payout.

public enum TableFeelDisplay {
    /// Formats the viewer's current best 5-card hand from flop onward (or nil before the flop,
    /// when folded, or when no hole cards are held).
    public static func madeHand(hole: [Card]?, board: [Card]?, folded: Bool) -> String? {
        guard !folded, let hole, hole.count == 2, let board, board.count >= 3 else { return nil }
        let raw = HandName.name(hole + board).name
        return stripArticleAndCapitalize(raw)
    }

    static func stripArticleAndCapitalize(_ text: String) -> String {
        let stripped: String
        if text.hasPrefix("an ") {
            stripped = String(text.dropFirst(3))
        } else if text.hasPrefix("a ") {
            stripped = String(text.dropFirst(2))
        } else {
            stripped = text
        }
        guard let first = stripped.first else { return stripped }
        return first.uppercased() + stripped.dropFirst()
    }

    /// Returns the exact best 5-card subset among 5 to 7 cards using `Evaluator`.
    public static func bestFiveCards(_ cards: [Card]) -> Set<Card> {
        guard (5...7).contains(cards.count) else { return [] }
        if cards.count == 5 { return Set(cards) }
        var bestRank = Int.max
        var best: [Card] = []
        for five in Evaluator.combinations(cards, 5) {
            if let rank = Evaluator.evaluate(five), rank < bestRank {
                bestRank = rank
                best = five
            }
        }
        return Set(best)
    }

    /// Union of each showdown winner's best 5 cards (for subtle highlight without layout shift).
    public static func winningCards(in view: TableView) -> Set<Card> {
        guard let hand = view.hand, let result = hand.result, result.showdown, hand.board.count == 5 else {
            return []
        }
        let winners = Set(result.pots.flatMap(\.winners))
        var highlighted = Set<Card>()
        for seat in winners {
            guard seat >= 0, seat < view.seats.count,
                  let cards = view.seats[seat]?.cards, cards.count == 2
            else { continue }
            highlighted.formUnion(bestFiveCards(cards + hand.board))
        }
        return highlighted
    }

    /// Short label for a transient seat action pill.
    public static func actionBadgeText(action: ActionKind, allIn: Bool) -> String {
        if allIn { return "All-in" }
        switch action {
        case .fold: return "Fold"
        case .check: return "Check"
        case .call: return "Call"
        case .bet: return "Bet"
        case .raise: return "Raise"
        default: return action.rawValue.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }

    /// Compact reserve time-bank label (e.g. `"30s"`), or nil when none remains.
    public static func timeBankText(_ seconds: Double?) -> String? {
        guard let seconds, seconds >= 1 else { return nil }
        return "\(Int(seconds.rounded(.down)))s"
    }

    /// Enriched hand log (newest first, up to 30 lines): includes dealt board cards
    /// (`Flop: A♠ K♦ 7♣`) and pot winner/amount lines alongside standard action lines,
    /// without altering `TableWords.logLines` or `Bet.describe` (`display.json` parity).
    public static func richLogLines(_ log: [LoggedEvent], _ view: TableView) -> [TableWords.LogLine] {
        let lines = log.compactMap { entry -> TableWords.LogLine? in
            let event = entry.event
            if event.kind == .board, let cards = event.cards, !cards.isEmpty {
                let street = event.street == .flop ? "Flop" : event.street == .turn ? "Turn" : "River"
                let faces = cards.map(Wording.shortCard).joined(separator: " ")
                return TableWords.LogLine(seq: event.seq, text: "\(street): \(faces)")
            }
            if event.kind == .handEnded {
                if let summary = entry.resultSummary, !summary.isEmpty {
                    return TableWords.LogLine(seq: event.seq, text: summary)
                }
                if let hand = view.hand, hand.handNo == event.handNo, let result = hand.result, !result.pots.isEmpty {
                    let summary = Bet.potLines(result) { TableWords.nameOf(view, $0) }.joined(separator: " · ")
                    return TableWords.LogLine(seq: event.seq, text: summary)
                }
                return nil
            }
            return Bet.describe(event, nameOf: { entry.who ?? TableWords.nameOf(view, $0) }).map {
                TableWords.LogLine(seq: event.seq, text: $0)
            }
        }
        return Array(lines.suffix(30).reversed())
    }
}
