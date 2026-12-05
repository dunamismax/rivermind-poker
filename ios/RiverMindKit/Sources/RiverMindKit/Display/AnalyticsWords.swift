import Foundation

/// The words of the analytics and the leaderboards (P11.3), ported from
/// `web/src/lib/nl/analytics.ts` and held to it by the display fixture.
public enum AnalyticsWords {
    public struct Line: Sendable, Hashable, Decodable {
        public let key: String
        public let label: String
        public let value: String
        /// What the figure means, for a screen reader.
        public let about: String
    }

    public struct PositionRow: Sendable, Hashable, Decodable {
        public let position: Position
        public let name: String
        public let hands: String
        public let vpip: String
        public let pfr: String
        public let bb: String
    }

    public struct StreetRow: Sendable, Hashable, Decodable {
        public let street: StatsStreet
        public let name: String
        public let seen: String
        public let af: String
    }

    public static let title = "Your analytics"
    public static let note =
        "From your newest 10,000 hands at tables played for your wallet’s chips. Practice hands and free chips never count."
    public static let graphTitle = "Won from play"
    public static let graphChips = "Chips"
    public static let graphBB = "Big blinds"
    public static let positionsTitle = "By position"
    public static let streetsTitle = "After the flop"
    public static let potsTitle = "Biggest pots won"
    public static let noPots = "No pot won yet."
    public static let badgesTitle = "Milestones"
    public static let badgesNote = "Play money only: a milestone is worth nothing but the fun of it."

    public static let leaderboardTitle = "Leaderboards"
    public static let leaderboardNote =
        "Accounts ranked by what play won them at wallet tables. Free chips and practice hands never count; bots and guests are never listed."
    public static let noEntries = "Nobody has played enough hands in this period yet."

    public static func periodLabel(_ period: LeaderboardPeriod) -> String {
        switch period {
        case .day: "Last 24 hours"
        case .week: "Last 7 days"
        case .all: "All time"
        default: period.rawValue
        }
    }

    public static func rankLabel(_ rank: LeaderboardRank) -> String {
        switch rank {
        case .net: "Chips won"
        case .bb: "BB/100"
        default: rank.rawValue
        }
    }

    public static func positionName(_ position: Position) -> String {
        switch position {
        case .ep: "Early"
        case .mp: "Middle"
        case .co: "Cutoff"
        case .btn: "Button"
        case .sb: "Small blind"
        case .bb: "Big blind"
        default: position.rawValue
        }
    }

    public static func streetName(_ street: StatsStreet) -> String {
        switch street {
        case .flop: "Flop"
        case .turn: "Turn"
        case .river: "River"
        default: street.rawValue
        }
    }

    static func factor(_ value: Double?) -> String {
        value.map { Faces.toFixed($0, 2) } ?? "–"
    }

    public static func lines(_ a: AnalyticsResponse) -> [Line] {
        [
            Line(
                key: "bb_won", label: "BB won", value: StatsWords.signed(a.bbWon),
                about: "Big blinds won from play, each hand at its own big blind"),
            Line(
                key: "three_bet", label: "3-bet", value: StatsWords.rate(a.threeBet),
                about: "How often you re-raised a single raise before the flop, when you could"),
            Line(
                key: "saw_flop", label: "Saw flop", value: StatsWords.rate(a.sawFlop),
                about: "How often you were still in the hand when the flop came"),
            Line(
                key: "wtsd", label: "WTSD", value: StatsWords.rate(a.wtsd),
                about: "Went to showdown: how often a hand you saw the flop in reached a showdown"),
            Line(
                key: "wsd", label: "W$SD", value: StatsWords.rate(a.wsd),
                about: "Won at showdown: how often you won chips at the showdowns you reached"),
            Line(
                key: "af", label: "AF", value: factor(a.af),
                about: "Aggression factor: bets and raises for each call after the flop"),
        ]
    }

    public static func positionRows(_ a: AnalyticsResponse) -> [PositionRow] {
        a.positions.map { p in
            PositionRow(
                position: p.position, name: positionName(p.position),
                hands: StatsWords.count(Double(p.hands)), vpip: StatsWords.rate(p.vpip),
                pfr: StatsWords.rate(p.pfr), bb: p.bbPer100.map(StatsWords.signed) ?? "–")
        }
    }

    public static func streetRows(_ a: AnalyticsResponse) -> [StreetRow] {
        a.streets.map { s in
            StreetRow(
                street: s.street, name: streetName(s.street), seen: StatsWords.count(Double(s.seen)),
                af: factor(s.af))
        }
    }

    static func hands(_ n: Int) -> String {
        "\(StatsWords.count(Double(n))) hand\(n == 1 ? "" : "s")"
    }

    /// The runs of won and lost hands, in words.
    public static func streakLines(_ s: Streaks) -> [String] {
        let now =
            s.current > 0
            ? "On a run of \(hands(s.current)) won."
            : s.current < 0 ? "On a run of \(hands(-s.current)) lost." : "On no run just now."
        return [now, "Longest run won: \(hands(s.longestWon)).", "Longest run lost: \(hands(s.longestLost))."]
    }

    /// A pot's size and what was won in it.
    public static func potLine(pot: Int, net: Int, bigBlind: Int) -> String {
        let bb = (Double(pot) / Double(bigBlind) * 10).rounded() / 10
        return
            "\(StatsWords.count(Double(pot))) chips (\(StatsWords.count(bb)) BB), won \(StatsWords.signed(Double(net)))"
    }

    /// What a board shows for a player, by its rank.
    public static func entryValue(net: Int, bbPer100: Double?, rank: LeaderboardRank) -> String {
        if rank == .net { return StatsWords.signed(Double(net)) }
        return bbPer100.map(StatsWords.signed) ?? "–"
    }

    /// Where the asking player stands, in words.
    public static func youLine(_ you: LeaderboardYou, rank: LeaderboardRank) -> String {
        let value = entryValue(net: you.net, bbPer100: you.bbPer100, rank: rank)
        let figures = "\(hands(you.hands)), \(rankLabel(rank).lowercased()) \(value)"
        if let place = you.place { return "You are number \(StatsWords.count(Double(place))): \(figures)." }
        return "You: \(figures). \(you.unlisted ?? "")".trimmingCharacters(in: .whitespaces)
    }
}
