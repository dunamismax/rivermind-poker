import Foundation

/// Strategy trainer ("Coach mode") wording, focused drill catalogue and local-only
/// session accuracy helpers (P8.6, P10.6), ported from `web/src/lib/nl/coach.ts` and
/// held in sync by `DisplayParityTests`.
public enum CoachWords {
    public struct DrillOption: Sendable, Hashable, Decodable, Identifiable {
        public let kind: DrillKind
        public let title: String
        public let shortTitle: String
        public let summary: String
        public var id: String { kind.rawValue }
    }

    public static let drills: [DrillOption] = [
        DrillOption(
            kind: .preflopOpen,
            title: "Preflop opening & limpers",
            shortTitle: "Preflop opens",
            summary: "Practise position-aware opens (2.5×–3× BB) and +1 BB per limper iso-raises."
        ),
        DrillOption(
            kind: .facing3bet,
            title: "Facing 3-bets",
            shortTitle: "Facing 3-bets",
            summary: "Decide when to fold, call in position, or 4-bet after your button open is 3-bet."
        ),
        DrillOption(
            kind: .shortStack,
            title: "Short-stack shove / call",
            shortTitle: "Short-stack",
            summary: "Play 15 bb push-or-fold decisions and calculate pot odds against all-in shoves."
        ),
        DrillOption(
            kind: .riverBluffCatch,
            title: "River bluff-catching",
            shortTitle: "River calls",
            summary: "Weigh pot odds, hand strength and RiverMind Hard’s mix against a river bet."
        ),
    ]

    public static let title = "Strategy coach"
    public static let disclaimer =
        "Shown as what RiverMind Hard plays from your cards and the public actions alone — never as the only right answer."
    public static let practiceOnly =
        "Coach mode is available at practice tables and in finished hand replays only, never during live wallet games."
    public static let botHeading = "What RiverMind Hard plays here"
    public static let replayButton = "Play it again from here"
    public static let replayLifelikeButton = "Play vs Lifelike"
    public static let setupNote =
        "Set-up practice hand: your cards, the board so far and the pot match the original spot; the opponent’s cards and remaining deck are dealt afresh. Your wallet is not touched."

    public static func ratingLabel(_ rating: CoachRating) -> String {
        switch rating {
        case .solid: "Solid line"
        case .mixed: "Mixed spot"
        case .unusual: "Unusual line"
        default: rating.rawValue
        }
    }

    /// Format a probability (0..1) as a whole-number percentage, matching JS `Math.round`.
    public static func formatProb(_ probability: Double) -> String {
        let clamped = min(1, max(0, probability))
        let pct = Int((clamped * 100).rounded(.toNearestOrAwayFromZero))
        return "\(pct)%"
    }
}

/// Local-only session accuracy tally for practice coach & drills (never sent to any server, Q-6).
public struct CoachSessionStats: Sendable, Hashable, Equatable {
    public let total: Int
    public let solid: Int
    public let mixed: Int
    public let unusual: Int

    public static let empty = CoachSessionStats(total: 0, solid: 0, mixed: 0, unusual: 0)

    public init(total: Int, solid: Int, mixed: Int, unusual: Int) {
        self.total = total
        self.solid = solid
        self.mixed = mixed
        self.unusual = unusual
    }

    public func recording(_ rating: CoachRating) -> CoachSessionStats {
        CoachSessionStats(
            total: total + 1,
            solid: solid + (rating == .solid ? 1 : 0),
            mixed: mixed + (rating == .mixed ? 1 : 0),
            unusual: unusual + (rating == .unusual ? 1 : 0)
        )
    }

    public var accuracyPct: Int? {
        guard total > 0 else { return nil }
        return Int((Double(solid + mixed) / Double(total) * 100).rounded(.toNearestOrAwayFromZero))
    }

    public var summaryLine: String {
        guard total > 0 else { return "Act or tap Hint to start tracking this session." }
        let inRange = solid + mixed
        let pct = accuracyPct ?? 0
        let noun = total == 1 ? "decision" : "decisions"
        return "\(inRange) of \(total) \(noun) aligned (\(pct)%) · \(solid) solid, \(mixed) mixed, \(unusual) unusual"
    }
}
