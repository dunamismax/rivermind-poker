import Foundation

// Deep Leak Analytics models, query filters, multi-series graph helpers, and expanded
// leak display words (P15.2), matching `web/src/lib/server/api/analytics.ts` and
// `stats.ts` while keeping `ProtocolV2.swift` and `AnalyticsWords` untouched for
// `ProtocolFixtureTests` and `DisplayParityTests`.

/// Time window filter for `GET /api/stats` and `GET /api/analytics` (P15.2).
public enum StatsWindow: String, CaseIterable, Sendable, Hashable, Codable, Identifiable {
    case day24h = "24h"
    case days7d = "7d"
    case days30d = "30d"
    case all = "all"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .day24h: "24h"
        case .days7d: "7d"
        case .days30d: "30d"
        case .all: "All"
        }
    }
}

/// Table size filter for `GET /api/stats` and `GET /api/analytics` (P15.2).
public enum StatsSizeFilter: String, CaseIterable, Sendable, Hashable, Codable, Identifiable {
    case all = "all"
    case hu = "hu"
    case sixMax = "6max"
    case nineMax = "9max"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .all: "All"
        case .hu: "HU"
        case .sixMax: "6-max"
        case .nineMax: "9-max"
        }
    }
}

/// Opponent mix filter for `GET /api/stats` and `GET /api/analytics` (P15.2).
public enum StatsOpponentsFilter: String, CaseIterable, Sendable, Hashable, Codable, Identifiable {
    case all = "all"
    case humans = "humans"
    case bots = "bots"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .all: "All"
        case .humans: "Humans"
        case .bots: "Bots"
        }
    }
}

/// Query filter parameters accepted by `GET /api/stats` and `GET /api/analytics` (P15.2).
public struct StatsFilterQuery: Sendable, Hashable {
    public var window: StatsWindow
    /// Optional stakes pair (`"50/100"`) or big blind (`"100"`), empty for all stakes.
    public var stakes: String
    public var size: StatsSizeFilter
    public var opponents: StatsOpponentsFilter

    public init(
        window: StatsWindow = .all,
        stakes: String = "",
        size: StatsSizeFilter = .all,
        opponents: StatsOpponentsFilter = .all
    ) {
        self.window = window
        self.stakes = stakes
        self.size = size
        self.opponents = opponents
    }

    public var isEmpty: Bool {
        window == .all
            && stakes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && size == .all
            && opponents == .all
    }

    public var queryItems: [URLQueryItem] {
        var items: [URLQueryItem] = []
        if window != .all {
            items.append(URLQueryItem(name: "window", value: window.rawValue))
        }
        let trimmedStakes = stakes.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedStakes.isEmpty {
            items.append(URLQueryItem(name: "stakes", value: trimmedStakes))
        }
        if size != .all {
            items.append(URLQueryItem(name: "size", value: size.rawValue))
        }
        if opponents != .all {
            items.append(URLQueryItem(name: "opponents", value: opponents.rawValue))
        }
        return items
    }
}

/// Multi-series graph point from `GET /api/analytics` (`ExtendedGraphPoint`, P15.2).
public struct DeepGraphPoint: Codable, Sendable, Hashable, Identifiable {
    public var hand: Int
    public var net: Int
    public var bb: Double
    public var evNet: Double
    public var evBB: Double
    public var showdownNet: Double
    public var showdownBB: Double
    public var nonShowdownNet: Double
    public var nonShowdownBB: Double

    public var id: Int { hand }

    public init(
        hand: Int,
        net: Int,
        bb: Double,
        evNet: Double? = nil,
        evBB: Double? = nil,
        showdownNet: Double = 0,
        showdownBB: Double = 0,
        nonShowdownNet: Double = 0,
        nonShowdownBB: Double = 0
    ) {
        self.hand = hand
        self.net = net
        self.bb = bb
        self.evNet = evNet ?? Double(net)
        self.evBB = evBB ?? bb
        self.showdownNet = showdownNet
        self.showdownBB = showdownBB
        self.nonShowdownNet = nonShowdownNet
        self.nonShowdownBB = nonShowdownBB
    }

    enum CodingKeys: String, CodingKey {
        case hand
        case net
        case bb
        case evNet = "ev_net"
        case evBB = "ev_bb"
        case showdownNet = "showdown_net"
        case showdownBB = "showdown_bb"
        case nonShowdownNet = "non_showdown_net"
        case nonShowdownBB = "non_showdown_bb"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        hand = try c.decode(Int.self, forKey: .hand)
        net = try c.decode(Int.self, forKey: .net)
        bb = try c.decode(Double.self, forKey: .bb)
        evNet = try c.decodeIfPresent(Double.self, forKey: .evNet) ?? Double(net)
        evBB = try c.decodeIfPresent(Double.self, forKey: .evBB) ?? bb
        showdownNet = try c.decodeIfPresent(Double.self, forKey: .showdownNet) ?? 0
        showdownBB = try c.decodeIfPresent(Double.self, forKey: .showdownBB) ?? 0
        nonShowdownNet = try c.decodeIfPresent(Double.self, forKey: .nonShowdownNet) ?? 0
        nonShowdownBB = try c.decodeIfPresent(Double.self, forKey: .nonShowdownBB) ?? 0
    }
}

/// Extended per-street postflop stats (`ExtendedStreetStats`, P15.2).
public struct DeepStreetStats: Codable, Sendable, Hashable {
    public var street: StatsStreet
    public var seen: Int
    public var bets: Int
    public var calls: Int
    public var folds: Int
    public var af: Double?
    public var afq: Double?

    public init(
        street: StatsStreet,
        seen: Int,
        bets: Int,
        calls: Int,
        folds: Int = 0,
        af: Double? = nil,
        afq: Double? = nil
    ) {
        self.street = street
        self.seen = seen
        self.bets = bets
        self.calls = calls
        self.folds = folds
        self.af = af
        self.afq = afq
    }

    enum CodingKeys: String, CodingKey {
        case street
        case seen
        case bets
        case calls
        case folds
        case af
        case afq
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        street = try c.decode(StatsStreet.self, forKey: .street)
        seen = try c.decode(Int.self, forKey: .seen)
        bets = try c.decode(Int.self, forKey: .bets)
        calls = try c.decode(Int.self, forKey: .calls)
        folds = try c.decodeIfPresent(Int.self, forKey: .folds) ?? 0
        af = try c.decodeIfPresent(Double.self, forKey: .af)
        afq = try c.decodeIfPresent(Double.self, forKey: .afq)
    }

    public var base: StreetStats {
        StreetStats(street: street, seen: seen, bets: bets, calls: calls, af: af)
    }
}

/// Full P15.2 `GET /api/analytics` response (`ExtendedAnalyticsResponse`), backwards-compatible
/// with older servers that only send the base P11.3 fields.
public struct DeepAnalyticsResponse: Codable, Sendable, Hashable {
    public var stats: StatsResponse
    public var bbWon: Double
    public var threeBet: Double?
    public var sawFlop: Double?
    public var wtsd: Double?
    public var wsd: Double?
    public var af: Double?
    public var positions: [PositionStats]
    public var huPositions: [PositionStats]
    public var ringPositions: [PositionStats]
    public var streets: [DeepStreetStats]
    public var biggestPots: [BigPot]
    public var streaks: Streaks
    public var badges: [Badge]
    public var graph: [DeepGraphPoint]

    // P15.2 All-in EV & Showdown/Non-showdown summary
    public var allInEvNet: Double
    public var allInEvBB: Double
    public var allInEvBBPer100: Double?
    public var showdownNet: Double
    public var showdownBB: Double
    public var nonShowdownNet: Double
    public var nonShowdownBB: Double

    // P15.2 10 expanded leak metrics
    public var cbet: Double?
    public var foldToCbet: Double?
    public var foldToThreeBet: Double?
    public var fourBet: Double?
    public var steal: Double?
    public var foldToSteal: Double?
    public var wwsf: Double?
    public var limp: Double?
    public var checkRaise: Double?
    public var afq: Double?

    public init(
        stats: StatsResponse,
        bbWon: Double,
        threeBet: Double? = nil,
        sawFlop: Double? = nil,
        wtsd: Double? = nil,
        wsd: Double? = nil,
        af: Double? = nil,
        positions: [PositionStats] = [],
        huPositions: [PositionStats] = [],
        ringPositions: [PositionStats] = [],
        streets: [DeepStreetStats] = [],
        biggestPots: [BigPot] = [],
        streaks: Streaks = Streaks(longestWon: 0, longestLost: 0, current: 0),
        badges: [Badge] = [],
        graph: [DeepGraphPoint] = [],
        allInEvNet: Double? = nil,
        allInEvBB: Double? = nil,
        allInEvBBPer100: Double? = nil,
        showdownNet: Double = 0,
        showdownBB: Double = 0,
        nonShowdownNet: Double = 0,
        nonShowdownBB: Double = 0,
        cbet: Double? = nil,
        foldToCbet: Double? = nil,
        foldToThreeBet: Double? = nil,
        fourBet: Double? = nil,
        steal: Double? = nil,
        foldToSteal: Double? = nil,
        wwsf: Double? = nil,
        limp: Double? = nil,
        checkRaise: Double? = nil,
        afq: Double? = nil
    ) {
        self.stats = stats
        self.bbWon = bbWon
        self.threeBet = threeBet
        self.sawFlop = sawFlop
        self.wtsd = wtsd
        self.wsd = wsd
        self.af = af
        self.positions = positions
        self.huPositions = huPositions
        self.ringPositions = ringPositions
        self.streets = streets
        self.biggestPots = biggestPots
        self.streaks = streaks
        self.badges = badges
        self.graph = graph
        self.allInEvNet = allInEvNet ?? Double(stats.net)
        self.allInEvBB = allInEvBB ?? bbWon
        self.allInEvBBPer100 = allInEvBBPer100
        self.showdownNet = showdownNet
        self.showdownBB = showdownBB
        self.nonShowdownNet = nonShowdownNet
        self.nonShowdownBB = nonShowdownBB
        self.cbet = cbet
        self.foldToCbet = foldToCbet
        self.foldToThreeBet = foldToThreeBet
        self.fourBet = fourBet
        self.steal = steal
        self.foldToSteal = foldToSteal
        self.wwsf = wwsf
        self.limp = limp
        self.checkRaise = checkRaise
        self.afq = afq
    }

    enum CodingKeys: String, CodingKey {
        case stats
        case bbWon = "bb_won"
        case threeBet = "three_bet"
        case sawFlop = "saw_flop"
        case wtsd
        case wsd
        case af
        case positions
        case huPositions = "hu_positions"
        case ringPositions = "ring_positions"
        case streets
        case biggestPots = "biggest_pots"
        case streaks
        case badges
        case graph
        case allInEvNet = "all_in_ev_net"
        case allInEvBB = "all_in_ev_bb"
        case allInEvBBPer100 = "all_in_ev_bb_per_100"
        case showdownNet = "showdown_net"
        case showdownBB = "showdown_bb"
        case nonShowdownNet = "non_showdown_net"
        case nonShowdownBB = "non_showdown_bb"
        case cbet
        case foldToCbet = "fold_to_cbet"
        case foldToThreeBet = "fold_to_three_bet"
        case fourBet = "four_bet"
        case steal
        case foldToSteal = "fold_to_steal"
        case wwsf
        case limp
        case checkRaise = "check_raise"
        case afq
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        stats = try c.decode(StatsResponse.self, forKey: .stats)
        bbWon = try c.decode(Double.self, forKey: .bbWon)
        threeBet = try c.decodeIfPresent(Double.self, forKey: .threeBet)
        sawFlop = try c.decodeIfPresent(Double.self, forKey: .sawFlop)
        wtsd = try c.decodeIfPresent(Double.self, forKey: .wtsd)
        wsd = try c.decodeIfPresent(Double.self, forKey: .wsd)
        af = try c.decodeIfPresent(Double.self, forKey: .af)
        positions = try c.decode([PositionStats].self, forKey: .positions)
        huPositions = try c.decodeIfPresent([PositionStats].self, forKey: .huPositions) ?? []
        ringPositions = try c.decodeIfPresent([PositionStats].self, forKey: .ringPositions) ?? []
        streets = try c.decode([DeepStreetStats].self, forKey: .streets)
        biggestPots = try c.decode([BigPot].self, forKey: .biggestPots)
        streaks = try c.decode(Streaks.self, forKey: .streaks)
        badges = try c.decode([Badge].self, forKey: .badges)
        graph = try c.decode([DeepGraphPoint].self, forKey: .graph)
        allInEvNet = try c.decodeIfPresent(Double.self, forKey: .allInEvNet) ?? Double(stats.net)
        allInEvBB = try c.decodeIfPresent(Double.self, forKey: .allInEvBB) ?? bbWon
        allInEvBBPer100 = try c.decodeIfPresent(Double.self, forKey: .allInEvBBPer100)
        showdownNet = try c.decodeIfPresent(Double.self, forKey: .showdownNet) ?? 0
        showdownBB = try c.decodeIfPresent(Double.self, forKey: .showdownBB) ?? 0
        nonShowdownNet = try c.decodeIfPresent(Double.self, forKey: .nonShowdownNet) ?? 0
        nonShowdownBB = try c.decodeIfPresent(Double.self, forKey: .nonShowdownBB) ?? 0
        cbet = try c.decodeIfPresent(Double.self, forKey: .cbet)
        foldToCbet = try c.decodeIfPresent(Double.self, forKey: .foldToCbet)
        foldToThreeBet = try c.decodeIfPresent(Double.self, forKey: .foldToThreeBet)
        fourBet = try c.decodeIfPresent(Double.self, forKey: .fourBet)
        steal = try c.decodeIfPresent(Double.self, forKey: .steal)
        foldToSteal = try c.decodeIfPresent(Double.self, forKey: .foldToSteal)
        wwsf = try c.decodeIfPresent(Double.self, forKey: .wwsf)
        limp = try c.decodeIfPresent(Double.self, forKey: .limp)
        checkRaise = try c.decodeIfPresent(Double.self, forKey: .checkRaise)
        afq = try c.decodeIfPresent(Double.self, forKey: .afq)
    }

    /// The base P11.3 projection, for reusing `AnalyticsWords`.
    public var base: AnalyticsResponse {
        AnalyticsResponse(
            stats: stats,
            bbWon: bbWon,
            threeBet: threeBet,
            sawFlop: sawFlop,
            wtsd: wtsd,
            wsd: wsd,
            af: af,
            positions: positions,
            streets: streets.map(\.base),
            biggestPots: biggestPots,
            streaks: streaks,
            badges: badges,
            graph: graph.map { GraphPoint(hand: $0.hand, net: $0.net, bb: $0.bb) }
        )
    }
}

/// Toggleable curves plotted on the P15.2 results graph.
public enum GraphSeries: String, CaseIterable, Sendable, Hashable, Identifiable {
    case net
    case ev
    case showdown
    case nonShowdown

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .net: "Net"
        case .ev: "All-in EV"
        case .showdown: "Showdown"
        case .nonShowdown: "Non-showdown"
        }
    }

    public func value(of point: DeepGraphPoint, inBigBlinds: Bool) -> Double {
        switch self {
        case .net: inBigBlinds ? point.bb : Double(point.net)
        case .ev: inBigBlinds ? point.evBB : point.evNet
        case .showdown: inBigBlinds ? point.showdownBB : point.showdownNet
        case .nonShowdown: inBigBlinds ? point.nonShowdownBB : point.nonShowdownNet
        }
    }
}

/// Positional split selector in `AnalyticsView` (splitting HU BTN from 6/9-max BTN).
public enum PositionSplit: String, CaseIterable, Sendable, Hashable, Identifiable {
    case all
    case ring
    case hu

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .all: "All"
        case .ring: "Ring (3–9)"
        case .hu: "Heads-up"
        }
    }
}

/// Display helpers for P15.2 deep leak analytics, chart scrubbing, and tournament history rows.
public enum DeepAnalyticsWords {
    public struct StreetDetailRow: Sendable, Hashable {
        public let street: StatsStreet
        public let name: String
        public let seen: String
        public let af: String
        public let afq: String
    }

    /// All-in EV & Showdown (blue) vs Non-showdown (red) summary lines.
    public static func evLines(_ a: DeepAnalyticsResponse, inBigBlinds: Bool = false) -> [AnalyticsWords.Line] {
        let evValue = inBigBlinds
            ? "\(StatsWords.signed(a.allInEvBB)) BB"
            : "\(StatsWords.signed(a.allInEvNet)) chips"
        let sdValue = inBigBlinds
            ? "\(StatsWords.signed(a.showdownBB)) BB"
            : "\(StatsWords.signed(a.showdownNet)) chips"
        let nsdValue = inBigBlinds
            ? "\(StatsWords.signed(a.nonShowdownBB)) BB"
            : "\(StatsWords.signed(a.nonShowdownNet)) chips"
        return [
            AnalyticsWords.Line(
                key: "all_in_ev",
                label: "All-in EV",
                value: evValue,
                about: "Expected winnings at all-in runouts based on exact hand equity"),
            AnalyticsWords.Line(
                key: "all_in_ev_bb_per_100",
                label: "EV BB/100",
                value: a.allInEvBBPer100.map(StatsWords.signed) ?? "–",
                about: "Expected big blinds won per 100 hands adjusted for all-in equity"),
            AnalyticsWords.Line(
                key: "showdown_net",
                label: "Showdown (blue)",
                value: sdValue,
                about: "Chips won or lost in hands that reached a showdown"),
            AnalyticsWords.Line(
                key: "non_showdown_net",
                label: "Non-showdown (red)",
                value: nsdValue,
                about: "Chips won or lost in hands decided before showdown"),
        ]
    }

    /// The 10 expanded P15.2 leak metrics.
    public static func leakLines(_ a: DeepAnalyticsResponse) -> [AnalyticsWords.Line] {
        [
            AnalyticsWords.Line(
                key: "cbet", label: "C-bet", value: StatsWords.rate(a.cbet),
                about: "Continuation bet: how often you bet the flop as the preflop aggressor"),
            AnalyticsWords.Line(
                key: "fold_to_cbet", label: "Fold to C-bet", value: StatsWords.rate(a.foldToCbet),
                about: "How often you folded when facing a flop continuation bet"),
            AnalyticsWords.Line(
                key: "fold_to_three_bet", label: "Fold to 3-bet", value: StatsWords.rate(a.foldToThreeBet),
                about: "How often you folded after opening preflop and facing a 3-bet"),
            AnalyticsWords.Line(
                key: "four_bet", label: "4-bet", value: StatsWords.rate(a.fourBet),
                about: "How often you 4-bet preflop when facing a 3-bet"),
            AnalyticsWords.Line(
                key: "steal", label: "Steal", value: StatsWords.rate(a.steal),
                about: "Attempt to steal: how often you open-raised first in from Cutoff, Button or Small blind"),
            AnalyticsWords.Line(
                key: "fold_to_steal", label: "Fold to steal", value: StatsWords.rate(a.foldToSteal),
                about: "How often you folded in the blinds against an unopened late-position steal"),
            AnalyticsWords.Line(
                key: "wwsf", label: "WWSF", value: StatsWords.rate(a.wwsf),
                about: "Won when saw flop: how often you won a pot after seeing the flop"),
            AnalyticsWords.Line(
                key: "limp", label: "Limp", value: StatsWords.rate(a.limp),
                about: "How often you called the big blind in an unraised pot before the flop"),
            AnalyticsWords.Line(
                key: "check_raise", label: "Check-raise", value: StatsWords.rate(a.checkRaise),
                about: "How often you raised after checking and facing a bet on the same postflop street"),
            AnalyticsWords.Line(
                key: "afq", label: "AFq", value: StatsWords.rate(a.afq),
                about: "Aggression frequency: bets and raises divided by all postflop bets, raises, calls and folds"),
        ]
    }

    /// Position rows for a specific positional table (`positions`, `huPositions`, or `ringPositions`).
    public static func positionRows(_ positions: [PositionStats]) -> [AnalyticsWords.PositionRow] {
        positions.map { p in
            AnalyticsWords.PositionRow(
                position: p.position,
                name: AnalyticsWords.positionName(p.position),
                hands: StatsWords.count(Double(p.hands)),
                vpip: StatsWords.rate(p.vpip),
                pfr: StatsWords.rate(p.pfr),
                bb: p.bbPer100.map(StatsWords.signed) ?? "–"
            )
        }
    }

    /// Position stats selected by `split` (`all`, `ring`, `hu`), falling back to `positions` if empty.
    public static func positions(of a: DeepAnalyticsResponse, split: PositionSplit) -> [PositionStats] {
        switch split {
        case .all: return a.positions
        case .ring: return a.ringPositions.isEmpty ? a.positions : a.ringPositions
        case .hu: return a.huPositions
        }
    }

    /// Extended per-street rows including AFq.
    public static func streetRows(_ a: DeepAnalyticsResponse) -> [StreetDetailRow] {
        a.streets.map { s in
            StreetDetailRow(
                street: s.street,
                name: AnalyticsWords.streetName(s.street),
                seen: StatsWords.count(Double(s.seen)),
                af: AnalyticsWords.factor(s.af),
                afq: StatsWords.rate(s.afq)
            )
        }
    }

    /// Nearest sampled graph point for interactive `chartXSelection` scrubbing.
    public static func nearestPoint(in points: [DeepGraphPoint], to hand: Int) -> DeepGraphPoint? {
        guard !points.isEmpty else { return nil }
        return points.min { abs($0.hand - hand) < abs($1.hand - hand) }
    }

    /// Signed value formatted for chart scrubbing callouts.
    public static func seriesValue(_ value: Double, inBigBlinds: Bool) -> String {
        inBigBlinds ? "\(StatsWords.signed(value)) BB" : StatsWords.signed(value)
    }

    /// Stakes picker options derived from `ConfigResponse.stakes`, formatted as `"small/big"`.
    public static func stakesOptions(from config: ConfigResponse?) -> [String] {
        guard let stakes = config?.stakes, !stakes.isEmpty else {
            return ["1/2", "5/10", "25/50", "50/100", "100/200"]
        }
        return stakes.map { "\($0.smallBlind)/\($0.bigBlind)" }
    }

    /// Concise display line for an individual finished tournament row on `/stats` and `/profile`.
    public static func tournamentFinishTitle(_ item: TournamentResultItem) -> String {
        "\(TournamentWords.ordinal(item.place)) of \(item.entrants) · \(TournamentWords.buyIn(item.buyIn))"
    }

    /// Detail subtitle for an individual finished tournament row (prize & timestamp).
    public static func tournamentFinishSubtitle(
        _ item: TournamentResultItem, timeZone: TimeZone = .current
    ) -> String {
        let when = HandWords.when(item.at, timeZone: timeZone)
        if item.prize > 0 {
            return "Won \(ConfigResponse.chips(item.prize)) chips · \(when)"
        }
        return when
    }
}
