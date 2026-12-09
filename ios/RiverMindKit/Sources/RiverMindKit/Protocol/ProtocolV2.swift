// Protocol v2: every HTTP body and table message (P5D.2).
// Written by `pnpm protocol:swift` (web/scripts/protocol-swift.ts) from
// web/src/lib/protocol-v2.ts. Do not edit: change the TypeScript and run it again.

import Foundation

/// The table protocol's version, which `hello` names.
public let protocolVersion = 2

public struct ActMessage: Codable, Sendable, Hashable {
    public static let type = "act"

    public var tableID: String
    /// The seq of the view acted on.
    public var seq: Int
    public var action: ActionKind
    /// The street total, for a bet or raise only.
    public var amount: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case amount
    }

    public init(
        tableID: String,
        seq: Int,
        action: ActionKind,
        amount: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.seq = seq
        self.action = action
        self.amount = amount
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case seq
        case action
        case amount
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seq = try container.decode(Int.self, forKey: .seq)
        action = try container.decode(ActionKind.self, forKey: .action)
        amount = try container.decodeIfPresent(Int.self, forKey: .amount)
        if container.contains(.amount), try container.decodeNil(forKey: .amount) { nulls.insert(.amount) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seq, forKey: .seq)
        try container.encode(action, forKey: .action)
        if let amount { try container.encode(amount, forKey: .amount) } else if nulls.contains(.amount) { try container.encodeNil(forKey: .amount) }
    }
}

/// A value this build does not know decodes as itself.
public struct ActionKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let fold = ActionKind(rawValue: "fold")
    public static let check = ActionKind(rawValue: "check")
    public static let call = ActionKind(rawValue: "call")
    public static let bet = ActionKind(rawValue: "bet")
    public static let raise = ActionKind(rawValue: "raise")

    /// The values this build knows, in the protocol's order.
    public static let known: [ActionKind] = [
        .fold,
        .check,
        .call,
        .bet,
        .raise,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

public struct ActionRecord: Codable, Sendable, Hashable {
    public var seat: Int
    public var street: Street
    public var action: ActionKind
    /// The seat's street total after the action.
    public var to: Int
    /// Chips the action put in.
    public var added: Int
    public var allIn: Bool

    public init(
        seat: Int,
        street: Street,
        action: ActionKind,
        to: Int,
        added: Int,
        allIn: Bool
    ) {
        self.seat = seat
        self.street = street
        self.action = action
        self.to = to
        self.added = added
        self.allIn = allIn
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case street
        case action
        case to
        case added
        case allIn = "all_in"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        street = try container.decode(Street.self, forKey: .street)
        action = try container.decode(ActionKind.self, forKey: .action)
        to = try container.decode(Int.self, forKey: .to)
        added = try container.decode(Int.self, forKey: .added)
        allIn = try container.decode(Bool.self, forKey: .allIn)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(street, forKey: .street)
        try container.encode(action, forKey: .action)
        try container.encode(to, forKey: .to)
        try container.encode(added, forKey: .added)
        try container.encode(allIn, forKey: .allIn)
    }
}

/// The promoted model a trained bot plays, with the evaluation its label links to (D-7).
public struct BotChampion: Codable, Sendable, Hashable {
    /// Its name in the model registry (docs/models.md).
    public var name: String
    /// The date it was promoted.
    public var promoted: String
    /// Training iterations.
    public var iterations: Int
    /// The stacks the results were played at, in big blinds.
    public var stackBB: Double
    /// The promotion gate's matchups, for the strategy the site serves.
    public var results: [BotResult]
    /// The table sizes this model plays, in a bot's `champions`; missing in `champion`.
    public var seats: [Int]?
    /// The published report these results come from, as a path in the repository
    /// (`docs/evaluations/….md`), which has every input needed to rerun it (P5D.8).
    /// Missing from a server before it.
    public var report: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case seats
        case report
    }

    public init(
        name: String,
        promoted: String,
        iterations: Int,
        stackBB: Double,
        results: [BotResult],
        seats: [Int]? = nil,
        report: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.name = name
        self.promoted = promoted
        self.iterations = iterations
        self.stackBB = stackBB
        self.results = results
        self.seats = seats
        self.report = report
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case name
        case promoted
        case iterations
        case stackBB = "stack_bb"
        case results
        case seats
        case report
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        name = try container.decode(String.self, forKey: .name)
        promoted = try container.decode(String.self, forKey: .promoted)
        iterations = try container.decode(Int.self, forKey: .iterations)
        stackBB = try container.decode(Double.self, forKey: .stackBB)
        results = try container.decode([BotResult].self, forKey: .results)
        seats = try container.decodeIfPresent([Int].self, forKey: .seats)
        report = try container.decodeIfPresent(String.self, forKey: .report)
        if container.contains(.seats), try container.decodeNil(forKey: .seats) { nulls.insert(.seats) }
        if container.contains(.report), try container.decodeNil(forKey: .report) { nulls.insert(.report) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(name, forKey: .name)
        try container.encode(promoted, forKey: .promoted)
        try container.encode(iterations, forKey: .iterations)
        try container.encode(stackBB, forKey: .stackBB)
        try container.encode(results, forKey: .results)
        if let seats { try container.encode(seats, forKey: .seats) } else if nulls.contains(.seats) { try container.encodeNil(forKey: .seats) }
        if let report { try container.encode(report, forKey: .report) } else if nulls.contains(.report) { try container.encodeNil(forKey: .report) }
    }
}

public struct BotOption: Codable, Sendable, Hashable {
    public var kind: String
    public var label: String
    /// The table sizes this bot plays; every size when missing.
    public var seats: [Int]?
    /// For a trained bot: the model it plays, the heads-up one when it has more than one.
    public var champion: BotChampion?
    /// For a trained bot with a model for more than one format (P5.7): each, with the table sizes it plays.
    public var champions: [BotChampion]?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case seats
        case champion
        case champions
    }

    public init(
        kind: String,
        label: String,
        seats: [Int]? = nil,
        champion: BotChampion? = nil,
        champions: [BotChampion]? = nil,
        nulls: Set<Null> = []
    ) {
        self.kind = kind
        self.label = label
        self.seats = seats
        self.champion = champion
        self.champions = champions
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case label
        case seats
        case champion
        case champions
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(String.self, forKey: .kind)
        label = try container.decode(String.self, forKey: .label)
        seats = try container.decodeIfPresent([Int].self, forKey: .seats)
        champion = try container.decodeIfPresent(BotChampion.self, forKey: .champion)
        champions = try container.decodeIfPresent([BotChampion].self, forKey: .champions)
        if container.contains(.seats), try container.decodeNil(forKey: .seats) { nulls.insert(.seats) }
        if container.contains(.champion), try container.decodeNil(forKey: .champion) { nulls.insert(.champion) }
        if container.contains(.champions), try container.decodeNil(forKey: .champions) { nulls.insert(.champions) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(label, forKey: .label)
        if let seats { try container.encode(seats, forKey: .seats) } else if nulls.contains(.seats) { try container.encodeNil(forKey: .seats) }
        if let champion { try container.encode(champion, forKey: .champion) } else if nulls.contains(.champion) { try container.encodeNil(forKey: .champion) }
        if let champions { try container.encode(champions, forKey: .champions) } else if nulls.contains(.champions) { try container.encodeNil(forKey: .champions) }
    }
}

/// One matchup of a trained bot's published evaluation.
public struct BotResult: Codable, Sendable, Hashable {
    /// A bot kind, or `champion` for the champion this one replaced.
    public var opponent: String
    public var label: String
    public var hands: Int
    /// Big blinds won per 100 hands.
    public var bbPer100: Double
    /// The two bounds of the 95% interval.
    public var ci95: [Double]

    public init(
        opponent: String,
        label: String,
        hands: Int,
        bbPer100: Double,
        ci95: [Double]
    ) {
        self.opponent = opponent
        self.label = label
        self.hands = hands
        self.bbPer100 = bbPer100
        self.ci95 = ci95
    }

    enum CodingKeys: String, CodingKey {
        case opponent
        case label
        case hands
        case bbPer100 = "bb_per_100"
        case ci95
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        opponent = try container.decode(String.self, forKey: .opponent)
        label = try container.decode(String.self, forKey: .label)
        hands = try container.decode(Int.self, forKey: .hands)
        bbPer100 = try container.decode(Double.self, forKey: .bbPer100)
        ci95 = try container.decode([Double].self, forKey: .ci95)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(opponent, forKey: .opponent)
        try container.encode(label, forKey: .label)
        try container.encode(hands, forKey: .hands)
        try container.encode(bbPer100, forKey: .bbPer100)
        try container.encode(ci95, forKey: .ci95)
    }
}

public struct Card: Codable, Sendable, Hashable {
    /// 2 to 10, then 11 to 14 for J, Q, K, A.
    public var rank: Int
    public var suit: Suit

    public init(
        rank: Int,
        suit: Suit
    ) {
        self.rank = rank
        self.suit = suit
    }

    enum CodingKeys: String, CodingKey {
        case rank
        case suit
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        rank = try container.decode(Int.self, forKey: .rank)
        suit = try container.decode(Suit.self, forKey: .suit)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(rank, forKey: .rank)
        try container.encode(suit, forKey: .suit)
    }
}

/// Any message after the hello.
public enum ClientMessage: Codable, Sendable, Hashable {
    case joinTable(JoinTableMessage)
    case leaveTable(LeaveTableMessage)
    case sit(SitMessage)
    case sitOut(SitOutMessage)
    case sitOutNextBB(SitOutNextBbMessage)
    case sitIn(SitInMessage)
    case rebuy(RebuyMessage)
    case setAutoRebuy(SetAutoRebuyMessage)
    case act(ActMessage)
    case refresh(RefreshMessage)
    case react(ReactMessage)
    case showCards(ShowCardsMessage)
    case muckCards(MuckCardsMessage)
    case visibility(VisibilityMessage)
    case hostPause(HostPauseMessage)
    case hostBot(HostBotMessage)
    case hostKick(HostKickMessage)
    case runItTwiceVote(RunItTwiceVoteMessage)
    case rabbitHunt(RabbitHuntMessage)

    /// The `type` that names the message.
    public var type: String {
        switch self {
        case .joinTable: "join_table"
        case .leaveTable: "leave_table"
        case .sit: "sit"
        case .sitOut: "sit_out"
        case .sitOutNextBB: "sit_out_next_bb"
        case .sitIn: "sit_in"
        case .rebuy: "rebuy"
        case .setAutoRebuy: "set_auto_rebuy"
        case .act: "act"
        case .refresh: "refresh"
        case .react: "react"
        case .showCards: "show_cards"
        case .muckCards: "muck_cards"
        case .visibility: "visibility"
        case .hostPause: "host_pause"
        case .hostBot: "host_bot"
        case .hostKick: "host_kick"
        case .runItTwiceVote: "run_it_twice_vote"
        case .rabbitHunt: "rabbit_hunt"
        }
    }

    private enum TagKey: String, CodingKey {
        case tag = "type"
    }

    public init(from decoder: any Decoder) throws {
        let tag = try decoder.container(keyedBy: TagKey.self).decode(String.self, forKey: .tag)
        switch tag {
        case "join_table": self = .joinTable(try JoinTableMessage(from: decoder))
        case "leave_table": self = .leaveTable(try LeaveTableMessage(from: decoder))
        case "sit": self = .sit(try SitMessage(from: decoder))
        case "sit_out": self = .sitOut(try SitOutMessage(from: decoder))
        case "sit_out_next_bb": self = .sitOutNextBB(try SitOutNextBbMessage(from: decoder))
        case "sit_in": self = .sitIn(try SitInMessage(from: decoder))
        case "rebuy": self = .rebuy(try RebuyMessage(from: decoder))
        case "set_auto_rebuy": self = .setAutoRebuy(try SetAutoRebuyMessage(from: decoder))
        case "act": self = .act(try ActMessage(from: decoder))
        case "refresh": self = .refresh(try RefreshMessage(from: decoder))
        case "react": self = .react(try ReactMessage(from: decoder))
        case "show_cards": self = .showCards(try ShowCardsMessage(from: decoder))
        case "muck_cards": self = .muckCards(try MuckCardsMessage(from: decoder))
        case "visibility": self = .visibility(try VisibilityMessage(from: decoder))
        case "host_pause": self = .hostPause(try HostPauseMessage(from: decoder))
        case "host_bot": self = .hostBot(try HostBotMessage(from: decoder))
        case "host_kick": self = .hostKick(try HostKickMessage(from: decoder))
        case "run_it_twice_vote": self = .runItTwiceVote(try RunItTwiceVoteMessage(from: decoder))
        case "rabbit_hunt": self = .rabbitHunt(try RabbitHuntMessage(from: decoder))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .tag, in: try decoder.container(keyedBy: TagKey.self),
                debugDescription: "not a ClientMessage: \(tag)")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        switch self {
        case let .joinTable(message): try message.encode(to: encoder)
        case let .leaveTable(message): try message.encode(to: encoder)
        case let .sit(message): try message.encode(to: encoder)
        case let .sitOut(message): try message.encode(to: encoder)
        case let .sitOutNextBB(message): try message.encode(to: encoder)
        case let .sitIn(message): try message.encode(to: encoder)
        case let .rebuy(message): try message.encode(to: encoder)
        case let .setAutoRebuy(message): try message.encode(to: encoder)
        case let .act(message): try message.encode(to: encoder)
        case let .refresh(message): try message.encode(to: encoder)
        case let .react(message): try message.encode(to: encoder)
        case let .showCards(message): try message.encode(to: encoder)
        case let .muckCards(message): try message.encode(to: encoder)
        case let .visibility(message): try message.encode(to: encoder)
        case let .hostPause(message): try message.encode(to: encoder)
        case let .hostBot(message): try message.encode(to: encoder)
        case let .hostKick(message): try message.encode(to: encoder)
        case let .runItTwiceVote(message): try message.encode(to: encoder)
        case let .rabbitHunt(message): try message.encode(to: encoder)
        }
    }
}

/// Per-seat cash-table auto-top-up mode (P13.3).
///
/// A value this build does not know decodes as itself.
public struct AutoRebuyMode: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let off = AutoRebuyMode(rawValue: "off")
    public static let belowThreshold = AutoRebuyMode(rawValue: "below_threshold")
    public static let fullStack = AutoRebuyMode(rawValue: "full_stack")

    /// The values this build knows, in the protocol's order.
    public static let known: [AutoRebuyMode] = [
        .off,
        .belowThreshold,
        .fullStack,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// Per-seat cash-table auto-top-up configuration (P13.3).
public struct AutoRebuyConfig: Codable, Sendable, Hashable {
    public var mode: AutoRebuyMode
    /// Desired stack in chips to top up to (defaults to table max_buy_in).
    public var target: Int?
    /// Trigger threshold in chips for `below_threshold` mode.
    public var threshold: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case target
        case threshold
    }

    public init(
        mode: AutoRebuyMode,
        target: Int? = nil,
        threshold: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.mode = mode
        self.target = target
        self.threshold = threshold
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case mode
        case target
        case threshold
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        mode = try container.decode(AutoRebuyMode.self, forKey: .mode)
        target = try container.decodeIfPresent(Int.self, forKey: .target)
        threshold = try container.decodeIfPresent(Int.self, forKey: .threshold)
        if container.contains(.target), try container.decodeNil(forKey: .target) { nulls.insert(.target) }
        if container.contains(.threshold), try container.decodeNil(forKey: .threshold) { nulls.insert(.threshold) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(mode, forKey: .mode)
        if let target { try container.encode(target, forKey: .target) } else if nulls.contains(.target) { try container.encodeNil(forKey: .target) }
        if let threshold { try container.encode(threshold, forKey: .threshold) } else if nulls.contains(.threshold) { try container.encodeNil(forKey: .threshold) }
    }
}

/// Per-board outcome in an opt-in private Run It Twice hand (P14.1, rule 14).
public struct HandRunResult: Codable, Sendable, Hashable {
    public var board: [Card]
    public var pots: [PotResult]
    public var winnings: [Int]

    public init(
        board: [Card],
        pots: [PotResult],
        winnings: [Int]
    ) {
        self.board = board
        self.pots = pots
        self.winnings = winnings
    }

    enum CodingKeys: String, CodingKey {
        case board
        case pots
        case winnings
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        board = try container.decode([Card].self, forKey: .board)
        pots = try container.decode([PotResult].self, forKey: .pots)
        winnings = try container.decode([Int].self, forKey: .winnings)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(board, forKey: .board)
        try container.encode(pots, forKey: .pots)
        try container.encode(winnings, forKey: .winnings)
    }
}

/// Active unanimous Run It Twice consent prompt during a pre-river all-in (P14.1).
public struct RunItTwiceVote: Codable, Sendable, Hashable {
    /// Seats eligible to vote.
    public var seats: [Int]
    /// Seats that have already accepted.
    public var accepted: [Int]
    /// Whole seconds since the epoch when the prompt expires (defaults to single board).
    public var deadline: Int
    /// True when the viewer is an eligible voter who has not yet voted.
    public var canVote: Bool

    public init(
        seats: [Int],
        accepted: [Int],
        deadline: Int,
        canVote: Bool
    ) {
        self.seats = seats
        self.accepted = accepted
        self.deadline = deadline
        self.canVote = canVote
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case accepted
        case deadline
        case canVote = "can_vote"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seats = try container.decode([Int].self, forKey: .seats)
        accepted = try container.decode([Int].self, forKey: .accepted)
        deadline = try container.decode(Int.self, forKey: .deadline)
        canVote = try container.decode(Bool.self, forKey: .canVote)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seats, forKey: .seats)
        try container.encode(accepted, forKey: .accepted)
        try container.encode(deadline, forKey: .deadline)
        try container.encode(canVote, forKey: .canVote)
    }
}

/// Opt-in post-fold next-street board reveal on a private table (P14.1, rule 14.4).
public struct RabbitHuntReveal: Codable, Sendable, Hashable {
    public var street: Street
    public var cards: [Card]

    public init(
        street: Street,
        cards: [Card]
    ) {
        self.street = street
        self.cards = cards
    }

    enum CodingKeys: String, CodingKey {
        case street
        case cards
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        street = try container.decode(Street.self, forKey: .street)
        cards = try container.decode([Card].self, forKey: .cards)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(street, forKey: .street)
        try container.encode(cards, forKey: .cards)
    }
}

/// A focused basic-strategy drill category (P10.6).
///
/// A value this build does not know decodes as itself.
public struct DrillKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let preflopOpen = DrillKind(rawValue: "preflop_open")
    public static let facing3bet = DrillKind(rawValue: "facing_3bet")
    public static let shortStack = DrillKind(rawValue: "short_stack")
    public static let riverBluffCatch = DrillKind(rawValue: "river_bluff_catch")

    /// The values this build knows, in the protocol's order.
    public static let known: [DrillKind] = [
        .preflopOpen,
        .facing3bet,
        .shortStack,
        .riverBluffCatch,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// How a practice table's current hand was set up (P8.6, P10.6).
///
/// A value this build does not know decodes as itself.
public struct SetupKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let replay = SetupKind(rawValue: "replay")
    public static let drill = SetupKind(rawValue: "drill")

    /// The values this build knows, in the protocol's order.
    public static let known: [SetupKind] = [
        .replay,
        .drill,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// Metadata for a set-up practice hand or focused drill (P8.6, P10.6).
public struct PracticeSetup: Codable, Sendable, Hashable {
    public var kind: SetupKind
    /// Short human-readable label, e.g. "Set-up hand" or "Preflop Opening & Limpers".
    public var label: String
    /// Set when `kind` is `drill`.
    public var drill: DrillKind?
    /// Set when `kind` is `replay`: the finished hand id this spot came from.
    public var sourceHandID: String?
    /// Set when `kind` is `replay`: the action index replayed from.
    public var sourceActionIndex: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case drill
        case sourceHandID
        case sourceActionIndex
    }

    public init(
        kind: SetupKind,
        label: String,
        drill: DrillKind? = nil,
        sourceHandID: String? = nil,
        sourceActionIndex: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.kind = kind
        self.label = label
        self.drill = drill
        self.sourceHandID = sourceHandID
        self.sourceActionIndex = sourceActionIndex
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case label
        case drill
        case sourceHandID = "source_hand_id"
        case sourceActionIndex = "source_action_index"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(SetupKind.self, forKey: .kind)
        label = try container.decode(String.self, forKey: .label)
        drill = try container.decodeIfPresent(DrillKind.self, forKey: .drill)
        sourceHandID = try container.decodeIfPresent(String.self, forKey: .sourceHandID)
        sourceActionIndex = try container.decodeIfPresent(Int.self, forKey: .sourceActionIndex)
        if container.contains(.drill), try container.decodeNil(forKey: .drill) { nulls.insert(.drill) }
        if container.contains(.sourceHandID), try container.decodeNil(forKey: .sourceHandID) { nulls.insert(.sourceHandID) }
        if container.contains(.sourceActionIndex), try container.decodeNil(forKey: .sourceActionIndex) { nulls.insert(.sourceActionIndex) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(label, forKey: .label)
        if let drill { try container.encode(drill, forKey: .drill) } else if nulls.contains(.drill) { try container.encodeNil(forKey: .drill) }
        if let sourceHandID { try container.encode(sourceHandID, forKey: .sourceHandID) } else if nulls.contains(.sourceHandID) { try container.encodeNil(forKey: .sourceHandID) }
        if let sourceActionIndex { try container.encode(sourceActionIndex, forKey: .sourceActionIndex) } else if nulls.contains(.sourceActionIndex) { try container.encodeNil(forKey: .sourceActionIndex) }
    }
}

/// One action in a bot's strategy distribution for a decision (P8.6, P10.6).
public struct CoachAction: Codable, Sendable, Hashable {
    public var action: ActionKind
    /// Street total for a bet or raise, null for fold, check or call.
    public var amount: Int?
    /// Plain-English label, e.g. "Raise to 250" or "Fold".
    public var label: String
    /// Share of the time the bot takes this action (0 to 1).
    public var probability: Double

    public init(
        action: ActionKind,
        amount: Int? = nil,
        label: String,
        probability: Double
    ) {
        self.action = action
        self.amount = amount
        self.label = label
        self.probability = probability
    }

    enum CodingKeys: String, CodingKey {
        case action
        case amount
        case label
        case probability
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        action = try container.decode(ActionKind.self, forKey: .action)
        amount = try container.decodeIfPresent(Int.self, forKey: .amount)
        label = try container.decode(String.self, forKey: .label)
        probability = try container.decode(Double.self, forKey: .probability)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(action, forKey: .action)
        if let amount { try container.encode(amount, forKey: .amount) } else { try container.encodeNil(forKey: .amount) }
        try container.encode(label, forKey: .label)
        try container.encode(probability, forKey: .probability)
    }
}

/// What a trained champion plays at a decision, framed honestly as that bot's play (D-7).
public struct CoachBotMix: Codable, Sendable, Hashable {
    /// Bot kind, e.g. "hard".
    public var bot: String
    /// Bot display name, e.g. "RiverMind Hard".
    public var label: String
    /// Champion name from the model registry.
    public var champion: String
    /// Repository path to the published evaluation (`docs/evaluations/….md`), or null.
    public var report: String?
    /// Effective stack depths in big blinds this model was trained on.
    public var trainedDepths: [Int]
    /// The trained depth tree/graph chosen for this decision.
    public var depthUsed: Int
    /// True when stacks, off-tree bet sizes, re-entry or bucket fallback make the mix approximate.
    public var approximate: Bool
    /// Plain-English notes explaining any approximation or caveat.
    public var notes: [String]
    /// Action probabilities summing to 1, or empty when no trained strategy covers this spot.
    public var actions: [CoachAction]
    /// Why `actions` is empty, when no trained strategy covers this spot.
    public var unavailableReason: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case unavailableReason
    }

    public init(
        bot: String,
        label: String,
        champion: String,
        report: String? = nil,
        trainedDepths: [Int],
        depthUsed: Int,
        approximate: Bool,
        notes: [String],
        actions: [CoachAction],
        unavailableReason: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.bot = bot
        self.label = label
        self.champion = champion
        self.report = report
        self.trainedDepths = trainedDepths
        self.depthUsed = depthUsed
        self.approximate = approximate
        self.notes = notes
        self.actions = actions
        self.unavailableReason = unavailableReason
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case bot
        case label
        case champion
        case report
        case trainedDepths = "trained_depths"
        case depthUsed = "depth_used"
        case approximate
        case notes
        case actions
        case unavailableReason = "unavailable_reason"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        bot = try container.decode(String.self, forKey: .bot)
        label = try container.decode(String.self, forKey: .label)
        champion = try container.decode(String.self, forKey: .champion)
        report = try container.decodeIfPresent(String.self, forKey: .report)
        trainedDepths = try container.decode([Int].self, forKey: .trainedDepths)
        depthUsed = try container.decode(Int.self, forKey: .depthUsed)
        approximate = try container.decode(Bool.self, forKey: .approximate)
        notes = try container.decode([String].self, forKey: .notes)
        actions = try container.decode([CoachAction].self, forKey: .actions)
        unavailableReason = try container.decodeIfPresent(String.self, forKey: .unavailableReason)
        if container.contains(.unavailableReason), try container.decodeNil(forKey: .unavailableReason) { nulls.insert(.unavailableReason) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(bot, forKey: .bot)
        try container.encode(label, forKey: .label)
        try container.encode(champion, forKey: .champion)
        if let report { try container.encode(report, forKey: .report) } else { try container.encodeNil(forKey: .report) }
        try container.encode(trainedDepths, forKey: .trainedDepths)
        try container.encode(depthUsed, forKey: .depthUsed)
        try container.encode(approximate, forKey: .approximate)
        try container.encode(notes, forKey: .notes)
        try container.encode(actions, forKey: .actions)
        if let unavailableReason { try container.encode(unavailableReason, forKey: .unavailableReason) } else if nulls.contains(.unavailableReason) { try container.encodeNil(forKey: .unavailableReason) }
    }
}

/// Alignment between the player's action and the bot / basic strategy (never an infallible oracle, D-7).
///
/// A value this build does not know decodes as itself.
public struct CoachRating: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let solid = CoachRating(rawValue: "solid")
    public static let mixed = CoachRating(rawValue: "mixed")
    public static let unusual = CoachRating(rawValue: "unusual")

    /// The values this build knows, in the protocol's order.
    public static let known: [CoachRating] = [
        .solid,
        .mixed,
        .unusual,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// Comparison of a player's chosen action against RiverMind Hard and basic strategy (P10.6).
public struct CoachVerdict: Codable, Sendable, Hashable {
    public var action: ActionKind
    public var amount: Int?
    public var label: String
    public var rating: CoachRating
    /// One-sentence plain-English comparison.
    public var summary: String
    /// Share of the time RiverMind Hard plays this action family, or null when unavailable.
    public var chosenProbability: Double?

    public init(
        action: ActionKind,
        amount: Int? = nil,
        label: String,
        rating: CoachRating,
        summary: String,
        chosenProbability: Double? = nil
    ) {
        self.action = action
        self.amount = amount
        self.label = label
        self.rating = rating
        self.summary = summary
        self.chosenProbability = chosenProbability
    }

    enum CodingKeys: String, CodingKey {
        case action
        case amount
        case label
        case rating
        case summary
        case chosenProbability = "chosen_probability"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        action = try container.decode(ActionKind.self, forKey: .action)
        amount = try container.decodeIfPresent(Int.self, forKey: .amount)
        label = try container.decode(String.self, forKey: .label)
        rating = try container.decode(CoachRating.self, forKey: .rating)
        summary = try container.decode(String.self, forKey: .summary)
        chosenProbability = try container.decodeIfPresent(Double.self, forKey: .chosenProbability)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(action, forKey: .action)
        if let amount { try container.encode(amount, forKey: .amount) } else { try container.encodeNil(forKey: .amount) }
        try container.encode(label, forKey: .label)
        try container.encode(rating, forKey: .rating)
        try container.encode(summary, forKey: .summary)
        if let chosenProbability { try container.encode(chosenProbability, forKey: .chosenProbability) } else { try container.encodeNil(forKey: .chosenProbability) }
    }
}

/// Strategy coaching for one decision from the viewer's own cards and public actions alone (P8.6, P10.6).
public struct CoachAdvice: Codable, Sendable, Hashable {
    /// Index in the hand's actions array, or null for a live pre-action hint.
    public var actionIndex: Int?
    public var street: Street
    /// Viewer's table position, e.g. "Button (SB)", "Big Blind", "Cutoff".
    public var position: String
    /// Effective stack in big blinds.
    public var effectiveBB: Double
    public var pot: Int
    /// Chips required to call; 0 when checking is legal.
    public var toCall: Int
    /// Pot odds required to call as a percentage (0 to 100), or null when `to_call` is 0.
    public var potOddsPct: Double?
    /// Post-flop hand strength against a random hand as a percentage (0 to 100), or null pre-flop.
    public var equityPct: Double?
    /// Concise description of the viewer's hand, e.g. "AKs" or "top pair".
    public var handLabel: String
    /// Plain-English fundamental strategy points for this spot.
    public var principles: [String]
    /// RiverMind Hard's strategy mix for this format, or null when no champion is loaded for this table size.
    public var bot: CoachBotMix?
    /// Present when evaluating a decision the viewer already made.
    public var verdict: CoachVerdict?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case verdict
    }

    public init(
        actionIndex: Int? = nil,
        street: Street,
        position: String,
        effectiveBB: Double,
        pot: Int,
        toCall: Int,
        potOddsPct: Double? = nil,
        equityPct: Double? = nil,
        handLabel: String,
        principles: [String],
        bot: CoachBotMix? = nil,
        verdict: CoachVerdict? = nil,
        nulls: Set<Null> = []
    ) {
        self.actionIndex = actionIndex
        self.street = street
        self.position = position
        self.effectiveBB = effectiveBB
        self.pot = pot
        self.toCall = toCall
        self.potOddsPct = potOddsPct
        self.equityPct = equityPct
        self.handLabel = handLabel
        self.principles = principles
        self.bot = bot
        self.verdict = verdict
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case actionIndex = "action_index"
        case street
        case position
        case effectiveBB = "effective_bb"
        case pot
        case toCall = "to_call"
        case potOddsPct = "pot_odds_pct"
        case equityPct = "equity_pct"
        case handLabel = "hand_label"
        case principles
        case bot
        case verdict
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        actionIndex = try container.decodeIfPresent(Int.self, forKey: .actionIndex)
        street = try container.decode(Street.self, forKey: .street)
        position = try container.decode(String.self, forKey: .position)
        effectiveBB = try container.decode(Double.self, forKey: .effectiveBB)
        pot = try container.decode(Int.self, forKey: .pot)
        toCall = try container.decode(Int.self, forKey: .toCall)
        potOddsPct = try container.decodeIfPresent(Double.self, forKey: .potOddsPct)
        equityPct = try container.decodeIfPresent(Double.self, forKey: .equityPct)
        handLabel = try container.decode(String.self, forKey: .handLabel)
        principles = try container.decode([String].self, forKey: .principles)
        bot = try container.decodeIfPresent(CoachBotMix.self, forKey: .bot)
        verdict = try container.decodeIfPresent(CoachVerdict.self, forKey: .verdict)
        if container.contains(.verdict), try container.decodeNil(forKey: .verdict) { nulls.insert(.verdict) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let actionIndex { try container.encode(actionIndex, forKey: .actionIndex) } else { try container.encodeNil(forKey: .actionIndex) }
        try container.encode(street, forKey: .street)
        try container.encode(position, forKey: .position)
        try container.encode(effectiveBB, forKey: .effectiveBB)
        try container.encode(pot, forKey: .pot)
        try container.encode(toCall, forKey: .toCall)
        if let potOddsPct { try container.encode(potOddsPct, forKey: .potOddsPct) } else { try container.encodeNil(forKey: .potOddsPct) }
        if let equityPct { try container.encode(equityPct, forKey: .equityPct) } else { try container.encodeNil(forKey: .equityPct) }
        try container.encode(handLabel, forKey: .handLabel)
        try container.encode(principles, forKey: .principles)
        if let bot { try container.encode(bot, forKey: .bot) } else { try container.encodeNil(forKey: .bot) }
        if let verdict { try container.encode(verdict, forKey: .verdict) } else if nulls.contains(.verdict) { try container.encodeNil(forKey: .verdict) }
    }
}

/// `GET /api/hands/{hand_id}/coach`: coaching for the viewer's decisions in a finished hand (P8.6, P10.6).
public struct HandCoachResponse: Codable, Sendable, Hashable {
    public var handID: String
    /// True when "Play it again from here" is available for this hand (heads-up hands).
    public var canReplayFromHere: Bool
    /// Coaching entries for the viewer's own decisions, in action order.
    public var decisions: [CoachAdvice]

    public init(
        handID: String,
        canReplayFromHere: Bool,
        decisions: [CoachAdvice]
    ) {
        self.handID = handID
        self.canReplayFromHere = canReplayFromHere
        self.decisions = decisions
    }

    enum CodingKeys: String, CodingKey {
        case handID = "hand_id"
        case canReplayFromHere = "can_replay_from_here"
        case decisions
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        handID = try container.decode(String.self, forKey: .handID)
        canReplayFromHere = try container.decode(Bool.self, forKey: .canReplayFromHere)
        decisions = try container.decode([CoachAdvice].self, forKey: .decisions)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(handID, forKey: .handID)
        try container.encode(canReplayFromHere, forKey: .canReplayFromHere)
        try container.encode(decisions, forKey: .decisions)
    }
}

/// `POST /api/practice/coach`: live practice-table coach request (practice tables only, P10.6).
public struct PracticeCoachRequest: Codable, Sendable, Hashable {
    public var tableID: String
    /// Action index in the current/last hand for post-action feedback; omit for a live turn hint.
    public var actionIndex: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case actionIndex
    }

    public init(
        tableID: String,
        actionIndex: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.actionIndex = actionIndex
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case actionIndex = "action_index"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        actionIndex = try container.decodeIfPresent(Int.self, forKey: .actionIndex)
        if container.contains(.actionIndex), try container.decodeNil(forKey: .actionIndex) { nulls.insert(.actionIndex) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        if let actionIndex { try container.encode(actionIndex, forKey: .actionIndex) } else if nulls.contains(.actionIndex) { try container.encodeNil(forKey: .actionIndex) }
    }
}

/// `POST /api/practice/setup`: start a set-up practice hand from a replay decision or a focused drill (P8.6, P10.6).
public struct PracticeSetupRequest: Codable, Sendable, Hashable {
    public var kind: SetupKind
    /// Bot opponent (must play heads-up); defaults to RiverMind Hard when loaded, else RiverMind Easy.
    public var bot: String?
    /// Finished hand id (required when `kind` is `replay`).
    public var handID: String?
    /// Viewer's decision action index (required when `kind` is `replay`).
    public var actionIndex: Int?
    /// Focused drill category (required when `kind` is `drill`).
    public var drill: DrillKind?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case bot
        case handID
        case actionIndex
        case drill
    }

    public init(
        kind: SetupKind,
        bot: String? = nil,
        handID: String? = nil,
        actionIndex: Int? = nil,
        drill: DrillKind? = nil,
        nulls: Set<Null> = []
    ) {
        self.kind = kind
        self.bot = bot
        self.handID = handID
        self.actionIndex = actionIndex
        self.drill = drill
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case bot
        case handID = "hand_id"
        case actionIndex = "action_index"
        case drill
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(SetupKind.self, forKey: .kind)
        bot = try container.decodeIfPresent(String.self, forKey: .bot)
        handID = try container.decodeIfPresent(String.self, forKey: .handID)
        actionIndex = try container.decodeIfPresent(Int.self, forKey: .actionIndex)
        drill = try container.decodeIfPresent(DrillKind.self, forKey: .drill)
        if container.contains(.bot), try container.decodeNil(forKey: .bot) { nulls.insert(.bot) }
        if container.contains(.handID), try container.decodeNil(forKey: .handID) { nulls.insert(.handID) }
        if container.contains(.actionIndex), try container.decodeNil(forKey: .actionIndex) { nulls.insert(.actionIndex) }
        if container.contains(.drill), try container.decodeNil(forKey: .drill) { nulls.insert(.drill) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        if let bot { try container.encode(bot, forKey: .bot) } else if nulls.contains(.bot) { try container.encodeNil(forKey: .bot) }
        if let handID { try container.encode(handID, forKey: .handID) } else if nulls.contains(.handID) { try container.encodeNil(forKey: .handID) }
        if let actionIndex { try container.encode(actionIndex, forKey: .actionIndex) } else if nulls.contains(.actionIndex) { try container.encodeNil(forKey: .actionIndex) }
        if let drill { try container.encode(drill, forKey: .drill) } else if nulls.contains(.drill) { try container.encodeNil(forKey: .drill) }
    }
}

/// `GET /api/config`.
public struct ConfigResponse: Codable, Sendable, Hashable {
    public var protocolVersion: Int
    public var bots: [BotOption]
    public var seatCounts: [Int]
    public var stakes: [Stakes]
    /// The preset reactions, in the order to offer them.
    public var reactions: [ReactionOption]
    /// The chips `POST /api/practice` gives, and gives again whenever the guest runs out.
    public var practiceStack: Int?
    /// The oldest build of the iPhone app (its `CFBundleVersion`) this server still
    /// serves (P5D.11). An older build asks to be updated instead of playing. Pages ignore it.
    public var oldestAppBuild: Int?
    /// The sign-in providers this server offers (P11.1): `google`, and `apple` for the
    /// iPhone app (D-42), or none where no client is configured. Pages offer Google alone.
    /// Guests play without signing in either way.
    public var signIn: [SignInProvider]?
    /// Play-chip buy-ins a Sit-and-Go may have, 0 (free) first (P11.6).
    public var tournamentBuyIns: [Int]?
    /// Level lengths a Sit-and-Go may have, in seconds (P11.6).
    public var tournamentLevelSeconds: [Int]?
    /// Field sizes a multi-table tournament may have (P11.6).
    public var tournamentFields: [Int]?

    public init(
        protocolVersion: Int,
        bots: [BotOption],
        seatCounts: [Int],
        stakes: [Stakes],
        reactions: [ReactionOption],
        practiceStack: Int? = nil,
        oldestAppBuild: Int? = nil,
        signIn: [SignInProvider]? = nil,
        tournamentBuyIns: [Int]? = nil,
        tournamentLevelSeconds: [Int]? = nil,
        tournamentFields: [Int]? = nil
    ) {
        self.protocolVersion = protocolVersion
        self.bots = bots
        self.seatCounts = seatCounts
        self.stakes = stakes
        self.reactions = reactions
        self.practiceStack = practiceStack
        self.oldestAppBuild = oldestAppBuild
        self.signIn = signIn
        self.tournamentBuyIns = tournamentBuyIns
        self.tournamentLevelSeconds = tournamentLevelSeconds
        self.tournamentFields = tournamentFields
    }

    enum CodingKeys: String, CodingKey {
        case protocolVersion = "protocol"
        case bots
        case seatCounts = "seat_counts"
        case stakes
        case reactions
        case practiceStack = "practice_stack"
        case oldestAppBuild = "oldest_app_build"
        case signIn = "sign_in"
        case tournamentBuyIns = "tournament_buy_ins"
        case tournamentLevelSeconds = "tournament_level_seconds"
        case tournamentFields = "tournament_fields"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        protocolVersion = try container.decode(Int.self, forKey: .protocolVersion)
        bots = try container.decode([BotOption].self, forKey: .bots)
        seatCounts = try container.decode([Int].self, forKey: .seatCounts)
        stakes = try container.decode([Stakes].self, forKey: .stakes)
        reactions = try container.decode([ReactionOption].self, forKey: .reactions)
        practiceStack = try container.decodeIfPresent(Int.self, forKey: .practiceStack)
        oldestAppBuild = try container.decodeIfPresent(Int.self, forKey: .oldestAppBuild)
        signIn = try container.decodeIfPresent([SignInProvider].self, forKey: .signIn)
        tournamentBuyIns = try container.decodeIfPresent([Int].self, forKey: .tournamentBuyIns)
        tournamentLevelSeconds = try container.decodeIfPresent([Int].self, forKey: .tournamentLevelSeconds)
        tournamentFields = try container.decodeIfPresent([Int].self, forKey: .tournamentFields)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(protocolVersion, forKey: .protocolVersion)
        try container.encode(bots, forKey: .bots)
        try container.encode(seatCounts, forKey: .seatCounts)
        try container.encode(stakes, forKey: .stakes)
        try container.encode(reactions, forKey: .reactions)
        try container.encodeIfPresent(practiceStack, forKey: .practiceStack)
        try container.encodeIfPresent(oldestAppBuild, forKey: .oldestAppBuild)
        try container.encodeIfPresent(signIn, forKey: .signIn)
        try container.encodeIfPresent(tournamentBuyIns, forKey: .tournamentBuyIns)
        try container.encodeIfPresent(tournamentLevelSeconds, forKey: .tournamentLevelSeconds)
        try container.encodeIfPresent(tournamentFields, forKey: .tournamentFields)
    }
}

/// A way to sign in (P11.1).
///
/// A value this build does not know decodes as itself.
public struct SignInProvider: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let google = SignInProvider(rawValue: "google")
    public static let apple = SignInProvider(rawValue: "apple")

    /// The values this build knows, in the protocol's order.
    public static let known: [SignInProvider] = [
        .google,
        .apple,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A hand's deal, committed and opened (P7.9, `src/lib/deal.ts`): each leaf is the
/// SHA-256 of `rivermind-deal-v1:{place}:{card}:{salt}` for one of the deck's 52
/// places, and the commitment the SHA-256 of the 52 leaves joined by `:`, all hex.
public struct DealProof: Codable, Sendable, Hashable {
    /// What the table showed while the hand was played.
    public var commitment: String
    public var leaves: [String]
    /// The places the viewer may see: their cards, the board dealt and the hands shown.
    public var opened: [DealOpening]

    public init(
        commitment: String,
        leaves: [String],
        opened: [DealOpening]
    ) {
        self.commitment = commitment
        self.leaves = leaves
        self.opened = opened
    }

    enum CodingKeys: String, CodingKey {
        case commitment
        case leaves
        case opened
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        commitment = try container.decode(String.self, forKey: .commitment)
        leaves = try container.decode([String].self, forKey: .leaves)
        opened = try container.decode([DealOpening].self, forKey: .opened)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(commitment, forKey: .commitment)
        try container.encode(leaves, forKey: .leaves)
        try container.encode(opened, forKey: .opened)
    }
}

/// One place of the deck, opened: its card, such as `As`, and its salt.
public struct DealOpening: Codable, Sendable, Hashable {
    public var place: Int
    public var card: String
    public var salt: String

    public init(
        place: Int,
        card: String,
        salt: String
    ) {
        self.place = place
        self.card = card
        self.salt = salt
    }

    enum CodingKeys: String, CodingKey {
        case place
        case card
        case salt
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        place = try container.decode(Int.self, forKey: .place)
        card = try container.decode(String.self, forKey: .card)
        salt = try container.decode(String.self, forKey: .salt)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(place, forKey: .place)
        try container.encode(card, forKey: .card)
        try container.encode(salt, forKey: .salt)
    }
}

/// Stable codes clients branch on.
///
/// A value this build does not know decodes as itself.
public struct ErrorCode: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let badRequest = ErrorCode(rawValue: "bad_request")
    public static let unauthorized = ErrorCode(rawValue: "unauthorized")
    public static let stale = ErrorCode(rawValue: "stale")
    public static let illegalAction = ErrorCode(rawValue: "illegal_action")
    public static let notYourTurn = ErrorCode(rawValue: "not_your_turn")
    public static let handOver = ErrorCode(rawValue: "hand_over")
    public static let handInProgress = ErrorCode(rawValue: "hand_in_progress")
    public static let unknownTable = ErrorCode(rawValue: "unknown_table")
    public static let unknownSeat = ErrorCode(rawValue: "unknown_seat")
    public static let seatTaken = ErrorCode(rawValue: "seat_taken")
    public static let alreadySeated = ErrorCode(rawValue: "already_seated")
    public static let notSeated = ErrorCode(rawValue: "not_seated")
    public static let badBuyIn = ErrorCode(rawValue: "bad_buy_in")
    public static let notSubscribed = ErrorCode(rawValue: "not_subscribed")
    public static let insufficientChips = ErrorCode(rawValue: "insufficient_chips")
    public static let rateLimited = ErrorCode(rawValue: "rate_limited")

    /// The values this build knows, in the protocol's order.
    public static let known: [ErrorCode] = [
        .badRequest,
        .unauthorized,
        .stale,
        .illegalAction,
        .notYourTurn,
        .handOver,
        .handInProgress,
        .unknownTable,
        .unknownSeat,
        .seatTaken,
        .alreadySeated,
        .notSeated,
        .badBuyIn,
        .notSubscribed,
        .insufficientChips,
        .rateLimited,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A refused message. The table and the view are unchanged.
public struct ErrorMessage: Codable, Sendable, Hashable {
    public static let type = "error"

    public var code: ErrorCode
    public var message: String
    public var tableID: String?

    public init(
        code: ErrorCode,
        message: String,
        tableID: String? = nil
    ) {
        self.code = code
        self.message = message
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case code
        case message
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        code = try container.decode(ErrorCode.self, forKey: .code)
        message = try container.decode(String.self, forKey: .message)
        tableID = try container.decodeIfPresent(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(code, forKey: .code)
        try container.encode(message, forKey: .message)
        if let tableID { try container.encode(tableID, forKey: .tableID) } else { try container.encodeNil(forKey: .tableID) }
    }
}

/// What a `TableEvent` reports. The fields it sets are listed per kind.
///
/// A value this build does not know decodes as itself.
public struct EventKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let seated = EventKind(rawValue: "seated")
    public static let left = EventKind(rawValue: "left")
    public static let leaving = EventKind(rawValue: "leaving")
    public static let satOut = EventKind(rawValue: "sat_out")
    public static let sittingOutNext = EventKind(rawValue: "sitting_out_next")
    public static let sittingOutNextBB = EventKind(rawValue: "sitting_out_next_bb")
    public static let satIn = EventKind(rawValue: "sat_in")
    public static let rebuyPending = EventKind(rawValue: "rebuy_pending")
    public static let rebought = EventKind(rawValue: "rebought")
    public static let rebuyDropped = EventKind(rawValue: "rebuy_dropped")
    public static let autoRebuy = EventKind(rawValue: "auto_rebuy")
    public static let connected = EventKind(rawValue: "connected")
    public static let disconnected = EventKind(rawValue: "disconnected")
    public static let handStarted = EventKind(rawValue: "hand_started")
    public static let turn = EventKind(rawValue: "turn")
    public static let timedOut = EventKind(rawValue: "timed_out")
    public static let action = EventKind(rawValue: "action")
    public static let board = EventKind(rawValue: "board")
    public static let handEnded = EventKind(rawValue: "hand_ended")
    public static let reserved = EventKind(rawValue: "reserved")
    public static let reservationEnded = EventKind(rawValue: "reservation_ended")
    public static let waitlist = EventKind(rawValue: "waitlist")
    public static let cardsShown = EventKind(rawValue: "cards_shown")
    public static let cardsMucked = EventKind(rawValue: "cards_mucked")
    public static let level = EventKind(rawValue: "level")
    public static let eliminated = EventKind(rawValue: "eliminated")
    public static let tournamentFinished = EventKind(rawValue: "tournament_finished")
    public static let tournamentMoved = EventKind(rawValue: "tournament_moved")
    public static let tablePaused = EventKind(rawValue: "table_paused")
    public static let hostChanged = EventKind(rawValue: "host_changed")
    public static let runItTwicePrompt = EventKind(rawValue: "run_it_twice_prompt")
    public static let runItTwiceVote = EventKind(rawValue: "run_it_twice_vote")
    public static let runItTwiceResolved = EventKind(rawValue: "run_it_twice_resolved")
    public static let rabbitHunt = EventKind(rawValue: "rabbit_hunt")

    /// The values this build knows, in the protocol's order.
    public static let known: [EventKind] = [
        .seated,
        .left,
        .leaving,
        .satOut,
        .sittingOutNext,
        .sittingOutNextBB,
        .satIn,
        .rebuyPending,
        .rebought,
        .rebuyDropped,
        .autoRebuy,
        .connected,
        .disconnected,
        .handStarted,
        .turn,
        .timedOut,
        .action,
        .board,
        .handEnded,
        .reserved,
        .reservationEnded,
        .waitlist,
        .cardsShown,
        .cardsMucked,
        .level,
        .eliminated,
        .tournamentFinished,
        .tournamentMoved,
        .tablePaused,
        .hostChanged,
        .runItTwicePrompt,
        .runItTwiceVote,
        .runItTwiceResolved,
        .rabbitHunt,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `GET /api/hands/{hand_id}`: a hand the viewer played, with every card they may see.
public struct HandDetail: Codable, Sendable, Hashable {
    public var hand: HandSummary
    public var button: Int
    public var seats: [HandSeat]
    public var posts: [Post]
    public var actions: [ActionRecord]
    public var pots: [PotResult]
    public var uncalled: Uncalled?
    /// The readable hand history, as the viewer may see it.
    public var text: String
    /// The deal's proof (P7.9), for a hand dealt with a commitment.
    public var deal: DealProof?
    /// Second board when Run It Twice ran on a private table (P14.1).
    public var secondBoard: [Card]?
    /// Per-board breakdown when Run It Twice ran on a private table (P14.1).
    public var runs: [HandRunResult]?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case deal
        case secondBoard
        case runs
    }

    public init(
        hand: HandSummary,
        button: Int,
        seats: [HandSeat],
        posts: [Post],
        actions: [ActionRecord],
        pots: [PotResult],
        uncalled: Uncalled? = nil,
        text: String,
        deal: DealProof? = nil,
        secondBoard: [Card]? = nil,
        runs: [HandRunResult]? = nil,
        nulls: Set<Null> = []
    ) {
        self.hand = hand
        self.button = button
        self.seats = seats
        self.posts = posts
        self.actions = actions
        self.pots = pots
        self.uncalled = uncalled
        self.text = text
        self.deal = deal
        self.secondBoard = secondBoard
        self.runs = runs
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case hand
        case button
        case seats
        case posts
        case actions
        case pots
        case uncalled
        case text
        case deal
        case secondBoard = "second_board"
        case runs
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        hand = try container.decode(HandSummary.self, forKey: .hand)
        button = try container.decode(Int.self, forKey: .button)
        seats = try container.decode([HandSeat].self, forKey: .seats)
        posts = try container.decode([Post].self, forKey: .posts)
        actions = try container.decode([ActionRecord].self, forKey: .actions)
        pots = try container.decode([PotResult].self, forKey: .pots)
        uncalled = try container.decodeIfPresent(Uncalled.self, forKey: .uncalled)
        text = try container.decode(String.self, forKey: .text)
        deal = try container.decodeIfPresent(DealProof.self, forKey: .deal)
        secondBoard = try container.decodeIfPresent([Card].self, forKey: .secondBoard)
        runs = try container.decodeIfPresent([HandRunResult].self, forKey: .runs)
        if container.contains(.deal), try container.decodeNil(forKey: .deal) { nulls.insert(.deal) }
        if container.contains(.secondBoard), try container.decodeNil(forKey: .secondBoard) { nulls.insert(.secondBoard) }
        if container.contains(.runs), try container.decodeNil(forKey: .runs) { nulls.insert(.runs) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(hand, forKey: .hand)
        try container.encode(button, forKey: .button)
        try container.encode(seats, forKey: .seats)
        try container.encode(posts, forKey: .posts)
        try container.encode(actions, forKey: .actions)
        try container.encode(pots, forKey: .pots)
        if let uncalled { try container.encode(uncalled, forKey: .uncalled) } else { try container.encodeNil(forKey: .uncalled) }
        try container.encode(text, forKey: .text)
        if let deal { try container.encode(deal, forKey: .deal) } else if nulls.contains(.deal) { try container.encodeNil(forKey: .deal) }
        if let secondBoard { try container.encode(secondBoard, forKey: .secondBoard) } else if nulls.contains(.secondBoard) { try container.encodeNil(forKey: .secondBoard) }
        if let runs { try container.encode(runs, forKey: .runs) } else if nulls.contains(.runs) { try container.encodeNil(forKey: .runs) }
    }
}

/// The current hand, or the last one until the next starts.
public struct HandInfo: Codable, Sendable, Hashable {
    public var handNo: Int
    public var button: Int
    public var smallBlindSeat: Int
    public var bigBlindSeat: Int
    public var street: Street
    public var board: [Card]
    /// Everything put in so far, including this street's bets.
    public var pot: Int
    public var currentBet: Int
    public var toAct: Int?
    public var posts: [Post]
    public var actions: [ActionRecord]
    /// Set once the hand is over.
    public var result: HandResult?
    /// The deal's commitment (P7.9), for a hand dealt with one: see `DealProof`.
    public var commitment: String?
    /// Second board when Run It Twice ran on a private table (P14.1).
    public var secondBoard: [Card]?
    /// Active unanimous Run It Twice consent prompt during an all-in before the river (P14.1).
    public var runItTwiceVote: RunItTwiceVote?
    /// Revealed next board street after an uncontested pre-river fold when Rabbit Hunting is enabled (P14.1).
    public var rabbitHunt: RabbitHuntReveal?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case commitment
        case secondBoard
        case runItTwiceVote
        case rabbitHunt
    }

    public init(
        handNo: Int,
        button: Int,
        smallBlindSeat: Int,
        bigBlindSeat: Int,
        street: Street,
        board: [Card],
        pot: Int,
        currentBet: Int,
        toAct: Int? = nil,
        posts: [Post],
        actions: [ActionRecord],
        result: HandResult? = nil,
        commitment: String? = nil,
        secondBoard: [Card]? = nil,
        runItTwiceVote: RunItTwiceVote? = nil,
        rabbitHunt: RabbitHuntReveal? = nil,
        nulls: Set<Null> = []
    ) {
        self.handNo = handNo
        self.button = button
        self.smallBlindSeat = smallBlindSeat
        self.bigBlindSeat = bigBlindSeat
        self.street = street
        self.board = board
        self.pot = pot
        self.currentBet = currentBet
        self.toAct = toAct
        self.posts = posts
        self.actions = actions
        self.result = result
        self.commitment = commitment
        self.secondBoard = secondBoard
        self.runItTwiceVote = runItTwiceVote
        self.rabbitHunt = rabbitHunt
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case handNo = "hand_no"
        case button
        case smallBlindSeat = "small_blind_seat"
        case bigBlindSeat = "big_blind_seat"
        case street
        case board
        case pot
        case currentBet = "current_bet"
        case toAct = "to_act"
        case posts
        case actions
        case result
        case commitment
        case secondBoard = "second_board"
        case runItTwiceVote = "run_it_twice_vote"
        case rabbitHunt = "rabbit_hunt"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        handNo = try container.decode(Int.self, forKey: .handNo)
        button = try container.decode(Int.self, forKey: .button)
        smallBlindSeat = try container.decode(Int.self, forKey: .smallBlindSeat)
        bigBlindSeat = try container.decode(Int.self, forKey: .bigBlindSeat)
        street = try container.decode(Street.self, forKey: .street)
        board = try container.decode([Card].self, forKey: .board)
        pot = try container.decode(Int.self, forKey: .pot)
        currentBet = try container.decode(Int.self, forKey: .currentBet)
        toAct = try container.decodeIfPresent(Int.self, forKey: .toAct)
        posts = try container.decode([Post].self, forKey: .posts)
        actions = try container.decode([ActionRecord].self, forKey: .actions)
        result = try container.decodeIfPresent(HandResult.self, forKey: .result)
        commitment = try container.decodeIfPresent(String.self, forKey: .commitment)
        secondBoard = try container.decodeIfPresent([Card].self, forKey: .secondBoard)
        runItTwiceVote = try container.decodeIfPresent(RunItTwiceVote.self, forKey: .runItTwiceVote)
        rabbitHunt = try container.decodeIfPresent(RabbitHuntReveal.self, forKey: .rabbitHunt)
        if container.contains(.commitment), try container.decodeNil(forKey: .commitment) { nulls.insert(.commitment) }
        if container.contains(.secondBoard), try container.decodeNil(forKey: .secondBoard) { nulls.insert(.secondBoard) }
        if container.contains(.runItTwiceVote), try container.decodeNil(forKey: .runItTwiceVote) { nulls.insert(.runItTwiceVote) }
        if container.contains(.rabbitHunt), try container.decodeNil(forKey: .rabbitHunt) { nulls.insert(.rabbitHunt) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(handNo, forKey: .handNo)
        try container.encode(button, forKey: .button)
        try container.encode(smallBlindSeat, forKey: .smallBlindSeat)
        try container.encode(bigBlindSeat, forKey: .bigBlindSeat)
        try container.encode(street, forKey: .street)
        try container.encode(board, forKey: .board)
        try container.encode(pot, forKey: .pot)
        try container.encode(currentBet, forKey: .currentBet)
        if let toAct { try container.encode(toAct, forKey: .toAct) } else { try container.encodeNil(forKey: .toAct) }
        try container.encode(posts, forKey: .posts)
        try container.encode(actions, forKey: .actions)
        if let result { try container.encode(result, forKey: .result) } else { try container.encodeNil(forKey: .result) }
        if let commitment { try container.encode(commitment, forKey: .commitment) } else if nulls.contains(.commitment) { try container.encodeNil(forKey: .commitment) }
        if let secondBoard { try container.encode(secondBoard, forKey: .secondBoard) } else if nulls.contains(.secondBoard) { try container.encodeNil(forKey: .secondBoard) }
        if let runItTwiceVote { try container.encode(runItTwiceVote, forKey: .runItTwiceVote) } else if nulls.contains(.runItTwiceVote) { try container.encodeNil(forKey: .runItTwiceVote) }
        if let rabbitHunt { try container.encode(rabbitHunt, forKey: .rabbitHunt) } else if nulls.contains(.rabbitHunt) { try container.encodeNil(forKey: .rabbitHunt) }
    }
}

/// `GET /api/hands`, with optional `limit` (1 to 50) and `before` (a hand id, for the next page).
public struct HandListResponse: Codable, Sendable, Hashable {
    public var hands: [HandSummary]
    /// Whether older hands follow; ask again with `before` set to the last hand id.
    public var more: Bool

    public init(
        hands: [HandSummary],
        more: Bool
    ) {
        self.hands = hands
        self.more = more
    }

    enum CodingKeys: String, CodingKey {
        case hands
        case more
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        hands = try container.decode([HandSummary].self, forKey: .hands)
        more = try container.decode(Bool.self, forKey: .more)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(hands, forKey: .hands)
        try container.encode(more, forKey: .more)
    }
}

/// `GET /api/stats` (P6.2): the guest's competitive stats, from the hands they were
/// dealt into at tables played for their wallet's chips. Practice hands never count.
/// The rates are percentages, or null before the first hand.
public struct StatsResponse: Codable, Sendable, Hashable {
    /// Hands dealt into.
    public var hands: Int
    /// Chips won less chips lost.
    public var net: Int
    /// Voluntarily put chips in before the flop: the share of hands with a call, bet or raise.
    public var vpip: Double?
    /// Raised before the flop: the share of hands with a bet or raise.
    public var pfr: Double?
    /// Big blinds won per 100 hands, each hand counted at its own big blind.
    public var bbPer100: Double?
    /// Practice hands, which the figures above leave out.
    public var practiceHands: Int

    public init(
        hands: Int,
        net: Int,
        vpip: Double? = nil,
        pfr: Double? = nil,
        bbPer100: Double? = nil,
        practiceHands: Int
    ) {
        self.hands = hands
        self.net = net
        self.vpip = vpip
        self.pfr = pfr
        self.bbPer100 = bbPer100
        self.practiceHands = practiceHands
    }

    enum CodingKeys: String, CodingKey {
        case hands
        case net
        case vpip
        case pfr
        case bbPer100 = "bb_per_100"
        case practiceHands = "practice_hands"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        hands = try container.decode(Int.self, forKey: .hands)
        net = try container.decode(Int.self, forKey: .net)
        vpip = try container.decodeIfPresent(Double.self, forKey: .vpip)
        pfr = try container.decodeIfPresent(Double.self, forKey: .pfr)
        bbPer100 = try container.decodeIfPresent(Double.self, forKey: .bbPer100)
        practiceHands = try container.decode(Int.self, forKey: .practiceHands)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(hands, forKey: .hands)
        try container.encode(net, forKey: .net)
        if let vpip { try container.encode(vpip, forKey: .vpip) } else { try container.encodeNil(forKey: .vpip) }
        if let pfr { try container.encode(pfr, forKey: .pfr) } else { try container.encodeNil(forKey: .pfr) }
        if let bbPer100 { try container.encode(bbPer100, forKey: .bbPer100) } else { try container.encodeNil(forKey: .bbPer100) }
        try container.encode(practiceHands, forKey: .practiceHands)
    }
}

/// Where a seat sat for a hand (P11.3): early, middle, the cutoff, the button and the blinds.
///
/// A value this build does not know decodes as itself.
public struct Position: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let ep = Position(rawValue: "EP")
    public static let mp = Position(rawValue: "MP")
    public static let co = Position(rawValue: "CO")
    public static let btn = Position(rawValue: "BTN")
    public static let sb = Position(rawValue: "SB")
    public static let bb = Position(rawValue: "BB")

    /// The values this build knows, in the protocol's order.
    public static let known: [Position] = [
        .ep,
        .mp,
        .co,
        .btn,
        .sb,
        .bb,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `GET /api/analytics` (P11.3): the guest's deeper figures, from the same wallet hands as
/// `GET /api/stats`, newest {@link StatsResponse} window first. Rates are percentages to
/// one decimal place, or null when nothing could count towards them yet.
public struct AnalyticsResponse: Codable, Sendable, Hashable {
    /// The figures `GET /api/stats` gives, over the same hands.
    public var stats: StatsResponse
    /// Big blinds won, each hand at its own big blind, to one decimal place.
    public var bbWon: Double
    /// Raised a single raise by someone else before the flop, of the chances to.
    public var threeBet: Double?
    /// Saw the flop, of the hands dealt into.
    public var sawFlop: Double?
    /// Went to showdown, of the hands that saw the flop.
    public var wtsd: Double?
    /// Won chips at showdown, of the showdowns.
    public var wsd: Double?
    /// Bets and raises for each call after the flop, to two decimal places; null with no calls.
    public var af: Double?
    /// The same figures by position, in the order early, middle, cutoff, button, small and big blind.
    public var positions: [PositionStats]
    /// The flop, the turn and the river.
    public var streets: [StreetStats]
    /// The largest pots won, largest first (at most five).
    public var biggestPots: [BigPot]
    public var streaks: Streaks
    /// Every milestone, earned or not, in a fixed order.
    public var badges: [Badge]
    /// Cumulative results, oldest hand first, starting at zero: at most a few hundred points.
    public var graph: [GraphPoint]

    public init(
        stats: StatsResponse,
        bbWon: Double,
        threeBet: Double? = nil,
        sawFlop: Double? = nil,
        wtsd: Double? = nil,
        wsd: Double? = nil,
        af: Double? = nil,
        positions: [PositionStats],
        streets: [StreetStats],
        biggestPots: [BigPot],
        streaks: Streaks,
        badges: [Badge],
        graph: [GraphPoint]
    ) {
        self.stats = stats
        self.bbWon = bbWon
        self.threeBet = threeBet
        self.sawFlop = sawFlop
        self.wtsd = wtsd
        self.wsd = wsd
        self.af = af
        self.positions = positions
        self.streets = streets
        self.biggestPots = biggestPots
        self.streaks = streaks
        self.badges = badges
        self.graph = graph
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
        case streets
        case biggestPots = "biggest_pots"
        case streaks
        case badges
        case graph
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        stats = try container.decode(StatsResponse.self, forKey: .stats)
        bbWon = try container.decode(Double.self, forKey: .bbWon)
        threeBet = try container.decodeIfPresent(Double.self, forKey: .threeBet)
        sawFlop = try container.decodeIfPresent(Double.self, forKey: .sawFlop)
        wtsd = try container.decodeIfPresent(Double.self, forKey: .wtsd)
        wsd = try container.decodeIfPresent(Double.self, forKey: .wsd)
        af = try container.decodeIfPresent(Double.self, forKey: .af)
        positions = try container.decode([PositionStats].self, forKey: .positions)
        streets = try container.decode([StreetStats].self, forKey: .streets)
        biggestPots = try container.decode([BigPot].self, forKey: .biggestPots)
        streaks = try container.decode(Streaks.self, forKey: .streaks)
        badges = try container.decode([Badge].self, forKey: .badges)
        graph = try container.decode([GraphPoint].self, forKey: .graph)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(stats, forKey: .stats)
        try container.encode(bbWon, forKey: .bbWon)
        if let threeBet { try container.encode(threeBet, forKey: .threeBet) } else { try container.encodeNil(forKey: .threeBet) }
        if let sawFlop { try container.encode(sawFlop, forKey: .sawFlop) } else { try container.encodeNil(forKey: .sawFlop) }
        if let wtsd { try container.encode(wtsd, forKey: .wtsd) } else { try container.encodeNil(forKey: .wtsd) }
        if let wsd { try container.encode(wsd, forKey: .wsd) } else { try container.encodeNil(forKey: .wsd) }
        if let af { try container.encode(af, forKey: .af) } else { try container.encodeNil(forKey: .af) }
        try container.encode(positions, forKey: .positions)
        try container.encode(streets, forKey: .streets)
        try container.encode(biggestPots, forKey: .biggestPots)
        try container.encode(streaks, forKey: .streaks)
        try container.encode(badges, forKey: .badges)
        try container.encode(graph, forKey: .graph)
    }
}

public struct PositionStats: Codable, Sendable, Hashable {
    public var position: Position
    public var hands: Int
    public var vpip: Double?
    public var pfr: Double?
    /// Chips won less chips lost from this position.
    public var net: Int
    public var bbPer100: Double?

    public init(
        position: Position,
        hands: Int,
        vpip: Double? = nil,
        pfr: Double? = nil,
        net: Int,
        bbPer100: Double? = nil
    ) {
        self.position = position
        self.hands = hands
        self.vpip = vpip
        self.pfr = pfr
        self.net = net
        self.bbPer100 = bbPer100
    }

    enum CodingKeys: String, CodingKey {
        case position
        case hands
        case vpip
        case pfr
        case net
        case bbPer100 = "bb_per_100"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        position = try container.decode(Position.self, forKey: .position)
        hands = try container.decode(Int.self, forKey: .hands)
        vpip = try container.decodeIfPresent(Double.self, forKey: .vpip)
        pfr = try container.decodeIfPresent(Double.self, forKey: .pfr)
        net = try container.decode(Int.self, forKey: .net)
        bbPer100 = try container.decodeIfPresent(Double.self, forKey: .bbPer100)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(position, forKey: .position)
        try container.encode(hands, forKey: .hands)
        if let vpip { try container.encode(vpip, forKey: .vpip) } else { try container.encodeNil(forKey: .vpip) }
        if let pfr { try container.encode(pfr, forKey: .pfr) } else { try container.encodeNil(forKey: .pfr) }
        try container.encode(net, forKey: .net)
        if let bbPer100 { try container.encode(bbPer100, forKey: .bbPer100) } else { try container.encodeNil(forKey: .bbPer100) }
    }
}

/// A value this build does not know decodes as itself.
public struct StatsStreet: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let flop = StatsStreet(rawValue: "flop")
    public static let turn = StatsStreet(rawValue: "turn")
    public static let river = StatsStreet(rawValue: "river")

    /// The values this build knows, in the protocol's order.
    public static let known: [StatsStreet] = [
        .flop,
        .turn,
        .river,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

public struct StreetStats: Codable, Sendable, Hashable {
    public var street: StatsStreet
    /// Hands that saw the street without folding before it.
    public var seen: Int
    public var bets: Int
    public var calls: Int
    /// Bets and raises for each call on the street, to two decimal places; null with no calls.
    public var af: Double?

    public init(
        street: StatsStreet,
        seen: Int,
        bets: Int,
        calls: Int,
        af: Double? = nil
    ) {
        self.street = street
        self.seen = seen
        self.bets = bets
        self.calls = calls
        self.af = af
    }

    enum CodingKeys: String, CodingKey {
        case street
        case seen
        case bets
        case calls
        case af
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        street = try container.decode(StatsStreet.self, forKey: .street)
        seen = try container.decode(Int.self, forKey: .seen)
        bets = try container.decode(Int.self, forKey: .bets)
        calls = try container.decode(Int.self, forKey: .calls)
        af = try container.decodeIfPresent(Double.self, forKey: .af)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(street, forKey: .street)
        try container.encode(seen, forKey: .seen)
        try container.encode(bets, forKey: .bets)
        try container.encode(calls, forKey: .calls)
        if let af { try container.encode(af, forKey: .af) } else { try container.encodeNil(forKey: .af) }
    }
}

public struct BigPot: Codable, Sendable, Hashable {
    /// The hand, for `GET /api/hands/{hand_id}`.
    public var handID: String
    /// Every chip in its pots.
    public var pot: Int
    /// What the guest won in it.
    public var net: Int
    public var bigBlind: Int
    /// When it ended, in seconds since the epoch.
    public var at: Double

    public init(
        handID: String,
        pot: Int,
        net: Int,
        bigBlind: Int,
        at: Double
    ) {
        self.handID = handID
        self.pot = pot
        self.net = net
        self.bigBlind = bigBlind
        self.at = at
    }

    enum CodingKeys: String, CodingKey {
        case handID = "hand_id"
        case pot
        case net
        case bigBlind = "big_blind"
        case at
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        handID = try container.decode(String.self, forKey: .handID)
        pot = try container.decode(Int.self, forKey: .pot)
        net = try container.decode(Int.self, forKey: .net)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        at = try container.decode(Double.self, forKey: .at)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(handID, forKey: .handID)
        try container.encode(pot, forKey: .pot)
        try container.encode(net, forKey: .net)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(at, forKey: .at)
    }
}

public struct Streaks: Codable, Sendable, Hashable {
    /// The most hands won in a row, and lost in a row (a hand broken even ends neither).
    public var longestWon: Int
    public var longestLost: Int
    /// The run the newest hands are on: won (positive) or lost (negative), 0 after an even hand.
    public var current: Int

    public init(
        longestWon: Int,
        longestLost: Int,
        current: Int
    ) {
        self.longestWon = longestWon
        self.longestLost = longestLost
        self.current = current
    }

    enum CodingKeys: String, CodingKey {
        case longestWon = "longest_won"
        case longestLost = "longest_lost"
        case current
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        longestWon = try container.decode(Int.self, forKey: .longestWon)
        longestLost = try container.decode(Int.self, forKey: .longestLost)
        current = try container.decode(Int.self, forKey: .current)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(longestWon, forKey: .longestWon)
        try container.encode(longestLost, forKey: .longestLost)
        try container.encode(current, forKey: .current)
    }
}

/// A play-money milestone (P11.3): fun to reach, worth nothing (D-1).
public struct Badge: Codable, Sendable, Hashable {
    public var key: String
    public var title: String
    /// What earns it.
    public var about: String
    public var earned: Bool

    public init(
        key: String,
        title: String,
        about: String,
        earned: Bool
    ) {
        self.key = key
        self.title = title
        self.about = about
        self.earned = earned
    }

    enum CodingKeys: String, CodingKey {
        case key
        case title
        case about
        case earned
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        key = try container.decode(String.self, forKey: .key)
        title = try container.decode(String.self, forKey: .title)
        about = try container.decode(String.self, forKey: .about)
        earned = try container.decode(Bool.self, forKey: .earned)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(key, forKey: .key)
        try container.encode(title, forKey: .title)
        try container.encode(about, forKey: .about)
        try container.encode(earned, forKey: .earned)
    }
}

public struct GraphPoint: Codable, Sendable, Hashable {
    /// Hands played so far.
    public var hand: Int
    /// Chips won less chips lost so far.
    public var net: Int
    /// Big blinds won so far, to one decimal place.
    public var bb: Double

    public init(
        hand: Int,
        net: Int,
        bb: Double
    ) {
        self.hand = hand
        self.net = net
        self.bb = bb
    }

    enum CodingKeys: String, CodingKey {
        case hand
        case net
        case bb
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        hand = try container.decode(Int.self, forKey: .hand)
        net = try container.decode(Int.self, forKey: .net)
        bb = try container.decode(Double.self, forKey: .bb)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(hand, forKey: .hand)
        try container.encode(net, forKey: .net)
        try container.encode(bb, forKey: .bb)
    }
}

/// A value this build does not know decodes as itself.
public struct LeaderboardPeriod: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let day = LeaderboardPeriod(rawValue: "day")
    public static let week = LeaderboardPeriod(rawValue: "week")
    public static let all = LeaderboardPeriod(rawValue: "all")

    /// The values this build knows, in the protocol's order.
    public static let known: [LeaderboardPeriod] = [
        .day,
        .week,
        .all,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A value this build does not know decodes as itself.
public struct LeaderboardRank: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let net = LeaderboardRank(rawValue: "net")
    public static let bb = LeaderboardRank(rawValue: "bb")

    /// The values this build knows, in the protocol's order.
    public static let known: [LeaderboardRank] = [
        .net,
        .bb,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `GET /api/leaderboard?period=day|week|all&rank=net|bb&page=N` (P11.3): accounts ranked by
/// what play won them at wallet tables, over the last 24 hours, the last 7 days or all
/// time. Free chips never count (P11.2), nor practice hands; bots and guests are never
/// listed, nor an account that hid itself. A player needs `min_hands` in the period.
public struct LeaderboardResponse: Codable, Sendable, Hashable {
    public var period: LeaderboardPeriod
    public var rank: LeaderboardRank
    public var minHands: Int
    /// From 1.
    public var page: Int
    public var pages: Int
    /// Players listed in all.
    public var total: Int
    public var entries: [LeaderboardEntry]
    /// The asking player in the same period, listed or not.
    public var you: LeaderboardYou

    public init(
        period: LeaderboardPeriod,
        rank: LeaderboardRank,
        minHands: Int,
        page: Int,
        pages: Int,
        total: Int,
        entries: [LeaderboardEntry],
        you: LeaderboardYou
    ) {
        self.period = period
        self.rank = rank
        self.minHands = minHands
        self.page = page
        self.pages = pages
        self.total = total
        self.entries = entries
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case period
        case rank
        case minHands = "min_hands"
        case page
        case pages
        case total
        case entries
        case you
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        period = try container.decode(LeaderboardPeriod.self, forKey: .period)
        rank = try container.decode(LeaderboardRank.self, forKey: .rank)
        minHands = try container.decode(Int.self, forKey: .minHands)
        page = try container.decode(Int.self, forKey: .page)
        pages = try container.decode(Int.self, forKey: .pages)
        total = try container.decode(Int.self, forKey: .total)
        entries = try container.decode([LeaderboardEntry].self, forKey: .entries)
        you = try container.decode(LeaderboardYou.self, forKey: .you)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(period, forKey: .period)
        try container.encode(rank, forKey: .rank)
        try container.encode(minHands, forKey: .minHands)
        try container.encode(page, forKey: .page)
        try container.encode(pages, forKey: .pages)
        try container.encode(total, forKey: .total)
        try container.encode(entries, forKey: .entries)
        try container.encode(you, forKey: .you)
    }
}

public struct LeaderboardEntry: Codable, Sendable, Hashable {
    public var place: Int
    public var name: String
    public var hands: Int
    public var net: Int
    public var bbPer100: Double?
    /// This is the asking player.
    public var you: Bool

    public init(
        place: Int,
        name: String,
        hands: Int,
        net: Int,
        bbPer100: Double? = nil,
        you: Bool
    ) {
        self.place = place
        self.name = name
        self.hands = hands
        self.net = net
        self.bbPer100 = bbPer100
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case place
        case name
        case hands
        case net
        case bbPer100 = "bb_per_100"
        case you
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        place = try container.decode(Int.self, forKey: .place)
        name = try container.decode(String.self, forKey: .name)
        hands = try container.decode(Int.self, forKey: .hands)
        net = try container.decode(Int.self, forKey: .net)
        bbPer100 = try container.decodeIfPresent(Double.self, forKey: .bbPer100)
        you = try container.decode(Bool.self, forKey: .you)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(place, forKey: .place)
        try container.encode(name, forKey: .name)
        try container.encode(hands, forKey: .hands)
        try container.encode(net, forKey: .net)
        if let bbPer100 { try container.encode(bbPer100, forKey: .bbPer100) } else { try container.encodeNil(forKey: .bbPer100) }
        try container.encode(you, forKey: .you)
    }
}

public struct LeaderboardYou: Codable, Sendable, Hashable {
    /// The place when listed, otherwise null.
    public var place: Int?
    public var hands: Int
    public var net: Int
    public var bbPer100: Double?
    /// Why the player is not listed, in words, or null when they are: a guest, no username,
    /// hidden, or too few hands.
    public var unlisted: String?

    public init(
        place: Int? = nil,
        hands: Int,
        net: Int,
        bbPer100: Double? = nil,
        unlisted: String? = nil
    ) {
        self.place = place
        self.hands = hands
        self.net = net
        self.bbPer100 = bbPer100
        self.unlisted = unlisted
    }

    enum CodingKeys: String, CodingKey {
        case place
        case hands
        case net
        case bbPer100 = "bb_per_100"
        case unlisted
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        place = try container.decodeIfPresent(Int.self, forKey: .place)
        hands = try container.decode(Int.self, forKey: .hands)
        net = try container.decode(Int.self, forKey: .net)
        bbPer100 = try container.decodeIfPresent(Double.self, forKey: .bbPer100)
        unlisted = try container.decodeIfPresent(String.self, forKey: .unlisted)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let place { try container.encode(place, forKey: .place) } else { try container.encodeNil(forKey: .place) }
        try container.encode(hands, forKey: .hands)
        try container.encode(net, forKey: .net)
        if let bbPer100 { try container.encode(bbPer100, forKey: .bbPer100) } else { try container.encodeNil(forKey: .bbPer100) }
        if let unlisted { try container.encode(unlisted, forKey: .unlisted) } else { try container.encodeNil(forKey: .unlisted) }
    }
}

/// `PUT /api/account/listed`: show or hide an account on leaderboards and its profile (P11.3).
public struct ListedRequest: Codable, Sendable, Hashable {
    public var listed: Bool

    public init(
        listed: Bool
    ) {
        self.listed = listed
    }

    enum CodingKeys: String, CodingKey {
        case listed
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        listed = try container.decode(Bool.self, forKey: .listed)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(listed, forKey: .listed)
    }
}

/// Where a friend is (P11.4): away, on the site, or seated at a table.
///
/// A value this build does not know decodes as itself.
public struct Presence: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let offline = Presence(rawValue: "offline")
    public static let online = Presence(rawValue: "online")
    public static let playing = Presence(rawValue: "playing")

    /// The values this build knows, in the protocol's order.
    public static let known: [Presence] = [
        .offline,
        .online,
        .playing,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// How two players stand (P11.4): from the asking player's side.
///
/// A value this build does not know decodes as itself.
public struct FriendStatus: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let friends = FriendStatus(rawValue: "friends")
    public static let incoming = FriendStatus(rawValue: "incoming")
    public static let outgoing = FriendStatus(rawValue: "outgoing")

    /// The values this build knows, in the protocol's order.
    public static let known: [FriendStatus] = [
        .friends,
        .incoming,
        .outgoing,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// One of the asking player's friends or requests (P11.4).
public struct Friend: Codable, Sendable, Hashable {
    /// Their public reference, for `/api/friends/{ref}`.
    public var ref: String
    public var name: String
    public var status: FriendStatus
    /// When they became friends, or the request was made, in seconds since the epoch.
    public var since: Double
    /// Where they are; null except for friends.
    public var presence: Presence?
    /// The table they play at, when it is not private; otherwise null.
    public var tableName: String?

    public init(
        ref: String,
        name: String,
        status: FriendStatus,
        since: Double,
        presence: Presence? = nil,
        tableName: String? = nil
    ) {
        self.ref = ref
        self.name = name
        self.status = status
        self.since = since
        self.presence = presence
        self.tableName = tableName
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case name
        case status
        case since
        case presence
        case tableName = "table_name"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        ref = try container.decode(String.self, forKey: .ref)
        name = try container.decode(String.self, forKey: .name)
        status = try container.decode(FriendStatus.self, forKey: .status)
        since = try container.decode(Double.self, forKey: .since)
        presence = try container.decodeIfPresent(Presence.self, forKey: .presence)
        tableName = try container.decodeIfPresent(String.self, forKey: .tableName)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(ref, forKey: .ref)
        try container.encode(name, forKey: .name)
        try container.encode(status, forKey: .status)
        try container.encode(since, forKey: .since)
        if let presence { try container.encode(presence, forKey: .presence) } else { try container.encodeNil(forKey: .presence) }
        if let tableName { try container.encode(tableName, forKey: .tableName) } else { try container.encodeNil(forKey: .tableName) }
    }
}

/// A friend's invite to their table (P11.4), for `/?invite={code}` and `GET /api/invites/{code}`.
public struct FriendInvite: Codable, Sendable, Hashable {
    public var code: String
    /// The friend who sent it.
    public var from: String
    public var table: TableSummary
    /// When it was sent and when it lapses, in seconds since the epoch.
    public var at: Double
    public var expiresAt: Double

    public init(
        code: String,
        from: String,
        table: TableSummary,
        at: Double,
        expiresAt: Double
    ) {
        self.code = code
        self.from = from
        self.table = table
        self.at = at
        self.expiresAt = expiresAt
    }

    enum CodingKeys: String, CodingKey {
        case code
        case from
        case table
        case at
        case expiresAt = "expires_at"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        code = try container.decode(String.self, forKey: .code)
        from = try container.decode(String.self, forKey: .from)
        table = try container.decode(TableSummary.self, forKey: .table)
        at = try container.decode(Double.self, forKey: .at)
        expiresAt = try container.decode(Double.self, forKey: .expiresAt)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(code, forKey: .code)
        try container.encode(from, forKey: .from)
        try container.encode(table, forKey: .table)
        try container.encode(at, forKey: .at)
        try container.encode(expiresAt, forKey: .expiresAt)
    }
}

/// `GET /api/friends` (P11.4): friends and requests, newest first, and invites to tables.
/// Only accounts with a username have friends; `unable` says why another cannot.
public struct FriendsResponse: Codable, Sendable, Hashable {
    public var friends: [Friend]
    public var invites: [FriendInvite]
    /// Why this player cannot have friends yet, in words, or null when they can.
    public var unable: String?

    public init(
        friends: [Friend],
        invites: [FriendInvite],
        unable: String? = nil
    ) {
        self.friends = friends
        self.invites = invites
        self.unable = unable
    }

    enum CodingKeys: String, CodingKey {
        case friends
        case invites
        case unable
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        friends = try container.decode([Friend].self, forKey: .friends)
        invites = try container.decode([FriendInvite].self, forKey: .invites)
        unable = try container.decodeIfPresent(String.self, forKey: .unable)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(friends, forKey: .friends)
        try container.encode(invites, forKey: .invites)
        if let unable { try container.encode(unable, forKey: .unable) } else { try container.encodeNil(forKey: .unable) }
    }
}

/// `POST /api/friends`: ask someone to be friends by their username, or accept their request.
public struct FriendRequest: Codable, Sendable, Hashable {
    public var username: String

    public init(
        username: String
    ) {
        self.username = username
    }

    enum CodingKeys: String, CodingKey {
        case username
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        username = try container.decode(String.self, forKey: .username)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(username, forKey: .username)
    }
}

/// `POST /api/friends/{ref}/invite`: invite a friend to a table the player is at.
public struct FriendInviteRequest: Codable, Sendable, Hashable {
    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// The figures a profile shows (P11.4): from the same wallet hands as `GET /api/stats`.
public struct ProfileStats: Codable, Sendable, Hashable {
    public var hands: Int
    public var vpip: Double?
    public var pfr: Double?
    public var bbPer100: Double?

    public init(
        hands: Int,
        vpip: Double? = nil,
        pfr: Double? = nil,
        bbPer100: Double? = nil
    ) {
        self.hands = hands
        self.vpip = vpip
        self.pfr = pfr
        self.bbPer100 = bbPer100
    }

    enum CodingKeys: String, CodingKey {
        case hands
        case vpip
        case pfr
        case bbPer100 = "bb_per_100"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        hands = try container.decode(Int.self, forKey: .hands)
        vpip = try container.decodeIfPresent(Double.self, forKey: .vpip)
        pfr = try container.decodeIfPresent(Double.self, forKey: .pfr)
        bbPer100 = try container.decodeIfPresent(Double.self, forKey: .bbPer100)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(hands, forKey: .hands)
        if let vpip { try container.encode(vpip, forKey: .vpip) } else { try container.encodeNil(forKey: .vpip) }
        if let pfr { try container.encode(pfr, forKey: .pfr) } else { try container.encodeNil(forKey: .pfr) }
        if let bbPer100 { try container.encode(bbPer100, forKey: .bbPer100) } else { try container.encodeNil(forKey: .bbPer100) }
    }
}

/// `GET /api/players/{username}` (P11.4): a player's public profile. An account that hid
/// itself shows only its name to anyone but its friends and itself.
public struct PublicProfile: Codable, Sendable, Hashable {
    public var name: String
    /// Their public reference, for `/api/friends/{ref}`.
    public var ref: String
    /// When the account was made, in seconds since the epoch; null when hidden.
    public var since: Double?
    public var listed: Bool
    public var stats: ProfileStats?
    /// The milestones they have earned.
    public var badges: [Badge]
    /// How the asking player stands with them; null for the player themself.
    public var relation: FriendStatus?
    /// Whether this is the asking player.
    public var you: Bool
    /// Wallet hands both were dealt into, and tables those were at; zero for the player themself.
    public var mutualHands: Int
    public var mutualTables: Int
    /// Their tournament record (P11.6); null when hidden, absent before P11.6.
    public var trophies: TournamentTrophies?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case trophies
    }

    public init(
        name: String,
        ref: String,
        since: Double? = nil,
        listed: Bool,
        stats: ProfileStats? = nil,
        badges: [Badge],
        relation: FriendStatus? = nil,
        you: Bool,
        mutualHands: Int,
        mutualTables: Int,
        trophies: TournamentTrophies? = nil,
        nulls: Set<Null> = []
    ) {
        self.name = name
        self.ref = ref
        self.since = since
        self.listed = listed
        self.stats = stats
        self.badges = badges
        self.relation = relation
        self.you = you
        self.mutualHands = mutualHands
        self.mutualTables = mutualTables
        self.trophies = trophies
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case name
        case ref
        case since
        case listed
        case stats
        case badges
        case relation
        case you
        case mutualHands = "mutual_hands"
        case mutualTables = "mutual_tables"
        case trophies
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        name = try container.decode(String.self, forKey: .name)
        ref = try container.decode(String.self, forKey: .ref)
        since = try container.decodeIfPresent(Double.self, forKey: .since)
        listed = try container.decode(Bool.self, forKey: .listed)
        stats = try container.decodeIfPresent(ProfileStats.self, forKey: .stats)
        badges = try container.decode([Badge].self, forKey: .badges)
        relation = try container.decodeIfPresent(FriendStatus.self, forKey: .relation)
        you = try container.decode(Bool.self, forKey: .you)
        mutualHands = try container.decode(Int.self, forKey: .mutualHands)
        mutualTables = try container.decode(Int.self, forKey: .mutualTables)
        trophies = try container.decodeIfPresent(TournamentTrophies.self, forKey: .trophies)
        if container.contains(.trophies), try container.decodeNil(forKey: .trophies) { nulls.insert(.trophies) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(name, forKey: .name)
        try container.encode(ref, forKey: .ref)
        if let since { try container.encode(since, forKey: .since) } else { try container.encodeNil(forKey: .since) }
        try container.encode(listed, forKey: .listed)
        if let stats { try container.encode(stats, forKey: .stats) } else { try container.encodeNil(forKey: .stats) }
        try container.encode(badges, forKey: .badges)
        if let relation { try container.encode(relation, forKey: .relation) } else { try container.encodeNil(forKey: .relation) }
        try container.encode(you, forKey: .you)
        try container.encode(mutualHands, forKey: .mutualHands)
        try container.encode(mutualTables, forKey: .mutualTables)
        if let trophies { try container.encode(trophies, forKey: .trophies) } else if nulls.contains(.trophies) { try container.encodeNil(forKey: .trophies) }
    }
}

public struct HandResult: Codable, Sendable, Hashable {
    public var pots: [PotResult]
    /// An uncalled bet returned before the pots were formed.
    public var uncalled: Uncalled?
    /// False when everyone else folded.
    public var showdown: Bool
    /// Seats whose cards were shown, in showing order.
    public var shown: [Int]
    /// Seats that mucked without showing.
    public var mucked: [Int]
    /// Chips won from the pots per seat.
    public var winnings: [Int]
    /// Chips won or lost in the hand per seat (0 for seats not dealt in).
    public var net: [Int]
    /// Per-board breakdown when Run It Twice ran on a private table (P14.1).
    public var runs: [HandRunResult]?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case runs
    }

    public init(
        pots: [PotResult],
        uncalled: Uncalled? = nil,
        showdown: Bool,
        shown: [Int],
        mucked: [Int],
        winnings: [Int],
        net: [Int],
        runs: [HandRunResult]? = nil,
        nulls: Set<Null> = []
    ) {
        self.pots = pots
        self.uncalled = uncalled
        self.showdown = showdown
        self.shown = shown
        self.mucked = mucked
        self.winnings = winnings
        self.net = net
        self.runs = runs
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case pots
        case uncalled
        case showdown
        case shown
        case mucked
        case winnings
        case net
        case runs
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        pots = try container.decode([PotResult].self, forKey: .pots)
        uncalled = try container.decodeIfPresent(Uncalled.self, forKey: .uncalled)
        showdown = try container.decode(Bool.self, forKey: .showdown)
        shown = try container.decode([Int].self, forKey: .shown)
        mucked = try container.decode([Int].self, forKey: .mucked)
        winnings = try container.decode([Int].self, forKey: .winnings)
        net = try container.decode([Int].self, forKey: .net)
        runs = try container.decodeIfPresent([HandRunResult].self, forKey: .runs)
        if container.contains(.runs), try container.decodeNil(forKey: .runs) { nulls.insert(.runs) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(pots, forKey: .pots)
        if let uncalled { try container.encode(uncalled, forKey: .uncalled) } else { try container.encodeNil(forKey: .uncalled) }
        try container.encode(showdown, forKey: .showdown)
        try container.encode(shown, forKey: .shown)
        try container.encode(mucked, forKey: .mucked)
        try container.encode(winnings, forKey: .winnings)
        try container.encode(net, forKey: .net)
        if let runs { try container.encode(runs, forKey: .runs) } else if nulls.contains(.runs) { try container.encodeNil(forKey: .runs) }
    }
}

/// A seat dealt into the hand. Cards are set only for the viewer and for hands shown at showdown.
public struct HandSeat: Codable, Sendable, Hashable {
    public var seat: Int
    public var name: String
    public var kind: SeatKind
    public var bot: String?
    public var you: Bool
    public var cards: [Card]?
    public var shown: Bool
    public var net: Int

    public init(
        seat: Int,
        name: String,
        kind: SeatKind,
        bot: String? = nil,
        you: Bool,
        cards: [Card]? = nil,
        shown: Bool,
        net: Int
    ) {
        self.seat = seat
        self.name = name
        self.kind = kind
        self.bot = bot
        self.you = you
        self.cards = cards
        self.shown = shown
        self.net = net
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case name
        case kind
        case bot
        case you
        case cards
        case shown
        case net
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        name = try container.decode(String.self, forKey: .name)
        kind = try container.decode(SeatKind.self, forKey: .kind)
        bot = try container.decodeIfPresent(String.self, forKey: .bot)
        you = try container.decode(Bool.self, forKey: .you)
        cards = try container.decodeIfPresent([Card].self, forKey: .cards)
        shown = try container.decode(Bool.self, forKey: .shown)
        net = try container.decode(Int.self, forKey: .net)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(name, forKey: .name)
        try container.encode(kind, forKey: .kind)
        if let bot { try container.encode(bot, forKey: .bot) } else { try container.encodeNil(forKey: .bot) }
        try container.encode(you, forKey: .you)
        if let cards { try container.encode(cards, forKey: .cards) } else { try container.encodeNil(forKey: .cards) }
        try container.encode(shown, forKey: .shown)
        try container.encode(net, forKey: .net)
    }
}

/// A finished hand the viewer played, as the hand history lists it.
public struct HandSummary: Codable, Sendable, Hashable {
    public var handID: String
    public var tableID: String
    public var tableName: String
    public var handNo: Int
    /// When the hand ended, in seconds since the epoch.
    public var at: Double
    /// The viewer's seat.
    public var seat: Int
    public var seatCount: Int
    public var smallBlind: Int
    public var bigBlind: Int
    /// The viewer's hole cards.
    public var cards: [Card]
    public var board: [Card]
    /// Chips in the pots at the end.
    public var pot: Int
    /// Chips the viewer won (positive) or lost.
    public var net: Int
    public var showdown: Bool
    /// Played with practice chips; left out of competitive stats.
    public var practice: Bool?

    public init(
        handID: String,
        tableID: String,
        tableName: String,
        handNo: Int,
        at: Double,
        seat: Int,
        seatCount: Int,
        smallBlind: Int,
        bigBlind: Int,
        cards: [Card],
        board: [Card],
        pot: Int,
        net: Int,
        showdown: Bool,
        practice: Bool? = nil
    ) {
        self.handID = handID
        self.tableID = tableID
        self.tableName = tableName
        self.handNo = handNo
        self.at = at
        self.seat = seat
        self.seatCount = seatCount
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.cards = cards
        self.board = board
        self.pot = pot
        self.net = net
        self.showdown = showdown
        self.practice = practice
    }

    enum CodingKeys: String, CodingKey {
        case handID = "hand_id"
        case tableID = "table_id"
        case tableName = "table_name"
        case handNo = "hand_no"
        case at
        case seat
        case seatCount = "seat_count"
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case cards
        case board
        case pot
        case net
        case showdown
        case practice
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        handID = try container.decode(String.self, forKey: .handID)
        tableID = try container.decode(String.self, forKey: .tableID)
        tableName = try container.decode(String.self, forKey: .tableName)
        handNo = try container.decode(Int.self, forKey: .handNo)
        at = try container.decode(Double.self, forKey: .at)
        seat = try container.decode(Int.self, forKey: .seat)
        seatCount = try container.decode(Int.self, forKey: .seatCount)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        cards = try container.decode([Card].self, forKey: .cards)
        board = try container.decode([Card].self, forKey: .board)
        pot = try container.decode(Int.self, forKey: .pot)
        net = try container.decode(Int.self, forKey: .net)
        showdown = try container.decode(Bool.self, forKey: .showdown)
        practice = try container.decodeIfPresent(Bool.self, forKey: .practice)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(handID, forKey: .handID)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(tableName, forKey: .tableName)
        try container.encode(handNo, forKey: .handNo)
        try container.encode(at, forKey: .at)
        try container.encode(seat, forKey: .seat)
        try container.encode(seatCount, forKey: .seatCount)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(cards, forKey: .cards)
        try container.encode(board, forKey: .board)
        try container.encode(pot, forKey: .pot)
        try container.encode(net, forKey: .net)
        try container.encode(showdown, forKey: .showdown)
        try container.encodeIfPresent(practice, forKey: .practice)
    }
}

/// Must be the first message on a socket.
public struct HelloMessage: Codable, Sendable, Hashable {
    public static let type = "hello"
    public static let protocolVersion = 2

    public init() {}

    enum CodingKeys: String, CodingKey {
        case type
        case protocolVersion = "protocol"
    }

    public init(from decoder: any Decoder) throws {
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(Self.protocolVersion, forKey: .protocolVersion)
    }
}

/// Any HTTP error response.
public struct HttpError: Codable, Sendable, Hashable {
    public var detail: String

    public init(
        detail: String
    ) {
        self.detail = detail
    }

    enum CodingKeys: String, CodingKey {
        case detail
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        detail = try container.decode(String.self, forKey: .detail)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(detail, forKey: .detail)
    }
}

/// Follow a table. Rejoining after a reconnect is the same message.
public struct JoinTableMessage: Codable, Sendable, Hashable {
    public static let type = "join_table"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// Stop following a table and give up the seat (at the end of the hand if in one).
public struct LeaveTableMessage: Codable, Sendable, Hashable {
    public static let type = "leave_table"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// One change to the wallet.
public struct LedgerItem: Codable, Sendable, Hashable {
    public var kind: LedgerKind
    /// Positive for chips paid in, negative for chips paid out.
    public var amount: Int
    public var balanceAfter: Int
    public var tableID: String?
    /// Seconds since the epoch.
    public var at: Double

    public init(
        kind: LedgerKind,
        amount: Int,
        balanceAfter: Int,
        tableID: String? = nil,
        at: Double
    ) {
        self.kind = kind
        self.amount = amount
        self.balanceAfter = balanceAfter
        self.tableID = tableID
        self.at = at
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case amount
        case balanceAfter = "balance_after"
        case tableID = "table_id"
        case at
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(LedgerKind.self, forKey: .kind)
        amount = try container.decode(Int.self, forKey: .amount)
        balanceAfter = try container.decode(Int.self, forKey: .balanceAfter)
        tableID = try container.decodeIfPresent(String.self, forKey: .tableID)
        at = try container.decode(Double.self, forKey: .at)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(amount, forKey: .amount)
        try container.encode(balanceAfter, forKey: .balanceAfter)
        if let tableID { try container.encode(tableID, forKey: .tableID) } else { try container.encodeNil(forKey: .tableID) }
        try container.encode(at, forKey: .at)
    }
}

/// `reload_daily` and `reload_bust` are the free reloads of P11.2; `tourney_entry`,
/// `tourney_prize` and `tourney_refund` a tournament's play-chip entry, prize and entry
/// given back (P11.6). A client keeps unknown kinds.
///
/// A value this build does not know decodes as itself.
public struct LedgerKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let grant = LedgerKind(rawValue: "grant")
    public static let topUp = LedgerKind(rawValue: "top_up")
    public static let buyIn = LedgerKind(rawValue: "buy_in")
    public static let rebuy = LedgerKind(rawValue: "rebuy")
    public static let cashOut = LedgerKind(rawValue: "cash_out")
    public static let refund = LedgerKind(rawValue: "refund")
    public static let reloadDaily = LedgerKind(rawValue: "reload_daily")
    public static let reloadBust = LedgerKind(rawValue: "reload_bust")
    public static let tourneyEntry = LedgerKind(rawValue: "tourney_entry")
    public static let tourneyPrize = LedgerKind(rawValue: "tourney_prize")
    public static let tourneyRefund = LedgerKind(rawValue: "tourney_refund")

    /// The values this build knows, in the protocol's order.
    public static let known: [LedgerKind] = [
        .grant,
        .topUp,
        .buyIn,
        .rebuy,
        .cashOut,
        .refund,
        .reloadDaily,
        .reloadBust,
        .tourneyEntry,
        .tourneyPrize,
        .tourneyRefund,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

public struct LeftTableMessage: Codable, Sendable, Hashable {
    public static let type = "left_table"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// What the viewer may do now (rule 7.7).
public struct Legal: Codable, Sendable, Hashable {
    public var canFold: Bool
    public var canCheck: Bool
    /// Chips a call adds; 0 when there is nothing to call.
    public var call: Int
    public var raiseKind: RaiseKind?
    /// Smallest bet or raise, as a street total.
    public var minTo: Int
    /// Largest bet or raise (all-in), as a street total.
    public var maxTo: Int

    public init(
        canFold: Bool,
        canCheck: Bool,
        call: Int,
        raiseKind: RaiseKind? = nil,
        minTo: Int,
        maxTo: Int
    ) {
        self.canFold = canFold
        self.canCheck = canCheck
        self.call = call
        self.raiseKind = raiseKind
        self.minTo = minTo
        self.maxTo = maxTo
    }

    enum CodingKeys: String, CodingKey {
        case canFold = "can_fold"
        case canCheck = "can_check"
        case call
        case raiseKind = "raise_kind"
        case minTo = "min_to"
        case maxTo = "max_to"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        canFold = try container.decode(Bool.self, forKey: .canFold)
        canCheck = try container.decode(Bool.self, forKey: .canCheck)
        call = try container.decode(Int.self, forKey: .call)
        raiseKind = try container.decodeIfPresent(RaiseKind.self, forKey: .raiseKind)
        minTo = try container.decode(Int.self, forKey: .minTo)
        maxTo = try container.decode(Int.self, forKey: .maxTo)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(canFold, forKey: .canFold)
        try container.encode(canCheck, forKey: .canCheck)
        try container.encode(call, forKey: .call)
        if let raiseKind { try container.encode(raiseKind, forKey: .raiseKind) } else { try container.encodeNil(forKey: .raiseKind) }
        try container.encode(minTo, forKey: .minTo)
        try container.encode(maxTo, forKey: .maxTo)
    }
}

/// `POST /api/tables` with the session cookie. The player takes seat 0.
public struct NewTableRequest: Codable, Sendable, Hashable {
    public var seats: Int?
    /// The kind of bot in every other seat, which gives up its seat when a person wants it; null leaves the seats for people.
    public var bots: String?
    /// One of the config's stakes (or custom 2..10000 on private tables, P14.1).
    public var bigBlind: Int?
    /// Defaults to as much of the maximum as the wallet holds.
    public var buyIn: Int?
    /// Unlisted; people join with the invite code.
    public var isPrivate: Bool?
    /// Optional custom name for a private table (profanity-filtered, P14.1).
    public var name: String?
    /// Optional custom small blind for a private table (P14.1).
    public var smallBlind: Int?
    /// Optional per-hand ante in chips (P13.3, P14.1).
    public var ante: Int?
    /// Buy-in depth tier in big blinds: 100 (40–100 BB) or 200 (40–200 BB) on public; 40–200 on private (P13.3, P14.1).
    public var maxBuyInBB: Int?
    /// Custom action clock in seconds (15, 20, 30, 45, 60) on private tables only (P14.1).
    public var actionSeconds: Int?
    /// Custom time bank in seconds (0, 30, 60) on private tables only (P14.1).
    public var timeBankSeconds: Int?
    /// Per-seat bot mix for private tables (index 0 is host seat; null leaves a seat open for humans, P14.1).
    public var seatBots: [String?]?
    /// Opt-in unanimous Run It Twice house rule (private tables only, D-41, P14.1).
    public var allowRunItTwice: Bool?
    /// Opt-in post-fold Rabbit Hunting house rule (private tables only, D-41, P14.1).
    public var allowRabbitHunt: Bool?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case bots
        case buyIn
        case name
        case smallBlind
        case ante
        case maxBuyInBB
        case actionSeconds
        case timeBankSeconds
        case seatBots
        case allowRunItTwice
        case allowRabbitHunt
    }

    public init(
        seats: Int? = nil,
        bots: String? = nil,
        bigBlind: Int? = nil,
        buyIn: Int? = nil,
        isPrivate: Bool? = nil,
        name: String? = nil,
        smallBlind: Int? = nil,
        ante: Int? = nil,
        maxBuyInBB: Int? = nil,
        actionSeconds: Int? = nil,
        timeBankSeconds: Int? = nil,
        seatBots: [String?]? = nil,
        allowRunItTwice: Bool? = nil,
        allowRabbitHunt: Bool? = nil,
        nulls: Set<Null> = []
    ) {
        self.seats = seats
        self.bots = bots
        self.bigBlind = bigBlind
        self.buyIn = buyIn
        self.isPrivate = isPrivate
        self.name = name
        self.smallBlind = smallBlind
        self.ante = ante
        self.maxBuyInBB = maxBuyInBB
        self.actionSeconds = actionSeconds
        self.timeBankSeconds = timeBankSeconds
        self.seatBots = seatBots
        self.allowRunItTwice = allowRunItTwice
        self.allowRabbitHunt = allowRabbitHunt
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case bots
        case bigBlind = "big_blind"
        case buyIn = "buy_in"
        case isPrivate = "private"
        case name
        case smallBlind = "small_blind"
        case ante
        case maxBuyInBB = "max_buy_in_bb"
        case actionSeconds = "action_seconds"
        case timeBankSeconds = "time_bank_seconds"
        case seatBots = "seat_bots"
        case allowRunItTwice = "allow_run_it_twice"
        case allowRabbitHunt = "allow_rabbit_hunt"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seats = try container.decodeIfPresent(Int.self, forKey: .seats)
        bots = try container.decodeIfPresent(String.self, forKey: .bots)
        bigBlind = try container.decodeIfPresent(Int.self, forKey: .bigBlind)
        buyIn = try container.decodeIfPresent(Int.self, forKey: .buyIn)
        isPrivate = try container.decodeIfPresent(Bool.self, forKey: .isPrivate)
        name = try container.decodeIfPresent(String.self, forKey: .name)
        smallBlind = try container.decodeIfPresent(Int.self, forKey: .smallBlind)
        ante = try container.decodeIfPresent(Int.self, forKey: .ante)
        maxBuyInBB = try container.decodeIfPresent(Int.self, forKey: .maxBuyInBB)
        actionSeconds = try container.decodeIfPresent(Int.self, forKey: .actionSeconds)
        timeBankSeconds = try container.decodeIfPresent(Int.self, forKey: .timeBankSeconds)
        seatBots = try container.decodeIfPresent([String?].self, forKey: .seatBots)
        allowRunItTwice = try container.decodeIfPresent(Bool.self, forKey: .allowRunItTwice)
        allowRabbitHunt = try container.decodeIfPresent(Bool.self, forKey: .allowRabbitHunt)
        if container.contains(.bots), try container.decodeNil(forKey: .bots) { nulls.insert(.bots) }
        if container.contains(.buyIn), try container.decodeNil(forKey: .buyIn) { nulls.insert(.buyIn) }
        if container.contains(.name), try container.decodeNil(forKey: .name) { nulls.insert(.name) }
        if container.contains(.smallBlind), try container.decodeNil(forKey: .smallBlind) { nulls.insert(.smallBlind) }
        if container.contains(.ante), try container.decodeNil(forKey: .ante) { nulls.insert(.ante) }
        if container.contains(.maxBuyInBB), try container.decodeNil(forKey: .maxBuyInBB) { nulls.insert(.maxBuyInBB) }
        if container.contains(.actionSeconds), try container.decodeNil(forKey: .actionSeconds) { nulls.insert(.actionSeconds) }
        if container.contains(.timeBankSeconds), try container.decodeNil(forKey: .timeBankSeconds) { nulls.insert(.timeBankSeconds) }
        if container.contains(.seatBots), try container.decodeNil(forKey: .seatBots) { nulls.insert(.seatBots) }
        if container.contains(.allowRunItTwice), try container.decodeNil(forKey: .allowRunItTwice) { nulls.insert(.allowRunItTwice) }
        if container.contains(.allowRabbitHunt), try container.decodeNil(forKey: .allowRabbitHunt) { nulls.insert(.allowRabbitHunt) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(seats, forKey: .seats)
        if let bots { try container.encode(bots, forKey: .bots) } else if nulls.contains(.bots) { try container.encodeNil(forKey: .bots) }
        try container.encodeIfPresent(bigBlind, forKey: .bigBlind)
        if let buyIn { try container.encode(buyIn, forKey: .buyIn) } else if nulls.contains(.buyIn) { try container.encodeNil(forKey: .buyIn) }
        try container.encodeIfPresent(isPrivate, forKey: .isPrivate)
        if let name { try container.encode(name, forKey: .name) } else if nulls.contains(.name) { try container.encodeNil(forKey: .name) }
        if let smallBlind { try container.encode(smallBlind, forKey: .smallBlind) } else if nulls.contains(.smallBlind) { try container.encodeNil(forKey: .smallBlind) }
        if let ante { try container.encode(ante, forKey: .ante) } else if nulls.contains(.ante) { try container.encodeNil(forKey: .ante) }
        if let maxBuyInBB { try container.encode(maxBuyInBB, forKey: .maxBuyInBB) } else if nulls.contains(.maxBuyInBB) { try container.encodeNil(forKey: .maxBuyInBB) }
        if let actionSeconds { try container.encode(actionSeconds, forKey: .actionSeconds) } else if nulls.contains(.actionSeconds) { try container.encodeNil(forKey: .actionSeconds) }
        if let timeBankSeconds { try container.encode(timeBankSeconds, forKey: .timeBankSeconds) } else if nulls.contains(.timeBankSeconds) { try container.encodeNil(forKey: .timeBankSeconds) }
        if let seatBots { try container.encode(seatBots, forKey: .seatBots) } else if nulls.contains(.seatBots) { try container.encodeNil(forKey: .seatBots) }
        if let allowRunItTwice { try container.encode(allowRunItTwice, forKey: .allowRunItTwice) } else if nulls.contains(.allowRunItTwice) { try container.encodeNil(forKey: .allowRunItTwice) }
        if let allowRabbitHunt { try container.encode(allowRabbitHunt, forKey: .allowRabbitHunt) } else if nulls.contains(.allowRabbitHunt) { try container.encodeNil(forKey: .allowRabbitHunt) }
    }
}

/// `POST /api/tables`, status 201.
public struct NewTableResponse: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int
    /// A private table's invite code.
    public var invite: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case invite
    }

    public init(
        tableID: String,
        seat: Int,
        invite: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.seat = seat
        self.invite = invite
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
        case invite
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        invite = try container.decodeIfPresent(String.self, forKey: .invite)
        if container.contains(.invite), try container.decodeNil(forKey: .invite) { nulls.insert(.invite) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        if let invite { try container.encode(invite, forKey: .invite) } else if nulls.contains(.invite) { try container.encodeNil(forKey: .invite) }
    }
}

public struct Post: Codable, Sendable, Hashable {
    public var seat: Int
    public var kind: PostKind
    public var amount: Int
    public var allIn: Bool

    public init(
        seat: Int,
        kind: PostKind,
        amount: Int,
        allIn: Bool
    ) {
        self.seat = seat
        self.kind = kind
        self.amount = amount
        self.allIn = allIn
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case kind
        case amount
        case allIn = "all_in"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        kind = try container.decode(PostKind.self, forKey: .kind)
        amount = try container.decode(Int.self, forKey: .amount)
        allIn = try container.decode(Bool.self, forKey: .allIn)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(kind, forKey: .kind)
        try container.encode(amount, forKey: .amount)
        try container.encode(allIn, forKey: .allIn)
    }
}

/// A value this build does not know decodes as itself.
public struct PostKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let ante = PostKind(rawValue: "ante")
    public static let smallBlind = PostKind(rawValue: "small_blind")
    public static let bigBlind = PostKind(rawValue: "big_blind")

    /// The values this build knows, in the protocol's order.
    public static let known: [PostKind] = [
        .ante,
        .smallBlind,
        .bigBlind,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

public struct PotResult: Codable, Sendable, Hashable {
    public var amount: Int
    public var eligible: [Int]
    public var winners: [Int]
    /// Chips each winner took, in the order of winners.
    public var shares: [Int]

    public init(
        amount: Int,
        eligible: [Int],
        winners: [Int],
        shares: [Int]
    ) {
        self.amount = amount
        self.eligible = eligible
        self.winners = winners
        self.shares = shares
    }

    enum CodingKeys: String, CodingKey {
        case amount
        case eligible
        case winners
        case shares
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        amount = try container.decode(Int.self, forKey: .amount)
        eligible = try container.decode([Int].self, forKey: .eligible)
        winners = try container.decode([Int].self, forKey: .winners)
        shares = try container.decode([Int].self, forKey: .shares)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(amount, forKey: .amount)
        try container.encode(eligible, forKey: .eligible)
        try container.encode(winners, forKey: .winners)
        try container.encode(shares, forKey: .shares)
    }
}

/// `POST /api/practice`, with an optional body.
public struct PracticeRequest: Codable, Sendable, Hashable {
    /// The bot to practise against, one that plays two seats. Missing: the table's bot, or RiverMind Easy at a new table.
    public var bot: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case bot
    }

    public init(
        bot: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.bot = bot
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case bot
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        bot = try container.decodeIfPresent(String.self, forKey: .bot)
        if container.contains(.bot), try container.decodeNil(forKey: .bot) { nulls.insert(.bot) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let bot { try container.encode(bot, forKey: .bot) } else if nulls.contains(.bot) { try container.encodeNil(forKey: .bot) }
    }
}

/// `POST /api/practice`: the guest's practice table, heads-up against a labelled bot (P6.0b).
///
/// The guest sits with a practice stack that never comes from or goes back to the wallet.
/// Asking again while seated there returns the same table. Asking for another bot
/// changes the opponent, at once between hands and otherwise when the hand ends (P5.7a).
public struct PracticeResponse: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int
    /// False when the guest's practice table was already running.
    public var created: Bool
    /// The kind of bot in the other seat.
    public var bot: String
    /// The practice stack, given again whenever the guest runs out.
    public var stack: Int
    /// The kind that takes the bot's seat when the hand in progress ends.
    public var nextBot: String?
    /// Present when the practice table started as a set-up hand or focused drill (P8.6, P10.6).
    public var setup: PracticeSetup?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case nextBot
        case setup
    }

    public init(
        tableID: String,
        seat: Int,
        created: Bool,
        bot: String,
        stack: Int,
        nextBot: String? = nil,
        setup: PracticeSetup? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.seat = seat
        self.created = created
        self.bot = bot
        self.stack = stack
        self.nextBot = nextBot
        self.setup = setup
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
        case created
        case bot
        case stack
        case nextBot = "next_bot"
        case setup
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        created = try container.decode(Bool.self, forKey: .created)
        bot = try container.decode(String.self, forKey: .bot)
        stack = try container.decode(Int.self, forKey: .stack)
        nextBot = try container.decodeIfPresent(String.self, forKey: .nextBot)
        setup = try container.decodeIfPresent(PracticeSetup.self, forKey: .setup)
        if container.contains(.nextBot), try container.decodeNil(forKey: .nextBot) { nulls.insert(.nextBot) }
        if container.contains(.setup), try container.decodeNil(forKey: .setup) { nulls.insert(.setup) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(created, forKey: .created)
        try container.encode(bot, forKey: .bot)
        try container.encode(stack, forKey: .stack)
        if let nextBot { try container.encode(nextBot, forKey: .nextBot) } else if nulls.contains(.nextBot) { try container.encodeNil(forKey: .nextBot) }
        if let setup { try container.encode(setup, forKey: .setup) } else if nulls.contains(.setup) { try container.encodeNil(forKey: .setup) }
    }
}

/// `POST /api/quick-seat`: a seat at the busiest matching public table, or a new table with bots.
public struct QuickSeatRequest: Codable, Sendable, Hashable {
    public var seats: Int?
    public var bigBlind: Int?
    /// Defaults to as much of the maximum as the wallet holds.
    public var buyIn: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case seats
        case bigBlind
        case buyIn
    }

    public init(
        seats: Int? = nil,
        bigBlind: Int? = nil,
        buyIn: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.seats = seats
        self.bigBlind = bigBlind
        self.buyIn = buyIn
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case bigBlind = "big_blind"
        case buyIn = "buy_in"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seats = try container.decodeIfPresent(Int.self, forKey: .seats)
        bigBlind = try container.decodeIfPresent(Int.self, forKey: .bigBlind)
        buyIn = try container.decodeIfPresent(Int.self, forKey: .buyIn)
        if container.contains(.seats), try container.decodeNil(forKey: .seats) { nulls.insert(.seats) }
        if container.contains(.bigBlind), try container.decodeNil(forKey: .bigBlind) { nulls.insert(.bigBlind) }
        if container.contains(.buyIn), try container.decodeNil(forKey: .buyIn) { nulls.insert(.buyIn) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let seats { try container.encode(seats, forKey: .seats) } else if nulls.contains(.seats) { try container.encodeNil(forKey: .seats) }
        if let bigBlind { try container.encode(bigBlind, forKey: .bigBlind) } else if nulls.contains(.bigBlind) { try container.encodeNil(forKey: .bigBlind) }
        if let buyIn { try container.encode(buyIn, forKey: .buyIn) } else if nulls.contains(.buyIn) { try container.encodeNil(forKey: .buyIn) }
    }
}

/// A value this build does not know decodes as itself.
public struct RaiseKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let bet = RaiseKind(rawValue: "bet")
    public static let raise = RaiseKind(rawValue: "raise")

    /// The values this build knows, in the protocol's order.
    public static let known: [RaiseKind] = [
        .bet,
        .raise,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A preset reaction from a seated person (P4.5).
public struct ReactMessage: Codable, Sendable, Hashable {
    public static let type = "react"

    public var tableID: String
    public var reaction: Reaction

    public init(
        tableID: String,
        reaction: Reaction
    ) {
        self.tableID = tableID
        self.reaction = reaction
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case reaction
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        reaction = try container.decode(Reaction.self, forKey: .reaction)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(reaction, forKey: .reaction)
    }
}

/// Preset reactions (Q-4: no free-text chat in 1.0).
///
/// A value this build does not know decodes as itself.
public struct Reaction: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let hello = Reaction(rawValue: "hello")
    public static let niceHand = Reaction(rawValue: "nice_hand")
    public static let wellPlayed = Reaction(rawValue: "well_played")
    public static let goodGame = Reaction(rawValue: "good_game")
    public static let unlucky = Reaction(rawValue: "unlucky")
    public static let thanks = Reaction(rawValue: "thanks")
    public static let wow = Reaction(rawValue: "wow")
    public static let thinking = Reaction(rawValue: "thinking")

    /// The values this build knows, in the protocol's order.
    public static let known: [Reaction] = [
        .hello,
        .niceHand,
        .wellPlayed,
        .goodGame,
        .unlucky,
        .thanks,
        .wow,
        .thinking,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A seated person's reaction, not sent to anyone who muted or blocked them.
public struct ReactionMessage: Codable, Sendable, Hashable {
    public static let type = "reaction"

    public var tableID: String
    public var seat: Int
    public var name: String
    public var ref: String
    public var reaction: Reaction
    public var text: String

    public init(
        tableID: String,
        seat: Int,
        name: String,
        ref: String,
        reaction: Reaction,
        text: String
    ) {
        self.tableID = tableID
        self.seat = seat
        self.name = name
        self.ref = ref
        self.reaction = reaction
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case seat
        case name
        case ref
        case reaction
        case text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        name = try container.decode(String.self, forKey: .name)
        ref = try container.decode(String.self, forKey: .ref)
        reaction = try container.decode(Reaction.self, forKey: .reaction)
        text = try container.decode(String.self, forKey: .text)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(name, forKey: .name)
        try container.encode(ref, forKey: .ref)
        try container.encode(reaction, forKey: .reaction)
        try container.encode(text, forKey: .text)
    }
}

public struct ReactionOption: Codable, Sendable, Hashable {
    public var kind: Reaction
    public var text: String

    public init(
        kind: Reaction,
        text: String
    ) {
        self.kind = kind
        self.text = text
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case text
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(Reaction.self, forKey: .kind)
        text = try container.decode(String.self, forKey: .text)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(text, forKey: .text)
    }
}

public struct RebuyMessage: Codable, Sendable, Hashable {
    public static let type = "rebuy"

    public var tableID: String
    public var amount: Int

    public init(
        tableID: String,
        amount: Int
    ) {
        self.tableID = tableID
        self.amount = amount
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case amount
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        amount = try container.decode(Int.self, forKey: .amount)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(amount, forKey: .amount)
    }
}

/// Configure automatic between-hand cash-table top-up from the play-chip wallet (P13.3).
public struct SetAutoRebuyMessage: Codable, Sendable, Hashable {
    public static let type = "set_auto_rebuy"

    public var tableID: String
    public var mode: AutoRebuyMode
    /// Target stack in chips (defaults to table max_buy_in).
    public var target: Int?
    /// Trigger threshold in chips for `below_threshold` mode (defaults to table min_buy_in).
    public var threshold: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case target
        case threshold
    }

    public init(
        tableID: String,
        mode: AutoRebuyMode,
        target: Int? = nil,
        threshold: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.mode = mode
        self.target = target
        self.threshold = threshold
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case mode
        case target
        case threshold
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        mode = try container.decode(AutoRebuyMode.self, forKey: .mode)
        target = try container.decodeIfPresent(Int.self, forKey: .target)
        threshold = try container.decodeIfPresent(Int.self, forKey: .threshold)
        if container.contains(.target), try container.decodeNil(forKey: .target) { nulls.insert(.target) }
        if container.contains(.threshold), try container.decodeNil(forKey: .threshold) { nulls.insert(.threshold) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(mode, forKey: .mode)
        if let target { try container.encode(target, forKey: .target) } else if nulls.contains(.target) { try container.encodeNil(forKey: .target) }
        if let threshold { try container.encode(threshold, forKey: .threshold) } else if nulls.contains(.threshold) { try container.encodeNil(forKey: .threshold) }
    }
}

/// Private table host command: pause or resume dealing between hands (P14.1).
public struct HostPauseMessage: Codable, Sendable, Hashable {
    public static let type = "host_pause"

    public var tableID: String
    public var paused: Bool

    public init(
        tableID: String,
        paused: Bool
    ) {
        self.tableID = tableID
        self.paused = paused
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case paused
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        paused = try container.decode(Bool.self, forKey: .paused)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(paused, forKey: .paused)
    }
}

/// Private table host command: add, swap, or remove (null) a bot in a seat (P14.1).
public struct HostBotMessage: Codable, Sendable, Hashable {
    public static let type = "host_bot"

    public var tableID: String
    public var seat: Int
    public var bot: String?

    public init(
        tableID: String,
        seat: Int,
        bot: String? = nil
    ) {
        self.tableID = tableID
        self.seat = seat
        self.bot = bot
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case seat
        case bot
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        bot = try container.decodeIfPresent(String.self, forKey: .bot)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        if let bot { try container.encode(bot, forKey: .bot) } else { try container.encodeNil(forKey: .bot) }
    }
}

/// Private table host command: remove a seated player cleanly (P14.1).
public struct HostKickMessage: Codable, Sendable, Hashable {
    public static let type = "host_kick"

    public var tableID: String
    public var seat: Int

    public init(
        tableID: String,
        seat: Int
    ) {
        self.tableID = tableID
        self.seat = seat
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case seat
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
    }
}

/// Vote to accept or decline running it twice during an all-in prompt on a private table (P14.1).
public struct RunItTwiceVoteMessage: Codable, Sendable, Hashable {
    public static let type = "run_it_twice_vote"

    public var tableID: String
    public var accept: Bool

    public init(
        tableID: String,
        accept: Bool
    ) {
        self.tableID = tableID
        self.accept = accept
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case accept
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        accept = try container.decode(Bool.self, forKey: .accept)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(accept, forKey: .accept)
    }
}

/// Reveal the next board street after an uncontested pre-river fold on a private table (P14.1).
public struct RabbitHuntMessage: Codable, Sendable, Hashable {
    public static let type = "rabbit_hunt"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

public struct RefreshMessage: Codable, Sendable, Hashable {
    public static let type = "refresh"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// Voluntarily reveal your mucked or uncontested winning hand after the hand ends (P8.1).
public struct ShowCardsMessage: Codable, Sendable, Hashable {
    public static let type = "show_cards"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// Explicitly muck (keep hidden) your hand after the hand ends, dismissing the show prompt (P8.1).
public struct MuckCardsMessage: Codable, Sendable, Hashable {
    public static let type = "muck_cards"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// Whether the page or app is on screen (P11.5): a player whose every socket at a table
/// says it is not gets a push notification when about 10 seconds of their turn are left.
/// Optional to send; a client that never sends it counts as on screen while connected.
public struct VisibilityMessage: Codable, Sendable, Hashable {
    public static let type = "visibility"

    public var tableID: String
    public var visible: Bool

    public init(
        tableID: String,
        visible: Bool
    ) {
        self.tableID = tableID
        self.visible = visible
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case visible
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        visible = try container.decode(Bool.self, forKey: .visible)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(visible, forKey: .visible)
    }
}

public struct RelationItem: Codable, Sendable, Hashable {
    public var ref: String
    public var name: String
    public var kind: RelationKind

    public init(
        ref: String,
        name: String,
        kind: RelationKind
    ) {
        self.ref = ref
        self.name = name
        self.kind = kind
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case name
        case kind
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        ref = try container.decode(String.self, forKey: .ref)
        name = try container.decode(String.self, forKey: .name)
        kind = try container.decode(RelationKind.self, forKey: .kind)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(ref, forKey: .ref)
        try container.encode(name, forKey: .name)
        try container.encode(kind, forKey: .kind)
    }
}

/// A value this build does not know decodes as itself.
public struct RelationKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let mute = RelationKind(rawValue: "mute")
    public static let block = RelationKind(rawValue: "block")

    /// The values this build knows, in the protocol's order.
    public static let known: [RelationKind] = [
        .mute,
        .block,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `PUT /api/relations`: mute or block the person in a seat.
public struct RelationRequest: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int
    public var kind: RelationKind

    public init(
        tableID: String,
        seat: Int,
        kind: RelationKind
    ) {
        self.tableID = tableID
        self.seat = seat
        self.kind = kind
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
        case kind
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        kind = try container.decode(RelationKind.self, forKey: .kind)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(kind, forKey: .kind)
    }
}

/// `GET /api/relations`, and `PUT` and `DELETE /api/relations/{ref}`: everyone the viewer muted or blocked.
public struct RelationsResponse: Codable, Sendable, Hashable {
    public var players: [RelationItem]

    public init(
        players: [RelationItem]
    ) {
        self.players = players
    }

    enum CodingKeys: String, CodingKey {
        case players
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        players = try container.decode([RelationItem].self, forKey: .players)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(players, forKey: .players)
    }
}

/// `voice` is something said in table voice (P4C.8), of which no recording exists.
///
/// A value this build does not know decodes as itself.
public struct ReportReason: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let handle = ReportReason(rawValue: "handle")
    public static let abuse = ReportReason(rawValue: "abuse")
    public static let collusion = ReportReason(rawValue: "collusion")
    public static let other = ReportReason(rawValue: "other")
    public static let voice = ReportReason(rawValue: "voice")

    /// The values this build knows, in the protocol's order.
    public static let known: [ReportReason] = [
        .handle,
        .abuse,
        .collusion,
        .other,
        .voice,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `POST /api/reports`: report the person in a seat, for review.
public struct ReportRequest: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int
    public var reason: ReportReason

    public init(
        tableID: String,
        seat: Int,
        reason: ReportReason
    ) {
        self.tableID = tableID
        self.seat = seat
        self.reason = reason
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
        case reason
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        reason = try container.decode(ReportReason.self, forKey: .reason)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(reason, forKey: .reason)
    }
}

/// `POST /api/reports`, status 201.
public struct ReportResponse: Codable, Sendable, Hashable {
    /// False when the same report was already made today; it counts once.
    public var recorded: Bool

    public init(
        recorded: Bool
    ) {
        self.recorded = recorded
    }

    enum CodingKeys: String, CodingKey {
        case recorded
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        recorded = try container.decode(Bool.self, forKey: .recorded)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(recorded, forKey: .recorded)
    }
}

/// A seat held for a player while they buy in (rule 2.4).
public struct SeatHold: Codable, Sendable, Hashable {
    public var seat: Int
    public var name: String
    /// False while a bot plays out the hand before giving up the seat.
    public var ready: Bool
    /// When the hold runs out; null until it is ready.
    public var until: Double?

    public init(
        seat: Int,
        name: String,
        ready: Bool,
        until: Double? = nil
    ) {
        self.seat = seat
        self.name = name
        self.ready = ready
        self.until = until
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case name
        case ready
        case until
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        name = try container.decode(String.self, forKey: .name)
        ready = try container.decode(Bool.self, forKey: .ready)
        until = try container.decodeIfPresent(Double.self, forKey: .until)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(name, forKey: .name)
        try container.encode(ready, forKey: .ready)
        if let until { try container.encode(until, forKey: .until) } else { try container.encodeNil(forKey: .until) }
    }
}

/// An occupied seat as the viewer may see it.
public struct SeatInfo: Codable, Sendable, Hashable {
    public var seat: Int
    public var name: String
    public var kind: SeatKind
    /// A person's public reference, the same at every table, for mutes and blocks; null for bots.
    public var ref: String?
    /// The bot kind for a bot seat (bots are always labelled).
    public var bot: String?
    /// Chips behind right now.
    public var stack: Int
    /// Chips put in on the current street.
    public var bet: Int
    /// Dealt into the hand in progress and not folded.
    public var inHand: Bool
    public var folded: Bool
    public var allIn: Bool
    public var sittingOut: Bool
    public var leaving: Bool
    public var connected: Bool
    /// Holds cards in the hand in progress, shown or not.
    public var hasCards: Bool
    /// The viewer's own cards, or cards shown at showdown; null when hidden.
    public var cards: [Card]?
    /// True after a hand ends when this seat mucked its hand unseen (P8.1).
    public var mucked: Bool?
    /// True when this cash seat is queued to sit out right before posting the next big blind (P13.1).
    public var sitOutNextBB: Bool?
    /// True when this seat is the current host of a private home-game table (P14.1).
    public var host: Bool?

    public init(
        seat: Int,
        name: String,
        kind: SeatKind,
        ref: String? = nil,
        bot: String? = nil,
        stack: Int,
        bet: Int,
        inHand: Bool,
        folded: Bool,
        allIn: Bool,
        sittingOut: Bool,
        leaving: Bool,
        connected: Bool,
        hasCards: Bool,
        cards: [Card]? = nil,
        mucked: Bool? = nil,
        sitOutNextBB: Bool? = nil,
        host: Bool? = nil
    ) {
        self.seat = seat
        self.name = name
        self.kind = kind
        self.ref = ref
        self.bot = bot
        self.stack = stack
        self.bet = bet
        self.inHand = inHand
        self.folded = folded
        self.allIn = allIn
        self.sittingOut = sittingOut
        self.leaving = leaving
        self.connected = connected
        self.hasCards = hasCards
        self.cards = cards
        self.mucked = mucked
        self.sitOutNextBB = sitOutNextBB
        self.host = host
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case name
        case kind
        case ref
        case bot
        case stack
        case bet
        case inHand = "in_hand"
        case folded
        case allIn = "all_in"
        case sittingOut = "sitting_out"
        case leaving
        case connected
        case hasCards = "has_cards"
        case cards
        case mucked
        case sitOutNextBB = "sit_out_next_bb"
        case host
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        name = try container.decode(String.self, forKey: .name)
        kind = try container.decode(SeatKind.self, forKey: .kind)
        ref = try container.decodeIfPresent(String.self, forKey: .ref)
        bot = try container.decodeIfPresent(String.self, forKey: .bot)
        stack = try container.decode(Int.self, forKey: .stack)
        bet = try container.decode(Int.self, forKey: .bet)
        inHand = try container.decode(Bool.self, forKey: .inHand)
        folded = try container.decode(Bool.self, forKey: .folded)
        allIn = try container.decode(Bool.self, forKey: .allIn)
        sittingOut = try container.decode(Bool.self, forKey: .sittingOut)
        leaving = try container.decode(Bool.self, forKey: .leaving)
        connected = try container.decode(Bool.self, forKey: .connected)
        hasCards = try container.decode(Bool.self, forKey: .hasCards)
        cards = try container.decodeIfPresent([Card].self, forKey: .cards)
        mucked = try container.decodeIfPresent(Bool.self, forKey: .mucked)
        sitOutNextBB = try container.decodeIfPresent(Bool.self, forKey: .sitOutNextBB)
        host = try container.decodeIfPresent(Bool.self, forKey: .host)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(name, forKey: .name)
        try container.encode(kind, forKey: .kind)
        if let ref { try container.encode(ref, forKey: .ref) } else { try container.encodeNil(forKey: .ref) }
        if let bot { try container.encode(bot, forKey: .bot) } else { try container.encodeNil(forKey: .bot) }
        try container.encode(stack, forKey: .stack)
        try container.encode(bet, forKey: .bet)
        try container.encode(inHand, forKey: .inHand)
        try container.encode(folded, forKey: .folded)
        try container.encode(allIn, forKey: .allIn)
        try container.encode(sittingOut, forKey: .sittingOut)
        try container.encode(leaving, forKey: .leaving)
        try container.encode(connected, forKey: .connected)
        try container.encode(hasCards, forKey: .hasCards)
        if let cards { try container.encode(cards, forKey: .cards) } else { try container.encodeNil(forKey: .cards) }
        try container.encodeIfPresent(mucked, forKey: .mucked)
        try container.encodeIfPresent(sitOutNextBB, forKey: .sitOutNextBB)
        try container.encodeIfPresent(host, forKey: .host)
    }
}

/// A value this build does not know decodes as itself.
public struct SeatKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let human = SeatKind(rawValue: "human")
    public static let bot = SeatKind(rawValue: "bot")

    /// The values this build knows, in the protocol's order.
    public static let known: [SeatKind] = [
        .human,
        .bot,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `POST /api/tables/{table_id}/seat`: hold a seat and, unless `hold_only`, buy in and sit in it.
public struct SeatRequest: Codable, Sendable, Hashable {
    /// A seat to take; by default the server picks one.
    public var seat: Int?
    /// Defaults to as much of the maximum as the wallet holds.
    public var buyIn: Int?
    /// Only hold the seat, to buy in later with a `sit` message.
    public var holdOnly: Bool?
    /// Needed for a private table.
    public var invite: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case seat
        case buyIn
        case invite
    }

    public init(
        seat: Int? = nil,
        buyIn: Int? = nil,
        holdOnly: Bool? = nil,
        invite: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.seat = seat
        self.buyIn = buyIn
        self.holdOnly = holdOnly
        self.invite = invite
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case buyIn = "buy_in"
        case holdOnly = "hold_only"
        case invite
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decodeIfPresent(Int.self, forKey: .seat)
        buyIn = try container.decodeIfPresent(Int.self, forKey: .buyIn)
        holdOnly = try container.decodeIfPresent(Bool.self, forKey: .holdOnly)
        invite = try container.decodeIfPresent(String.self, forKey: .invite)
        if container.contains(.seat), try container.decodeNil(forKey: .seat) { nulls.insert(.seat) }
        if container.contains(.buyIn), try container.decodeNil(forKey: .buyIn) { nulls.insert(.buyIn) }
        if container.contains(.invite), try container.decodeNil(forKey: .invite) { nulls.insert(.invite) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let seat { try container.encode(seat, forKey: .seat) } else if nulls.contains(.seat) { try container.encodeNil(forKey: .seat) }
        if let buyIn { try container.encode(buyIn, forKey: .buyIn) } else if nulls.contains(.buyIn) { try container.encodeNil(forKey: .buyIn) }
        try container.encodeIfPresent(holdOnly, forKey: .holdOnly)
        if let invite { try container.encode(invite, forKey: .invite) } else if nulls.contains(.invite) { try container.encodeNil(forKey: .invite) }
    }
}

/// `POST /api/tables/{table_id}/seat` and `POST /api/quick-seat`.
public struct SeatResponse: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int
    /// True when the player now sits at the table.
    public var seated: Bool
    /// When not seated: the held seat. Sit in it with a `sit` message once it is ready.
    public var hold: SeatHold?

    public init(
        tableID: String,
        seat: Int,
        seated: Bool,
        hold: SeatHold? = nil
    ) {
        self.tableID = tableID
        self.seat = seat
        self.seated = seated
        self.hold = hold
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
        case seated
        case hold
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        seated = try container.decode(Bool.self, forKey: .seated)
        hold = try container.decodeIfPresent(SeatHold.self, forKey: .hold)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(seated, forKey: .seated)
        if let hold { try container.encode(hold, forKey: .hold) } else { try container.encodeNil(forKey: .hold) }
    }
}

/// Any message the server sends.
public enum ServerMessage: Codable, Sendable, Hashable {
    case welcome(WelcomeMessage)
    case table(TableMessage)
    case leftTable(LeftTableMessage)
    case tableClosed(TableClosedMessage)
    case reaction(ReactionMessage)
    case error(ErrorMessage)
    /// A message this build does not know, kept whole.
    case unknown(String, JSONValue)

    /// The `type` that names the message.
    public var type: String {
        switch self {
        case .welcome: "welcome"
        case .table: "table"
        case .leftTable: "left_table"
        case .tableClosed: "table_closed"
        case .reaction: "reaction"
        case .error: "error"
        case let .unknown(tag, _): tag
        }
    }

    private enum TagKey: String, CodingKey {
        case tag = "type"
    }

    public init(from decoder: any Decoder) throws {
        let tag = try decoder.container(keyedBy: TagKey.self).decode(String.self, forKey: .tag)
        switch tag {
        case "welcome": self = .welcome(try WelcomeMessage(from: decoder))
        case "table": self = .table(try TableMessage(from: decoder))
        case "left_table": self = .leftTable(try LeftTableMessage(from: decoder))
        case "table_closed": self = .tableClosed(try TableClosedMessage(from: decoder))
        case "reaction": self = .reaction(try ReactionMessage(from: decoder))
        case "error": self = .error(try ErrorMessage(from: decoder))
        default: self = .unknown(tag, try JSONValue(from: decoder))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        switch self {
        case let .welcome(message): try message.encode(to: encoder)
        case let .table(message): try message.encode(to: encoder)
        case let .leftTable(message): try message.encode(to: encoder)
        case let .tableClosed(message): try message.encode(to: encoder)
        case let .reaction(message): try message.encode(to: encoder)
        case let .error(message): try message.encode(to: encoder)
        case let .unknown(_, value): try value.encode(to: encoder)
        }
    }
}

/// `POST /api/session`, with an optional body.
public struct SessionRequest: Codable, Sendable, Hashable {
    /// The bearer token a Phase 3 client kept, to move that player onto a session cookie.
    public var legacyToken: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case legacyToken
    }

    public init(
        legacyToken: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.legacyToken = legacyToken
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case legacyToken = "legacy_token"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        legacyToken = try container.decodeIfPresent(String.self, forKey: .legacyToken)
        if container.contains(.legacyToken), try container.decodeNil(forKey: .legacyToken) { nulls.insert(.legacyToken) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let legacyToken { try container.encode(legacyToken, forKey: .legacyToken) } else if nulls.contains(.legacyToken) { try container.encodeNil(forKey: .legacyToken) }
    }
}

/// `DELETE /api/guest`: delete this guest and their data (P5D.11).
public struct DeleteGuestRequest: Codable, Sendable, Hashable {
    /// Must be true: a body that says so, so that nothing deletes a guest by accident.
    public var confirm: Bool

    public init(
        confirm: Bool
    ) {
        self.confirm = confirm
    }

    enum CodingKeys: String, CodingKey {
        case confirm
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        confirm = try container.decode(Bool.self, forKey: .confirm)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(confirm, forKey: .confirm)
    }
}

/// `DELETE /api/guest`: the guest is deleted, and the session cookie is cleared. No session
/// opens as them again. Their data is gone at once, or, when a hand under way still holds
/// their seat, as soon as that hand ends and their chips are back.
public struct DeleteGuestResponse: Codable, Sendable, Hashable {
    /// True when every trace is already gone; false while a hand under way still holds their seat.
    public var erased: Bool

    public init(
        erased: Bool
    ) {
        self.erased = erased
    }

    enum CodingKeys: String, CodingKey {
        case erased
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        erased = try container.decode(Bool.self, forKey: .erased)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(erased, forKey: .erased)
    }
}

/// `POST /api/session`: the player this browser is. The session itself is in an `HttpOnly` cookie.
public struct SessionResponse: Codable, Sendable, Hashable {
    public var playerID: String
    public var name: String
    /// Whether this request made a new player.
    public var created: Bool
    /// Play chips in the wallet, after any grant or top-up this visit paid.
    public var balance: Int
    /// Whether the player is an account, signed in on this device (P11.1).
    public var signedIn: Bool?
    /// The username they chose, which is also their `name`; null until they choose one (P11.1).
    public var username: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case username
    }

    public init(
        playerID: String,
        name: String,
        created: Bool,
        balance: Int,
        signedIn: Bool? = nil,
        username: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.playerID = playerID
        self.name = name
        self.created = created
        self.balance = balance
        self.signedIn = signedIn
        self.username = username
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case playerID = "player_id"
        case name
        case created
        case balance
        case signedIn = "signed_in"
        case username
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        playerID = try container.decode(String.self, forKey: .playerID)
        name = try container.decode(String.self, forKey: .name)
        created = try container.decode(Bool.self, forKey: .created)
        balance = try container.decode(Int.self, forKey: .balance)
        signedIn = try container.decodeIfPresent(Bool.self, forKey: .signedIn)
        username = try container.decodeIfPresent(String.self, forKey: .username)
        if container.contains(.username), try container.decodeNil(forKey: .username) { nulls.insert(.username) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(playerID, forKey: .playerID)
        try container.encode(name, forKey: .name)
        try container.encode(created, forKey: .created)
        try container.encode(balance, forKey: .balance)
        try container.encodeIfPresent(signedIn, forKey: .signedIn)
        if let username { try container.encode(username, forKey: .username) } else if nulls.contains(.username) { try container.encodeNil(forKey: .username) }
    }
}

/// `GET /api/account`: who this device plays as (P11.1). A guest has no account;
/// one who signs in keeps their guest's chips, hands and stats as their account's.
public struct AccountResponse: Codable, Sendable, Hashable {
    /// The name others see: the username, or the guest's handle until one is chosen.
    public var name: String
    /// Whether this device is signed in to an account.
    public var signedIn: Bool
    /// How the account signs in; null for a guest.
    public var provider: SignInProvider?
    /// When the account was made, in seconds since the epoch; null for a guest.
    public var since: Double?
    /// The chosen username, or null.
    public var username: String?
    /// When the username may next change, in seconds since the epoch, or null when it may
    /// change now. A change of case alone is always allowed.
    public var usernameChangeAt: Double?
    /// The sign-in providers this server offers.
    public var signIn: [SignInProvider]
    /// Whether the account shows on the leaderboards and its profile to others (P11.3);
    /// absent before P11.3. A guest is never listed.
    public var listed: Bool?

    public init(
        name: String,
        signedIn: Bool,
        provider: SignInProvider? = nil,
        since: Double? = nil,
        username: String? = nil,
        usernameChangeAt: Double? = nil,
        signIn: [SignInProvider],
        listed: Bool? = nil
    ) {
        self.name = name
        self.signedIn = signedIn
        self.provider = provider
        self.since = since
        self.username = username
        self.usernameChangeAt = usernameChangeAt
        self.signIn = signIn
        self.listed = listed
    }

    enum CodingKeys: String, CodingKey {
        case name
        case signedIn = "signed_in"
        case provider
        case since
        case username
        case usernameChangeAt = "username_change_at"
        case signIn = "sign_in"
        case listed
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        name = try container.decode(String.self, forKey: .name)
        signedIn = try container.decode(Bool.self, forKey: .signedIn)
        provider = try container.decodeIfPresent(SignInProvider.self, forKey: .provider)
        since = try container.decodeIfPresent(Double.self, forKey: .since)
        username = try container.decodeIfPresent(String.self, forKey: .username)
        usernameChangeAt = try container.decodeIfPresent(Double.self, forKey: .usernameChangeAt)
        signIn = try container.decode([SignInProvider].self, forKey: .signIn)
        listed = try container.decodeIfPresent(Bool.self, forKey: .listed)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(name, forKey: .name)
        try container.encode(signedIn, forKey: .signedIn)
        if let provider { try container.encode(provider, forKey: .provider) } else { try container.encodeNil(forKey: .provider) }
        if let since { try container.encode(since, forKey: .since) } else { try container.encodeNil(forKey: .since) }
        if let username { try container.encode(username, forKey: .username) } else { try container.encodeNil(forKey: .username) }
        if let usernameChangeAt { try container.encode(usernameChangeAt, forKey: .usernameChangeAt) } else { try container.encodeNil(forKey: .usernameChangeAt) }
        try container.encode(signIn, forKey: .signIn)
        try container.encodeIfPresent(listed, forKey: .listed)
    }
}

/// `PUT /api/account/username`: choose or change the username (P11.1). Only for an account.
public struct UsernameRequest: Codable, Sendable, Hashable {
    /// 3 to 20 letters, digits and underscores, starting with a letter; unique whatever its case.
    public var username: String

    public init(
        username: String
    ) {
        self.username = username
    }

    enum CodingKeys: String, CodingKey {
        case username
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        username = try container.decode(String.self, forKey: .username)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(username, forKey: .username)
    }
}

/// `POST /api/account/sign-out`: sign this device out (P11.1). The session cookie is cleared,
/// and the next `POST /api/session` makes a new guest. The account keeps everything.
public struct SignOutRequest: Codable, Sendable, Hashable {
    /// Also end every other device's session of this account.
    public var everywhere: Bool?

    public init(
        everywhere: Bool? = nil
    ) {
        self.everywhere = everywhere
    }

    enum CodingKeys: String, CodingKey {
        case everywhere
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        everywhere = try container.decodeIfPresent(Bool.self, forKey: .everywhere)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(everywhere, forKey: .everywhere)
    }
}

/// `POST /api/auth/app`: the app finishes a sign-in begun in a web authentication session
/// (P11.1). `code` came back on the app's callback URL; `verifier` is the secret whose
/// SHA-256 (base64url) the app sent as `app_challenge` to `/api/auth/google/start`. The
/// answer sets the session cookie of the account, and is the account.
public struct AppSignInRequest: Codable, Sendable, Hashable {
    public var code: String
    public var verifier: String

    public init(
        code: String,
        verifier: String
    ) {
        self.code = code
        self.verifier = verifier
    }

    enum CodingKeys: String, CodingKey {
        case code
        case verifier
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        code = try container.decode(String.self, forKey: .code)
        verifier = try container.decode(String.self, forKey: .verifier)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(code, forKey: .code)
        try container.encode(verifier, forKey: .verifier)
    }
}

/// `POST /api/auth/apple`: the app signs in with Apple (D-42) with what Apple's sheet gave
/// it, asking for no name or email. `nonce` is the random string whose SHA-256 (hex) the
/// app put in its request to Apple; it is good for one sign-in. The answer sets the session
/// cookie of the account, and is the account, as `POST /api/auth/app`'s does.
public struct AppleSignInRequest: Codable, Sendable, Hashable {
    public var identityToken: String
    /// The one-time authorization code, redeemed to revoke the sign-in if the account is deleted.
    public var authorizationCode: String?
    public var nonce: String

    public init(
        identityToken: String,
        authorizationCode: String? = nil,
        nonce: String
    ) {
        self.identityToken = identityToken
        self.authorizationCode = authorizationCode
        self.nonce = nonce
    }

    enum CodingKeys: String, CodingKey {
        case identityToken = "identity_token"
        case authorizationCode = "authorization_code"
        case nonce
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        identityToken = try container.decode(String.self, forKey: .identityToken)
        authorizationCode = try container.decodeIfPresent(String.self, forKey: .authorizationCode)
        nonce = try container.decode(String.self, forKey: .nonce)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(identityToken, forKey: .identityToken)
        if let authorizationCode { try container.encode(authorizationCode, forKey: .authorizationCode) } else { try container.encodeNil(forKey: .authorizationCode) }
        try container.encode(nonce, forKey: .nonce)
    }
}

public struct SitInMessage: Codable, Sendable, Hashable {
    public static let type = "sit_in"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

public struct SitMessage: Codable, Sendable, Hashable {
    public static let type = "sit"

    public var tableID: String
    public var seat: Int
    public var buyIn: Int

    public init(
        tableID: String,
        seat: Int,
        buyIn: Int
    ) {
        self.tableID = tableID
        self.seat = seat
        self.buyIn = buyIn
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case seat
        case buyIn = "buy_in"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        seat = try container.decode(Int.self, forKey: .seat)
        buyIn = try container.decode(Int.self, forKey: .buyIn)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(seat, forKey: .seat)
        try container.encode(buyIn, forKey: .buyIn)
    }
}

public struct SitOutMessage: Codable, Sendable, Hashable {
    public static let type = "sit_out"

    public var tableID: String

    public init(
        tableID: String
    ) {
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
    }
}

/// Toggle sitting out automatically right before posting the next big blind (P13.1, cash tables).
public struct SitOutNextBbMessage: Codable, Sendable, Hashable {
    public static let type = "sit_out_next_bb"

    public var tableID: String
    public var enabled: Bool

    public init(
        tableID: String,
        enabled: Bool
    ) {
        self.tableID = tableID
        self.enabled = enabled
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case enabled
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        enabled = try container.decode(Bool.self, forKey: .enabled)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(enabled, forKey: .enabled)
    }
}

public struct Stakes: Codable, Sendable, Hashable {
    public var smallBlind: Int
    public var bigBlind: Int

    public init(
        smallBlind: Int,
        bigBlind: Int
    ) {
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
    }

    enum CodingKeys: String, CodingKey {
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
    }
}

/// A value this build does not know decodes as itself.
public struct Street: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let preFlop = Street(rawValue: "pre-flop")
    public static let flop = Street(rawValue: "flop")
    public static let turn = Street(rawValue: "turn")
    public static let river = Street(rawValue: "river")

    /// The values this build knows, in the protocol's order.
    public static let known: [Street] = [
        .preFlop,
        .flop,
        .turn,
        .river,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A value this build does not know decodes as itself.
public struct Suit: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let spades = Suit(rawValue: "spades")
    public static let hearts = Suit(rawValue: "hearts")
    public static let diamonds = Suit(rawValue: "diamonds")
    public static let clubs = Suit(rawValue: "clubs")

    /// The values this build knows, in the protocol's order.
    public static let known: [Suit] = [
        .spades,
        .hearts,
        .diamonds,
        .clubs,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

public struct TableClosedMessage: Codable, Sendable, Hashable {
    public static let type = "table_closed"

    public var tableID: String
    public var message: String

    public init(
        tableID: String,
        message: String
    ) {
        self.tableID = tableID
        self.message = message
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case message
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        message = try container.decode(String.self, forKey: .message)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(message, forKey: .message)
    }
}

/// A public change at a table.
public struct TableEvent: Codable, Sendable, Hashable {
    /// Increases by one per event at a table.
    public var seq: Int
    public var kind: EventKind
    public var seat: Int?
    public var name: String?
    public var amount: Int?
    public var added: Int?
    public var allIn: Bool?
    public var action: ActionKind?
    public var street: Street?
    public var cards: [Card]?
    public var reason: String?
    public var handNo: Int?
    public var count: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case seat
        case name
        case amount
        case added
        case allIn
        case action
        case street
        case cards
        case reason
        case handNo
        case count
    }

    public init(
        seq: Int,
        kind: EventKind,
        seat: Int? = nil,
        name: String? = nil,
        amount: Int? = nil,
        added: Int? = nil,
        allIn: Bool? = nil,
        action: ActionKind? = nil,
        street: Street? = nil,
        cards: [Card]? = nil,
        reason: String? = nil,
        handNo: Int? = nil,
        count: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.seq = seq
        self.kind = kind
        self.seat = seat
        self.name = name
        self.amount = amount
        self.added = added
        self.allIn = allIn
        self.action = action
        self.street = street
        self.cards = cards
        self.reason = reason
        self.handNo = handNo
        self.count = count
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case seq
        case kind
        case seat
        case name
        case amount
        case added
        case allIn = "all_in"
        case action
        case street
        case cards
        case reason
        case handNo = "hand_no"
        case count
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seq = try container.decode(Int.self, forKey: .seq)
        kind = try container.decode(EventKind.self, forKey: .kind)
        seat = try container.decodeIfPresent(Int.self, forKey: .seat)
        name = try container.decodeIfPresent(String.self, forKey: .name)
        amount = try container.decodeIfPresent(Int.self, forKey: .amount)
        added = try container.decodeIfPresent(Int.self, forKey: .added)
        allIn = try container.decodeIfPresent(Bool.self, forKey: .allIn)
        action = try container.decodeIfPresent(ActionKind.self, forKey: .action)
        street = try container.decodeIfPresent(Street.self, forKey: .street)
        cards = try container.decodeIfPresent([Card].self, forKey: .cards)
        reason = try container.decodeIfPresent(String.self, forKey: .reason)
        handNo = try container.decodeIfPresent(Int.self, forKey: .handNo)
        count = try container.decodeIfPresent(Int.self, forKey: .count)
        if container.contains(.seat), try container.decodeNil(forKey: .seat) { nulls.insert(.seat) }
        if container.contains(.name), try container.decodeNil(forKey: .name) { nulls.insert(.name) }
        if container.contains(.amount), try container.decodeNil(forKey: .amount) { nulls.insert(.amount) }
        if container.contains(.added), try container.decodeNil(forKey: .added) { nulls.insert(.added) }
        if container.contains(.allIn), try container.decodeNil(forKey: .allIn) { nulls.insert(.allIn) }
        if container.contains(.action), try container.decodeNil(forKey: .action) { nulls.insert(.action) }
        if container.contains(.street), try container.decodeNil(forKey: .street) { nulls.insert(.street) }
        if container.contains(.cards), try container.decodeNil(forKey: .cards) { nulls.insert(.cards) }
        if container.contains(.reason), try container.decodeNil(forKey: .reason) { nulls.insert(.reason) }
        if container.contains(.handNo), try container.decodeNil(forKey: .handNo) { nulls.insert(.handNo) }
        if container.contains(.count), try container.decodeNil(forKey: .count) { nulls.insert(.count) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seq, forKey: .seq)
        try container.encode(kind, forKey: .kind)
        if let seat { try container.encode(seat, forKey: .seat) } else if nulls.contains(.seat) { try container.encodeNil(forKey: .seat) }
        if let name { try container.encode(name, forKey: .name) } else if nulls.contains(.name) { try container.encodeNil(forKey: .name) }
        if let amount { try container.encode(amount, forKey: .amount) } else if nulls.contains(.amount) { try container.encodeNil(forKey: .amount) }
        if let added { try container.encode(added, forKey: .added) } else if nulls.contains(.added) { try container.encodeNil(forKey: .added) }
        if let allIn { try container.encode(allIn, forKey: .allIn) } else if nulls.contains(.allIn) { try container.encodeNil(forKey: .allIn) }
        if let action { try container.encode(action, forKey: .action) } else if nulls.contains(.action) { try container.encodeNil(forKey: .action) }
        if let street { try container.encode(street, forKey: .street) } else if nulls.contains(.street) { try container.encodeNil(forKey: .street) }
        if let cards { try container.encode(cards, forKey: .cards) } else if nulls.contains(.cards) { try container.encodeNil(forKey: .cards) }
        if let reason { try container.encode(reason, forKey: .reason) } else if nulls.contains(.reason) { try container.encodeNil(forKey: .reason) }
        if let handNo { try container.encode(handNo, forKey: .handNo) } else if nulls.contains(.handNo) { try container.encodeNil(forKey: .handNo) }
        if let count { try container.encode(count, forKey: .count) } else if nulls.contains(.count) { try container.encodeNil(forKey: .count) }
    }
}

/// `GET /api/tables`, with optional filters `seats`, `big_blind` and `open` (only tables with a seat to take).
///
/// Public tables, and private ones the viewer is at, most people first.
public struct TableListResponse: Codable, Sendable, Hashable {
    public var tables: [TableSummary]

    public init(
        tables: [TableSummary]
    ) {
        self.tables = tables
    }

    enum CodingKeys: String, CodingKey {
        case tables
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tables = try container.decode([TableSummary].self, forKey: .tables)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tables, forKey: .tables)
    }
}

/// A table's view after a change, with the events since the last one sent.
public struct TableMessage: Codable, Sendable, Hashable {
    public static let type = "table"

    public var tableID: String
    public var view: TableView
    public var events: [TableEvent]

    public init(
        tableID: String,
        view: TableView,
        events: [TableEvent]
    ) {
        self.tableID = tableID
        self.view = view
        self.events = events
    }

    enum CodingKeys: String, CodingKey {
        case type
        case tableID = "table_id"
        case view
        case events
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        view = try container.decode(TableView.self, forKey: .view)
        events = try container.decode([TableEvent].self, forKey: .events)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(view, forKey: .view)
        try container.encode(events, forKey: .events)
    }
}

public struct TableSettings: Codable, Sendable, Hashable {
    public var seatCount: Int
    public var smallBlind: Int
    public var bigBlind: Int
    public var ante: Int
    public var minBuyIn: Int
    public var maxBuyIn: Int
    public var actionSeconds: Double
    public var timeBankSeconds: Double
    /// Opt-in unanimous Run It Twice house rule enabled (private tables only, P14.1).
    public var allowRunItTwice: Bool?
    /// Opt-in post-fold Rabbit Hunting house rule enabled (private tables only, P14.1).
    public var allowRabbitHunt: Bool?

    public init(
        seatCount: Int,
        smallBlind: Int,
        bigBlind: Int,
        ante: Int,
        minBuyIn: Int,
        maxBuyIn: Int,
        actionSeconds: Double,
        timeBankSeconds: Double,
        allowRunItTwice: Bool? = nil,
        allowRabbitHunt: Bool? = nil
    ) {
        self.seatCount = seatCount
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.ante = ante
        self.minBuyIn = minBuyIn
        self.maxBuyIn = maxBuyIn
        self.actionSeconds = actionSeconds
        self.timeBankSeconds = timeBankSeconds
        self.allowRunItTwice = allowRunItTwice
        self.allowRabbitHunt = allowRabbitHunt
    }

    enum CodingKeys: String, CodingKey {
        case seatCount = "seat_count"
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case ante
        case minBuyIn = "min_buy_in"
        case maxBuyIn = "max_buy_in"
        case actionSeconds = "action_seconds"
        case timeBankSeconds = "time_bank_seconds"
        case allowRunItTwice = "allow_run_it_twice"
        case allowRabbitHunt = "allow_rabbit_hunt"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seatCount = try container.decode(Int.self, forKey: .seatCount)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        ante = try container.decode(Int.self, forKey: .ante)
        minBuyIn = try container.decode(Int.self, forKey: .minBuyIn)
        maxBuyIn = try container.decode(Int.self, forKey: .maxBuyIn)
        actionSeconds = try container.decode(Double.self, forKey: .actionSeconds)
        timeBankSeconds = try container.decode(Double.self, forKey: .timeBankSeconds)
        allowRunItTwice = try container.decodeIfPresent(Bool.self, forKey: .allowRunItTwice)
        allowRabbitHunt = try container.decodeIfPresent(Bool.self, forKey: .allowRabbitHunt)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seatCount, forKey: .seatCount)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(ante, forKey: .ante)
        try container.encode(minBuyIn, forKey: .minBuyIn)
        try container.encode(maxBuyIn, forKey: .maxBuyIn)
        try container.encode(actionSeconds, forKey: .actionSeconds)
        try container.encode(timeBankSeconds, forKey: .timeBankSeconds)
        try container.encodeIfPresent(allowRunItTwice, forKey: .allowRunItTwice)
        try container.encodeIfPresent(allowRabbitHunt, forKey: .allowRabbitHunt)
    }
}

/// A table as the lobby lists it.
public struct TableSummary: Codable, Sendable, Hashable {
    public var tableID: String
    public var name: String
    public var seatCount: Int
    public var smallBlind: Int
    public var bigBlind: Int
    public var minBuyIn: Int
    public var maxBuyIn: Int
    public var isPrivate: Bool
    /// People seated.
    public var people: Int
    /// Bots seated.
    public var bots: Int
    /// Empty seats nobody holds.
    public var freeSeats: Int
    /// Bots' seats a person can claim; the bot leaves when its hand ends.
    public var botSeats: Int
    /// Seats held for players buying in.
    public var holds: Int
    public var waitlist: Int
    /// Hands dealt so far.
    public var handNo: Int
    /// Whether the viewer has a seat here.
    public var seated: Bool
    /// The seat held for the viewer here, if any.
    public var hold: SeatHold?
    /// The viewer's place on the waitlist here, from 1.
    public var waitlistPosition: Int?
    /// Someone the viewer blocked, or who blocked the viewer, is seated here.
    public var blocked: Bool
    /// A tournament table's tournament (P11.6); absent at any other table.
    public var tournament: TournamentInfo?
    /// Optional per-hand ante in chips when non-zero (P13.3).
    public var ante: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case tournament
    }

    public init(
        tableID: String,
        name: String,
        seatCount: Int,
        smallBlind: Int,
        bigBlind: Int,
        minBuyIn: Int,
        maxBuyIn: Int,
        isPrivate: Bool,
        people: Int,
        bots: Int,
        freeSeats: Int,
        botSeats: Int,
        holds: Int,
        waitlist: Int,
        handNo: Int,
        seated: Bool,
        hold: SeatHold? = nil,
        waitlistPosition: Int? = nil,
        blocked: Bool,
        tournament: TournamentInfo? = nil,
        ante: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.name = name
        self.seatCount = seatCount
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.minBuyIn = minBuyIn
        self.maxBuyIn = maxBuyIn
        self.isPrivate = isPrivate
        self.people = people
        self.bots = bots
        self.freeSeats = freeSeats
        self.botSeats = botSeats
        self.holds = holds
        self.waitlist = waitlist
        self.handNo = handNo
        self.seated = seated
        self.hold = hold
        self.waitlistPosition = waitlistPosition
        self.blocked = blocked
        self.tournament = tournament
        self.ante = ante
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case name
        case seatCount = "seat_count"
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case minBuyIn = "min_buy_in"
        case maxBuyIn = "max_buy_in"
        case isPrivate = "private"
        case people
        case bots
        case freeSeats = "free_seats"
        case botSeats = "bot_seats"
        case holds
        case waitlist
        case handNo = "hand_no"
        case seated
        case hold
        case waitlistPosition = "waitlist_position"
        case blocked
        case tournament
        case ante
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        name = try container.decode(String.self, forKey: .name)
        seatCount = try container.decode(Int.self, forKey: .seatCount)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        minBuyIn = try container.decode(Int.self, forKey: .minBuyIn)
        maxBuyIn = try container.decode(Int.self, forKey: .maxBuyIn)
        isPrivate = try container.decode(Bool.self, forKey: .isPrivate)
        people = try container.decode(Int.self, forKey: .people)
        bots = try container.decode(Int.self, forKey: .bots)
        freeSeats = try container.decode(Int.self, forKey: .freeSeats)
        botSeats = try container.decode(Int.self, forKey: .botSeats)
        holds = try container.decode(Int.self, forKey: .holds)
        waitlist = try container.decode(Int.self, forKey: .waitlist)
        handNo = try container.decode(Int.self, forKey: .handNo)
        seated = try container.decode(Bool.self, forKey: .seated)
        hold = try container.decodeIfPresent(SeatHold.self, forKey: .hold)
        waitlistPosition = try container.decodeIfPresent(Int.self, forKey: .waitlistPosition)
        blocked = try container.decode(Bool.self, forKey: .blocked)
        tournament = try container.decodeIfPresent(TournamentInfo.self, forKey: .tournament)
        ante = try container.decodeIfPresent(Int.self, forKey: .ante)
        if container.contains(.tournament), try container.decodeNil(forKey: .tournament) { nulls.insert(.tournament) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(name, forKey: .name)
        try container.encode(seatCount, forKey: .seatCount)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(minBuyIn, forKey: .minBuyIn)
        try container.encode(maxBuyIn, forKey: .maxBuyIn)
        try container.encode(isPrivate, forKey: .isPrivate)
        try container.encode(people, forKey: .people)
        try container.encode(bots, forKey: .bots)
        try container.encode(freeSeats, forKey: .freeSeats)
        try container.encode(botSeats, forKey: .botSeats)
        try container.encode(holds, forKey: .holds)
        try container.encode(waitlist, forKey: .waitlist)
        try container.encode(handNo, forKey: .handNo)
        try container.encode(seated, forKey: .seated)
        if let hold { try container.encode(hold, forKey: .hold) } else { try container.encodeNil(forKey: .hold) }
        if let waitlistPosition { try container.encode(waitlistPosition, forKey: .waitlistPosition) } else { try container.encodeNil(forKey: .waitlistPosition) }
        try container.encode(blocked, forKey: .blocked)
        if let tournament { try container.encode(tournament, forKey: .tournament) } else if nulls.contains(.tournament) { try container.encodeNil(forKey: .tournament) }
        try container.encodeIfPresent(ante, forKey: .ante)
    }
}

/// Everything one player may see at a table.
public struct TableView: Codable, Sendable, Hashable {
    public var tableID: String
    public var name: String
    /// The seq of the last event at the table.
    public var seq: Int
    /// The server's clock when the view was made, for the timers.
    public var serverTime: Double
    public var settings: TableSettings
    /// One entry per seat; null for an empty seat.
    public var seats: [SeatInfo?]
    public var hand: HandInfo?
    public var turn: Turn?
    public var you: You
    public var isPrivate: Bool
    /// A private table's invite code, for its people to share.
    public var invite: String?
    public var holds: [SeatHold]
    /// Players waiting for a seat.
    public var waitlist: Int
    /// A practice table (P6.0b): its chips are not from the wallet, and a player who runs out gets a fresh practice stack with a `rebuy` message.
    public var practice: Bool?
    /// Present when this practice table is playing a set-up hand or focused drill (P8.6, P10.6).
    public var setup: PracticeSetup?
    /// A tournament table's tournament (P11.6); absent at any other table.
    public var tournament: TournamentInfo?
    /// True when a private table host has paused dealing between hands (P14.1).
    public var paused: Bool?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case setup
        case tournament
    }

    public init(
        tableID: String,
        name: String,
        seq: Int,
        serverTime: Double,
        settings: TableSettings,
        seats: [SeatInfo?],
        hand: HandInfo? = nil,
        turn: Turn? = nil,
        you: You,
        isPrivate: Bool,
        invite: String? = nil,
        holds: [SeatHold],
        waitlist: Int,
        practice: Bool? = nil,
        setup: PracticeSetup? = nil,
        tournament: TournamentInfo? = nil,
        paused: Bool? = nil,
        nulls: Set<Null> = []
    ) {
        self.tableID = tableID
        self.name = name
        self.seq = seq
        self.serverTime = serverTime
        self.settings = settings
        self.seats = seats
        self.hand = hand
        self.turn = turn
        self.you = you
        self.isPrivate = isPrivate
        self.invite = invite
        self.holds = holds
        self.waitlist = waitlist
        self.practice = practice
        self.setup = setup
        self.tournament = tournament
        self.paused = paused
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case name
        case seq
        case serverTime = "server_time"
        case settings
        case seats
        case hand
        case turn
        case you
        case isPrivate = "private"
        case invite
        case holds
        case waitlist
        case practice
        case setup
        case tournament
        case paused
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        name = try container.decode(String.self, forKey: .name)
        seq = try container.decode(Int.self, forKey: .seq)
        serverTime = try container.decode(Double.self, forKey: .serverTime)
        settings = try container.decode(TableSettings.self, forKey: .settings)
        seats = try container.decode([SeatInfo?].self, forKey: .seats)
        hand = try container.decodeIfPresent(HandInfo.self, forKey: .hand)
        turn = try container.decodeIfPresent(Turn.self, forKey: .turn)
        you = try container.decode(You.self, forKey: .you)
        isPrivate = try container.decode(Bool.self, forKey: .isPrivate)
        invite = try container.decodeIfPresent(String.self, forKey: .invite)
        holds = try container.decode([SeatHold].self, forKey: .holds)
        waitlist = try container.decode(Int.self, forKey: .waitlist)
        practice = try container.decodeIfPresent(Bool.self, forKey: .practice)
        setup = try container.decodeIfPresent(PracticeSetup.self, forKey: .setup)
        tournament = try container.decodeIfPresent(TournamentInfo.self, forKey: .tournament)
        paused = try container.decodeIfPresent(Bool.self, forKey: .paused)
        if container.contains(.setup), try container.decodeNil(forKey: .setup) { nulls.insert(.setup) }
        if container.contains(.tournament), try container.decodeNil(forKey: .tournament) { nulls.insert(.tournament) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(name, forKey: .name)
        try container.encode(seq, forKey: .seq)
        try container.encode(serverTime, forKey: .serverTime)
        try container.encode(settings, forKey: .settings)
        try container.encode(seats, forKey: .seats)
        if let hand { try container.encode(hand, forKey: .hand) } else { try container.encodeNil(forKey: .hand) }
        if let turn { try container.encode(turn, forKey: .turn) } else { try container.encodeNil(forKey: .turn) }
        try container.encode(you, forKey: .you)
        try container.encode(isPrivate, forKey: .isPrivate)
        if let invite { try container.encode(invite, forKey: .invite) } else { try container.encodeNil(forKey: .invite) }
        try container.encode(holds, forKey: .holds)
        try container.encode(waitlist, forKey: .waitlist)
        try container.encodeIfPresent(practice, forKey: .practice)
        if let setup { try container.encode(setup, forKey: .setup) } else if nulls.contains(.setup) { try container.encodeNil(forKey: .setup) }
        if let tournament { try container.encode(tournament, forKey: .tournament) } else if nulls.contains(.tournament) { try container.encodeNil(forKey: .tournament) }
        try container.encodeIfPresent(paused, forKey: .paused)
    }
}

/// The clock of the seat to act, in seconds since the epoch on the server.
public struct Turn: Codable, Sendable, Hashable {
    public var seat: Int
    /// The seq of this turn's event; an act must carry at least this.
    public var seq: Int
    public var started: Double
    /// When the action time runs out and the time bank starts.
    public var deadline: Double
    /// When the seat is timed out.
    public var final: Double

    public init(
        seat: Int,
        seq: Int,
        started: Double,
        deadline: Double,
        final: Double
    ) {
        self.seat = seat
        self.seq = seq
        self.started = started
        self.deadline = deadline
        self.final = final
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case seq
        case started
        case deadline
        case final
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        seq = try container.decode(Int.self, forKey: .seq)
        started = try container.decode(Double.self, forKey: .started)
        deadline = try container.decode(Double.self, forKey: .deadline)
        final = try container.decode(Double.self, forKey: .final)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(seq, forKey: .seq)
        try container.encode(started, forKey: .started)
        try container.encode(deadline, forKey: .deadline)
        try container.encode(final, forKey: .final)
    }
}

public struct Uncalled: Codable, Sendable, Hashable {
    public var seat: Int
    public var amount: Int

    public init(
        seat: Int,
        amount: Int
    ) {
        self.seat = seat
        self.amount = amount
    }

    enum CodingKeys: String, CodingKey {
        case seat
        case amount
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seat = try container.decode(Int.self, forKey: .seat)
        amount = try container.decode(Int.self, forKey: .amount)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(seat, forKey: .seat)
        try container.encode(amount, forKey: .amount)
    }
}

/// `POST /api/tables/{table_id}/waitlist`: wait for a seat at a full table.
public struct WaitlistRequest: Codable, Sendable, Hashable {
    /// Needed for a private table.
    public var invite: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case invite
    }

    public init(
        invite: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.invite = invite
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case invite
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        invite = try container.decodeIfPresent(String.self, forKey: .invite)
        if container.contains(.invite), try container.decodeNil(forKey: .invite) { nulls.insert(.invite) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let invite { try container.encode(invite, forKey: .invite) } else if nulls.contains(.invite) { try container.encodeNil(forKey: .invite) }
    }
}

public struct WaitlistResponse: Codable, Sendable, Hashable {
    public var tableID: String
    /// The player's place in line, from 1.
    public var position: Int

    public init(
        tableID: String,
        position: Int
    ) {
        self.tableID = tableID
        self.position = position
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case position
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        position = try container.decode(Int.self, forKey: .position)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(position, forKey: .position)
    }
}

/// `GET /api/wallet` with the session cookie: the balance and the newest entries first.
public struct WalletResponse: Codable, Sendable, Hashable {
    public var balance: Int
    /// The play-money statement (D-1), to show with the chips.
    public var notice: String
    public var entries: [LedgerItem]
    /// What play has won or lost, apart from the free chips (P11.2; absent before it).
    public var bankroll: Bankroll?
    /// The daily bonus and the bust reload, and whether each is available now (P11.2; absent before it).
    public var reloads: [ReloadOffer]?

    public init(
        balance: Int,
        notice: String,
        entries: [LedgerItem],
        bankroll: Bankroll? = nil,
        reloads: [ReloadOffer]? = nil
    ) {
        self.balance = balance
        self.notice = notice
        self.entries = entries
        self.bankroll = bankroll
        self.reloads = reloads
    }

    enum CodingKeys: String, CodingKey {
        case balance
        case notice
        case entries
        case bankroll
        case reloads
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        balance = try container.decode(Int.self, forKey: .balance)
        notice = try container.decode(String.self, forKey: .notice)
        entries = try container.decode([LedgerItem].self, forKey: .entries)
        bankroll = try container.decodeIfPresent(Bankroll.self, forKey: .bankroll)
        reloads = try container.decodeIfPresent([ReloadOffer].self, forKey: .reloads)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(balance, forKey: .balance)
        try container.encode(notice, forKey: .notice)
        try container.encode(entries, forKey: .entries)
        try container.encodeIfPresent(bankroll, forKey: .bankroll)
        try container.encodeIfPresent(reloads, forKey: .reloads)
    }
}

/// A player's bankroll (P11.2): the free chips since the starting grant kept apart from
/// what play won or lost.
public struct Bankroll: Codable, Sendable, Hashable {
    /// Chips at wallet tables now: stacks, chips in a hand under way and waiting rebuys.
    public var chipsInPlay: Int
    public var startingGrant: Int
    /// Free chips since the starting grant: visit top-ups, daily bonuses and bust reloads.
    public var reloadCount: Int
    public var reloaded: Int
    /// `balance + chips_in_play - starting_grant - reloaded`: what play has won or lost.
    public var net: Int

    public init(
        chipsInPlay: Int,
        startingGrant: Int,
        reloadCount: Int,
        reloaded: Int,
        net: Int
    ) {
        self.chipsInPlay = chipsInPlay
        self.startingGrant = startingGrant
        self.reloadCount = reloadCount
        self.reloaded = reloaded
        self.net = net
    }

    enum CodingKeys: String, CodingKey {
        case chipsInPlay = "chips_in_play"
        case startingGrant = "starting_grant"
        case reloadCount = "reload_count"
        case reloaded
        case net
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        chipsInPlay = try container.decode(Int.self, forKey: .chipsInPlay)
        startingGrant = try container.decode(Int.self, forKey: .startingGrant)
        reloadCount = try container.decode(Int.self, forKey: .reloadCount)
        reloaded = try container.decode(Int.self, forKey: .reloaded)
        net = try container.decode(Int.self, forKey: .net)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(chipsInPlay, forKey: .chipsInPlay)
        try container.encode(startingGrant, forKey: .startingGrant)
        try container.encode(reloadCount, forKey: .reloadCount)
        try container.encode(reloaded, forKey: .reloaded)
        try container.encode(net, forKey: .net)
    }
}

/// A value this build does not know decodes as itself.
public struct ReloadKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let daily = ReloadKind(rawValue: "daily")
    public static let bust = ReloadKind(rawValue: "bust")

    /// The values this build knows, in the protocol's order.
    public static let known: [ReloadKind] = [
        .daily,
        .bust,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// A free reload of play chips (P11.2). Play money only (D-1): nothing is ever bought.
public struct ReloadOffer: Codable, Sendable, Hashable {
    public var kind: ReloadKind
    /// Whether it can be claimed now.
    public var available: Bool
    /// The chips it pays now; 0 when not available.
    public var amount: Int
    /// Why it is not available, in words; null when it is.
    public var reason: String?
    /// When it is next due, in seconds since the epoch, when that is a time; otherwise null.
    public var nextAt: Int?
    /// Bust reloads left in the last 24 hours; null for the daily bonus.
    public var left: Int?

    public init(
        kind: ReloadKind,
        available: Bool,
        amount: Int,
        reason: String? = nil,
        nextAt: Int? = nil,
        left: Int? = nil
    ) {
        self.kind = kind
        self.available = available
        self.amount = amount
        self.reason = reason
        self.nextAt = nextAt
        self.left = left
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case available
        case amount
        case reason
        case nextAt = "next_at"
        case left
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(ReloadKind.self, forKey: .kind)
        available = try container.decode(Bool.self, forKey: .available)
        amount = try container.decode(Int.self, forKey: .amount)
        reason = try container.decodeIfPresent(String.self, forKey: .reason)
        nextAt = try container.decodeIfPresent(Int.self, forKey: .nextAt)
        left = try container.decodeIfPresent(Int.self, forKey: .left)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(available, forKey: .available)
        try container.encode(amount, forKey: .amount)
        if let reason { try container.encode(reason, forKey: .reason) } else { try container.encodeNil(forKey: .reason) }
        if let nextAt { try container.encode(nextAt, forKey: .nextAt) } else { try container.encodeNil(forKey: .nextAt) }
        if let left { try container.encode(left, forKey: .left) } else { try container.encodeNil(forKey: .left) }
    }
}

/// `POST /api/wallet/reload`: claim a reload. Answers with the wallet (`WalletResponse`).
public struct ReloadRequest: Codable, Sendable, Hashable {
    public var kind: ReloadKind

    public init(
        kind: ReloadKind
    ) {
        self.kind = kind
    }

    enum CodingKeys: String, CodingKey {
        case kind
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(ReloadKind.self, forKey: .kind)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
    }
}

public struct WelcomeMessage: Codable, Sendable, Hashable {
    public static let type = "welcome"

    public var protocolVersion: Int
    public var playerID: String
    public var name: String

    public init(
        protocolVersion: Int,
        playerID: String,
        name: String
    ) {
        self.protocolVersion = protocolVersion
        self.playerID = playerID
        self.name = name
    }

    enum CodingKeys: String, CodingKey {
        case type
        case protocolVersion = "protocol"
        case playerID = "player_id"
        case name
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        protocolVersion = try container.decode(Int.self, forKey: .protocolVersion)
        playerID = try container.decode(String.self, forKey: .playerID)
        name = try container.decode(String.self, forKey: .name)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(Self.type, forKey: .type)
        try container.encode(protocolVersion, forKey: .protocolVersion)
        try container.encode(playerID, forKey: .playerID)
        try container.encode(name, forKey: .name)
    }
}

public struct You: Codable, Sendable, Hashable {
    public var playerID: String
    /// The viewer's seat, or null when not seated.
    public var seat: Int?
    /// The seat held for the viewer, if any.
    public var hold: SeatHold?
    /// The viewer's place on the waitlist, from 1.
    public var waitlistPosition: Int?
    /// Set when it is the viewer's turn.
    public var legal: Legal?
    public var timeBank: Double?
    public var pendingRebuy: Int
    public var sittingOut: Bool
    public var sittingOutNext: Bool
    /// True after a hand ends when the viewer may voluntarily reveal their hidden cards (P8.1).
    public var canShow: Bool?
    /// True after a hand ends when the viewer may explicitly muck and dismiss the show prompt (P8.1).
    public var canMuck: Bool?
    /// True when the viewer is queued to sit out right before posting the next big blind (P13.1).
    public var sitOutNextBB: Bool?
    /// Active cash-table auto-top-up configuration for the viewer's seat (P13.3).
    public var autoRebuy: AutoRebuyConfig?
    /// Elevated minimum buy-in for this viewer under the 30-minute public rat-holing guard (P13.3).
    public var minBuyInForYou: Int?
    /// True when the viewer is the current host of this private home-game table (P14.1).
    public var host: Bool?
    /// True after an uncontested pre-river fold when the viewer may trigger Rabbit Hunting (P14.1).
    public var canRabbitHunt: Bool?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case autoRebuy
        case minBuyInForYou
    }

    public init(
        playerID: String,
        seat: Int? = nil,
        hold: SeatHold? = nil,
        waitlistPosition: Int? = nil,
        legal: Legal? = nil,
        timeBank: Double? = nil,
        pendingRebuy: Int,
        sittingOut: Bool,
        sittingOutNext: Bool,
        canShow: Bool? = nil,
        canMuck: Bool? = nil,
        sitOutNextBB: Bool? = nil,
        autoRebuy: AutoRebuyConfig? = nil,
        minBuyInForYou: Int? = nil,
        host: Bool? = nil,
        canRabbitHunt: Bool? = nil,
        nulls: Set<Null> = []
    ) {
        self.playerID = playerID
        self.seat = seat
        self.hold = hold
        self.waitlistPosition = waitlistPosition
        self.legal = legal
        self.timeBank = timeBank
        self.pendingRebuy = pendingRebuy
        self.sittingOut = sittingOut
        self.sittingOutNext = sittingOutNext
        self.canShow = canShow
        self.canMuck = canMuck
        self.sitOutNextBB = sitOutNextBB
        self.autoRebuy = autoRebuy
        self.minBuyInForYou = minBuyInForYou
        self.host = host
        self.canRabbitHunt = canRabbitHunt
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case playerID = "player_id"
        case seat
        case hold
        case waitlistPosition = "waitlist_position"
        case legal
        case timeBank = "time_bank"
        case pendingRebuy = "pending_rebuy"
        case sittingOut = "sitting_out"
        case sittingOutNext = "sitting_out_next"
        case canShow = "can_show"
        case canMuck = "can_muck"
        case sitOutNextBB = "sit_out_next_bb"
        case autoRebuy = "auto_rebuy"
        case minBuyInForYou = "min_buy_in_for_you"
        case host
        case canRabbitHunt = "can_rabbit_hunt"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        playerID = try container.decode(String.self, forKey: .playerID)
        seat = try container.decodeIfPresent(Int.self, forKey: .seat)
        hold = try container.decodeIfPresent(SeatHold.self, forKey: .hold)
        waitlistPosition = try container.decodeIfPresent(Int.self, forKey: .waitlistPosition)
        legal = try container.decodeIfPresent(Legal.self, forKey: .legal)
        timeBank = try container.decodeIfPresent(Double.self, forKey: .timeBank)
        pendingRebuy = try container.decode(Int.self, forKey: .pendingRebuy)
        sittingOut = try container.decode(Bool.self, forKey: .sittingOut)
        sittingOutNext = try container.decode(Bool.self, forKey: .sittingOutNext)
        canShow = try container.decodeIfPresent(Bool.self, forKey: .canShow)
        canMuck = try container.decodeIfPresent(Bool.self, forKey: .canMuck)
        sitOutNextBB = try container.decodeIfPresent(Bool.self, forKey: .sitOutNextBB)
        autoRebuy = try container.decodeIfPresent(AutoRebuyConfig.self, forKey: .autoRebuy)
        minBuyInForYou = try container.decodeIfPresent(Int.self, forKey: .minBuyInForYou)
        host = try container.decodeIfPresent(Bool.self, forKey: .host)
        canRabbitHunt = try container.decodeIfPresent(Bool.self, forKey: .canRabbitHunt)
        if container.contains(.autoRebuy), try container.decodeNil(forKey: .autoRebuy) { nulls.insert(.autoRebuy) }
        if container.contains(.minBuyInForYou), try container.decodeNil(forKey: .minBuyInForYou) { nulls.insert(.minBuyInForYou) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(playerID, forKey: .playerID)
        if let seat { try container.encode(seat, forKey: .seat) } else { try container.encodeNil(forKey: .seat) }
        if let hold { try container.encode(hold, forKey: .hold) } else { try container.encodeNil(forKey: .hold) }
        if let waitlistPosition { try container.encode(waitlistPosition, forKey: .waitlistPosition) } else { try container.encodeNil(forKey: .waitlistPosition) }
        if let legal { try container.encode(legal, forKey: .legal) } else { try container.encodeNil(forKey: .legal) }
        if let timeBank { try container.encode(timeBank, forKey: .timeBank) } else { try container.encodeNil(forKey: .timeBank) }
        try container.encode(pendingRebuy, forKey: .pendingRebuy)
        try container.encode(sittingOut, forKey: .sittingOut)
        try container.encode(sittingOutNext, forKey: .sittingOutNext)
        try container.encodeIfPresent(canShow, forKey: .canShow)
        try container.encodeIfPresent(canMuck, forKey: .canMuck)
        try container.encodeIfPresent(sitOutNextBB, forKey: .sitOutNextBB)
        if let autoRebuy { try container.encode(autoRebuy, forKey: .autoRebuy) } else if nulls.contains(.autoRebuy) { try container.encodeNil(forKey: .autoRebuy) }
        if let minBuyInForYou { try container.encode(minBuyInForYou, forKey: .minBuyInForYou) } else if nulls.contains(.minBuyInForYou) { try container.encodeNil(forKey: .minBuyInForYou) }
        try container.encodeIfPresent(host, forKey: .host)
        try container.encodeIfPresent(canRabbitHunt, forKey: .canRabbitHunt)
    }
}

/// A value this build does not know decodes as itself.
public struct TournamentStatus: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let registering = TournamentStatus(rawValue: "registering")
    public static let running = TournamentStatus(rawValue: "running")
    public static let finished = TournamentStatus(rawValue: "finished")
    public static let cancelled = TournamentStatus(rawValue: "cancelled")

    /// The values this build knows, in the protocol's order.
    public static let known: [TournamentStatus] = [
        .registering,
        .running,
        .finished,
        .cancelled,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// Blinds and ante of a tournament level.
public struct TournamentLevel: Codable, Sendable, Hashable {
    public var smallBlind: Int
    public var bigBlind: Int
    public var ante: Int

    public init(
        smallBlind: Int,
        bigBlind: Int,
        ante: Int
    ) {
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.ante = ante
    }

    enum CodingKeys: String, CodingKey {
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case ante
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        ante = try container.decode(Int.self, forKey: .ante)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(ante, forKey: .ante)
    }
}

/// A place a player has taken.
public struct TournamentPlace: Codable, Sendable, Hashable {
    /// 1 for the winner.
    public var place: Int
    public var name: String
    public var bot: Bool
    /// Play chips won; 0 out of the money.
    public var prize: Int
    /// Whether this is the viewer.
    public var you: Bool

    public init(
        place: Int,
        name: String,
        bot: Bool,
        prize: Int,
        you: Bool
    ) {
        self.place = place
        self.name = name
        self.bot = bot
        self.prize = prize
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case place
        case name
        case bot
        case prize
        case you
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        place = try container.decode(Int.self, forKey: .place)
        name = try container.decode(String.self, forKey: .name)
        bot = try container.decode(Bool.self, forKey: .bot)
        prize = try container.decode(Int.self, forKey: .prize)
        you = try container.decode(Bool.self, forKey: .you)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(place, forKey: .place)
        try container.encode(name, forKey: .name)
        try container.encode(bot, forKey: .bot)
        try container.encode(prize, forKey: .prize)
        try container.encode(you, forKey: .you)
    }
}

/// A tournament as its table shows it and the lobby lists it (P11.6).
public struct TournamentInfo: Codable, Sendable, Hashable {
    public var status: TournamentStatus
    /// Play chips each person pays to enter; 0 for a free one, which pays no prize.
    public var buyIn: Int
    public var startStack: Int
    /// How long each level lasts, in seconds.
    public var levelSeconds: Int
    /// The level the blinds are at, from 1.
    public var level: Int
    public var smallBlind: Int
    public var bigBlind: Int
    public var ante: Int
    /// The next level's blinds; null at the last level.
    public var next: TournamentLevel?
    /// When the next level begins (from the next hand dealt after it), in seconds since the epoch.
    public var nextLevelAt: Double?
    public var startedAt: Double?
    public var finishedAt: Double?
    /// Seats at the table.
    public var seats: Int
    /// People and bots seated while it registers, or everyone dealt in at the start.
    public var entrants: Int
    /// Players still in.
    public var left: Int
    /// The prize pool in play chips: the buy-in times the entrants.
    public var pool: Int
    /// The prize for each paid place, first place first.
    public var payouts: [Int]
    /// The places taken so far, first place first.
    public var places: [TournamentPlace]
    /// Whether the viewer made it, and so may start it early.
    public var host: Bool
    /// The bots that fill the empty seats at an early start; null for none.
    public var fill: String?
    /// `mtt` for a multi-table tournament; absent (a Sit & Go) before P11.6's MTT.
    public var kind: TournamentKind?
    /// An MTT's field: the entrants the bots make it up to at the start.
    public var field: Int?
    /// An MTT's tables still open.
    public var tables: Int?
    /// The MTT table the viewer sits at; a client following another of its tables moves there.
    public var yourTable: String?
    /// An MTT's open tables, to watch one.
    public var tableIds: [String]?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case field
        case tables
        case yourTable
        case tableIds
    }

    public init(
        status: TournamentStatus,
        buyIn: Int,
        startStack: Int,
        levelSeconds: Int,
        level: Int,
        smallBlind: Int,
        bigBlind: Int,
        ante: Int,
        next: TournamentLevel? = nil,
        nextLevelAt: Double? = nil,
        startedAt: Double? = nil,
        finishedAt: Double? = nil,
        seats: Int,
        entrants: Int,
        left: Int,
        pool: Int,
        payouts: [Int],
        places: [TournamentPlace],
        host: Bool,
        fill: String? = nil,
        kind: TournamentKind? = nil,
        field: Int? = nil,
        tables: Int? = nil,
        yourTable: String? = nil,
        tableIds: [String]? = nil,
        nulls: Set<Null> = []
    ) {
        self.status = status
        self.buyIn = buyIn
        self.startStack = startStack
        self.levelSeconds = levelSeconds
        self.level = level
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.ante = ante
        self.next = next
        self.nextLevelAt = nextLevelAt
        self.startedAt = startedAt
        self.finishedAt = finishedAt
        self.seats = seats
        self.entrants = entrants
        self.left = left
        self.pool = pool
        self.payouts = payouts
        self.places = places
        self.host = host
        self.fill = fill
        self.kind = kind
        self.field = field
        self.tables = tables
        self.yourTable = yourTable
        self.tableIds = tableIds
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case status
        case buyIn = "buy_in"
        case startStack = "start_stack"
        case levelSeconds = "level_seconds"
        case level
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case ante
        case next
        case nextLevelAt = "next_level_at"
        case startedAt = "started_at"
        case finishedAt = "finished_at"
        case seats
        case entrants
        case left
        case pool
        case payouts
        case places
        case host
        case fill
        case kind
        case field
        case tables
        case yourTable = "your_table"
        case tableIds = "table_ids"
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        status = try container.decode(TournamentStatus.self, forKey: .status)
        buyIn = try container.decode(Int.self, forKey: .buyIn)
        startStack = try container.decode(Int.self, forKey: .startStack)
        levelSeconds = try container.decode(Int.self, forKey: .levelSeconds)
        level = try container.decode(Int.self, forKey: .level)
        smallBlind = try container.decode(Int.self, forKey: .smallBlind)
        bigBlind = try container.decode(Int.self, forKey: .bigBlind)
        ante = try container.decode(Int.self, forKey: .ante)
        next = try container.decodeIfPresent(TournamentLevel.self, forKey: .next)
        nextLevelAt = try container.decodeIfPresent(Double.self, forKey: .nextLevelAt)
        startedAt = try container.decodeIfPresent(Double.self, forKey: .startedAt)
        finishedAt = try container.decodeIfPresent(Double.self, forKey: .finishedAt)
        seats = try container.decode(Int.self, forKey: .seats)
        entrants = try container.decode(Int.self, forKey: .entrants)
        left = try container.decode(Int.self, forKey: .left)
        pool = try container.decode(Int.self, forKey: .pool)
        payouts = try container.decode([Int].self, forKey: .payouts)
        places = try container.decode([TournamentPlace].self, forKey: .places)
        host = try container.decode(Bool.self, forKey: .host)
        fill = try container.decodeIfPresent(String.self, forKey: .fill)
        kind = try container.decodeIfPresent(TournamentKind.self, forKey: .kind)
        field = try container.decodeIfPresent(Int.self, forKey: .field)
        tables = try container.decodeIfPresent(Int.self, forKey: .tables)
        yourTable = try container.decodeIfPresent(String.self, forKey: .yourTable)
        tableIds = try container.decodeIfPresent([String].self, forKey: .tableIds)
        if container.contains(.field), try container.decodeNil(forKey: .field) { nulls.insert(.field) }
        if container.contains(.tables), try container.decodeNil(forKey: .tables) { nulls.insert(.tables) }
        if container.contains(.yourTable), try container.decodeNil(forKey: .yourTable) { nulls.insert(.yourTable) }
        if container.contains(.tableIds), try container.decodeNil(forKey: .tableIds) { nulls.insert(.tableIds) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(status, forKey: .status)
        try container.encode(buyIn, forKey: .buyIn)
        try container.encode(startStack, forKey: .startStack)
        try container.encode(levelSeconds, forKey: .levelSeconds)
        try container.encode(level, forKey: .level)
        try container.encode(smallBlind, forKey: .smallBlind)
        try container.encode(bigBlind, forKey: .bigBlind)
        try container.encode(ante, forKey: .ante)
        if let next { try container.encode(next, forKey: .next) } else { try container.encodeNil(forKey: .next) }
        if let nextLevelAt { try container.encode(nextLevelAt, forKey: .nextLevelAt) } else { try container.encodeNil(forKey: .nextLevelAt) }
        if let startedAt { try container.encode(startedAt, forKey: .startedAt) } else { try container.encodeNil(forKey: .startedAt) }
        if let finishedAt { try container.encode(finishedAt, forKey: .finishedAt) } else { try container.encodeNil(forKey: .finishedAt) }
        try container.encode(seats, forKey: .seats)
        try container.encode(entrants, forKey: .entrants)
        try container.encode(left, forKey: .left)
        try container.encode(pool, forKey: .pool)
        try container.encode(payouts, forKey: .payouts)
        try container.encode(places, forKey: .places)
        try container.encode(host, forKey: .host)
        if let fill { try container.encode(fill, forKey: .fill) } else { try container.encodeNil(forKey: .fill) }
        try container.encodeIfPresent(kind, forKey: .kind)
        if let field { try container.encode(field, forKey: .field) } else if nulls.contains(.field) { try container.encodeNil(forKey: .field) }
        if let tables { try container.encode(tables, forKey: .tables) } else if nulls.contains(.tables) { try container.encodeNil(forKey: .tables) }
        if let yourTable { try container.encode(yourTable, forKey: .yourTable) } else if nulls.contains(.yourTable) { try container.encodeNil(forKey: .yourTable) }
        if let tableIds { try container.encode(tableIds, forKey: .tableIds) } else if nulls.contains(.tableIds) { try container.encodeNil(forKey: .tableIds) }
    }
}

/// A value this build does not know decodes as itself.
public struct TournamentKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let sng = TournamentKind(rawValue: "sng")
    public static let mtt = TournamentKind(rawValue: "mtt")

    /// The values this build knows, in the protocol's order.
    public static let known: [TournamentKind] = [
        .sng,
        .mtt,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `POST /api/tournaments`: make a Sit-and-Go and take a seat in it. Answers like `POST /api/tables`.
public struct NewTournamentRequest: Codable, Sendable, Hashable {
    /// 2 to 9; 6 by default.
    public var seats: Int?
    /// One of the config's `tournament_buy_ins`; 0 (free) by default.
    public var buyIn: Int?
    /// One of the config's `tournament_level_seconds`; the first by default.
    public var levelSeconds: Int?
    /// The kind of bot that fills the empty seats when the host starts early; null for none.
    public var bots: String?
    /// Unlisted; people register with the invite code.
    public var isPrivate: Bool?
    /// `mtt` for a multi-table tournament (its id starts `mtt_`); a Sit & Go by default.
    public var kind: TournamentKind?
    /// An MTT's field, one of the config's `tournament_fields`; bots make it up at the start.
    public var field: Int?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case bots
        case field
    }

    public init(
        seats: Int? = nil,
        buyIn: Int? = nil,
        levelSeconds: Int? = nil,
        bots: String? = nil,
        isPrivate: Bool? = nil,
        kind: TournamentKind? = nil,
        field: Int? = nil,
        nulls: Set<Null> = []
    ) {
        self.seats = seats
        self.buyIn = buyIn
        self.levelSeconds = levelSeconds
        self.bots = bots
        self.isPrivate = isPrivate
        self.kind = kind
        self.field = field
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case buyIn = "buy_in"
        case levelSeconds = "level_seconds"
        case bots
        case isPrivate = "private"
        case kind
        case field
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        seats = try container.decodeIfPresent(Int.self, forKey: .seats)
        buyIn = try container.decodeIfPresent(Int.self, forKey: .buyIn)
        levelSeconds = try container.decodeIfPresent(Int.self, forKey: .levelSeconds)
        bots = try container.decodeIfPresent(String.self, forKey: .bots)
        isPrivate = try container.decodeIfPresent(Bool.self, forKey: .isPrivate)
        kind = try container.decodeIfPresent(TournamentKind.self, forKey: .kind)
        field = try container.decodeIfPresent(Int.self, forKey: .field)
        if container.contains(.bots), try container.decodeNil(forKey: .bots) { nulls.insert(.bots) }
        if container.contains(.field), try container.decodeNil(forKey: .field) { nulls.insert(.field) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(seats, forKey: .seats)
        try container.encodeIfPresent(buyIn, forKey: .buyIn)
        try container.encodeIfPresent(levelSeconds, forKey: .levelSeconds)
        if let bots { try container.encode(bots, forKey: .bots) } else if nulls.contains(.bots) { try container.encodeNil(forKey: .bots) }
        try container.encodeIfPresent(isPrivate, forKey: .isPrivate)
        try container.encodeIfPresent(kind, forKey: .kind)
        if let field { try container.encode(field, forKey: .field) } else if nulls.contains(.field) { try container.encodeNil(forKey: .field) }
    }
}

/// `POST /api/tournaments/{table_id}/register`: take a seat, paying the buy-in.
public struct TournamentRegisterRequest: Codable, Sendable, Hashable {
    /// A private tournament's invite code.
    public var invite: String?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case invite
    }

    public init(
        invite: String? = nil,
        nulls: Set<Null> = []
    ) {
        self.invite = invite
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case invite
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        invite = try container.decodeIfPresent(String.self, forKey: .invite)
        if container.contains(.invite), try container.decodeNil(forKey: .invite) { nulls.insert(.invite) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let invite { try container.encode(invite, forKey: .invite) } else if nulls.contains(.invite) { try container.encodeNil(forKey: .invite) }
    }
}

/// `GET /api/tournaments`: the tournaments people may join or follow, and the viewer's own.
public struct TournamentListResponse: Codable, Sendable, Hashable {
    public var tournaments: [TableSummary]

    public init(
        tournaments: [TableSummary]
    ) {
        self.tournaments = tournaments
    }

    enum CodingKeys: String, CodingKey {
        case tournaments
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tournaments = try container.decode([TableSummary].self, forKey: .tournaments)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tournaments, forKey: .tournaments)
    }
}

/// One tournament a player finished.
public struct TournamentResultItem: Codable, Sendable, Hashable {
    public var tableID: String
    public var place: Int
    public var entrants: Int
    public var buyIn: Int
    public var prize: Int
    /// When it finished, in seconds since the epoch.
    public var at: Double

    public init(
        tableID: String,
        place: Int,
        entrants: Int,
        buyIn: Int,
        prize: Int,
        at: Double
    ) {
        self.tableID = tableID
        self.place = place
        self.entrants = entrants
        self.buyIn = buyIn
        self.prize = prize
        self.at = at
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case place
        case entrants
        case buyIn = "buy_in"
        case prize
        case at
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tableID = try container.decode(String.self, forKey: .tableID)
        place = try container.decode(Int.self, forKey: .place)
        entrants = try container.decode(Int.self, forKey: .entrants)
        buyIn = try container.decode(Int.self, forKey: .buyIn)
        prize = try container.decode(Int.self, forKey: .prize)
        at = try container.decode(Double.self, forKey: .at)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tableID, forKey: .tableID)
        try container.encode(place, forKey: .place)
        try container.encode(entrants, forKey: .entrants)
        try container.encode(buyIn, forKey: .buyIn)
        try container.encode(prize, forKey: .prize)
        try container.encode(at, forKey: .at)
    }
}

/// A player's tournament record.
public struct TournamentTrophies: Codable, Sendable, Hashable {
    public var played: Int
    /// First places.
    public var wins: Int
    /// Places that paid a prize.
    public var cashes: Int
    /// Play chips won in prizes.
    public var prizes: Int
    /// Prizes less entries paid.
    public var net: Int

    public init(
        played: Int,
        wins: Int,
        cashes: Int,
        prizes: Int,
        net: Int
    ) {
        self.played = played
        self.wins = wins
        self.cashes = cashes
        self.prizes = prizes
        self.net = net
    }

    enum CodingKeys: String, CodingKey {
        case played
        case wins
        case cashes
        case prizes
        case net
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        played = try container.decode(Int.self, forKey: .played)
        wins = try container.decode(Int.self, forKey: .wins)
        cashes = try container.decode(Int.self, forKey: .cashes)
        prizes = try container.decode(Int.self, forKey: .prizes)
        net = try container.decode(Int.self, forKey: .net)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(played, forKey: .played)
        try container.encode(wins, forKey: .wins)
        try container.encode(cashes, forKey: .cashes)
        try container.encode(prizes, forKey: .prizes)
        try container.encode(net, forKey: .net)
    }
}

/// `GET /api/tournaments/history`: the viewer's finishes, newest first, and their record.
public struct TournamentHistoryResponse: Codable, Sendable, Hashable {
    public var results: [TournamentResultItem]
    public var trophies: TournamentTrophies

    public init(
        results: [TournamentResultItem],
        trophies: TournamentTrophies
    ) {
        self.results = results
        self.trophies = trophies
    }

    enum CodingKeys: String, CodingKey {
        case results
        case trophies
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        results = try container.decode([TournamentResultItem].self, forKey: .results)
        trophies = try container.decode(TournamentTrophies.self, forKey: .trophies)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(results, forKey: .results)
        try container.encode(trophies, forKey: .trophies)
    }
}

/// One account on the tournament leaderboard.
public struct TournamentBoardEntry: Codable, Sendable, Hashable {
    public var rank: Int
    public var name: String
    public var played: Int
    public var wins: Int
    public var cashes: Int
    /// Prizes less entries over the period.
    public var net: Int
    public var you: Bool

    public init(
        rank: Int,
        name: String,
        played: Int,
        wins: Int,
        cashes: Int,
        net: Int,
        you: Bool
    ) {
        self.rank = rank
        self.name = name
        self.played = played
        self.wins = wins
        self.cashes = cashes
        self.net = net
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case rank
        case name
        case played
        case wins
        case cashes
        case net
        case you
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        rank = try container.decode(Int.self, forKey: .rank)
        name = try container.decode(String.self, forKey: .name)
        played = try container.decode(Int.self, forKey: .played)
        wins = try container.decode(Int.self, forKey: .wins)
        cashes = try container.decode(Int.self, forKey: .cashes)
        net = try container.decode(Int.self, forKey: .net)
        you = try container.decode(Bool.self, forKey: .you)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(rank, forKey: .rank)
        try container.encode(name, forKey: .name)
        try container.encode(played, forKey: .played)
        try container.encode(wins, forKey: .wins)
        try container.encode(cashes, forKey: .cashes)
        try container.encode(net, forKey: .net)
        try container.encode(you, forKey: .you)
    }
}

/// `GET /api/tournaments/leaderboard?period=day|week|all`: accounts ranked by prizes less
/// entries over the period, then wins. Guests and hidden accounts are never listed.
public struct TournamentBoardResponse: Codable, Sendable, Hashable {
    public var period: LeaderboardPeriod
    public var entries: [TournamentBoardEntry]
    /// Whether the viewer can be listed (an account with a username, not hidden).
    public var listed: Bool

    public init(
        period: LeaderboardPeriod,
        entries: [TournamentBoardEntry],
        listed: Bool
    ) {
        self.period = period
        self.entries = entries
        self.listed = listed
    }

    enum CodingKeys: String, CodingKey {
        case period
        case entries
        case listed
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        period = try container.decode(LeaderboardPeriod.self, forKey: .period)
        entries = try container.decode([TournamentBoardEntry].self, forKey: .entries)
        listed = try container.decode(Bool.self, forKey: .listed)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(period, forKey: .period)
        try container.encode(entries, forKey: .entries)
        try container.encode(listed, forKey: .listed)
    }
}

/// Which notifications a player wants.
public struct PushPreferences: Codable, Sendable, Hashable {
    /// About 10 seconds left on a turn while away from the table.
    public var turn: Bool
    /// A friend request.
    public var friends: Bool
    /// A friend's invite to a table.
    public var invites: Bool

    public init(
        turn: Bool,
        friends: Bool,
        invites: Bool
    ) {
        self.turn = turn
        self.friends = friends
        self.invites = invites
    }

    enum CodingKeys: String, CodingKey {
        case turn
        case friends
        case invites
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        turn = try container.decode(Bool.self, forKey: .turn)
        friends = try container.decode(Bool.self, forKey: .friends)
        invites = try container.decode(Bool.self, forKey: .invites)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(turn, forKey: .turn)
        try container.encode(friends, forKey: .friends)
        try container.encode(invites, forKey: .invites)
    }
}

/// `GET /api/push`: what this server sends and what the player chose.
public struct PushConfigResponse: Codable, Sendable, Hashable {
    /// The VAPID public key a browser subscribes with; null when Web Push is not offered.
    public var webKey: String?
    /// Whether the app's notifications (APNs) are offered.
    public var apns: Bool
    public var preferences: PushPreferences
    /// How many devices the player subscribed.
    public var subscriptions: Int

    public init(
        webKey: String? = nil,
        apns: Bool,
        preferences: PushPreferences,
        subscriptions: Int
    ) {
        self.webKey = webKey
        self.apns = apns
        self.preferences = preferences
        self.subscriptions = subscriptions
    }

    enum CodingKeys: String, CodingKey {
        case webKey = "web_key"
        case apns
        case preferences
        case subscriptions
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        webKey = try container.decodeIfPresent(String.self, forKey: .webKey)
        apns = try container.decode(Bool.self, forKey: .apns)
        preferences = try container.decode(PushPreferences.self, forKey: .preferences)
        subscriptions = try container.decode(Int.self, forKey: .subscriptions)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let webKey { try container.encode(webKey, forKey: .webKey) } else { try container.encodeNil(forKey: .webKey) }
        try container.encode(apns, forKey: .apns)
        try container.encode(preferences, forKey: .preferences)
        try container.encode(subscriptions, forKey: .subscriptions)
    }
}

/// A value this build does not know decodes as itself.
public struct PushSubscriptionKind: RawRepresentable, Codable, Sendable, Hashable, CustomStringConvertible {
    public let rawValue: String

    public init(rawValue: String) { self.rawValue = rawValue }

    public init(from decoder: any Decoder) throws {
        rawValue = try decoder.singleValueContainer().decode(String.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }

    public var description: String { rawValue }

    public static let web = PushSubscriptionKind(rawValue: "web")
    public static let apns = PushSubscriptionKind(rawValue: "apns")

    /// The values this build knows, in the protocol's order.
    public static let known: [PushSubscriptionKind] = [
        .web,
        .apns,
    ]

    /// Whether this build knows the value.
    public var isKnown: Bool { Self.known.contains(self) }
}

/// `POST /api/push/subscriptions`: a browser's subscription, or the app's device token.
public struct PushSubscribeRequest: Codable, Sendable, Hashable {
    public var kind: PushSubscriptionKind
    /// A Web Push endpoint, or an APNs device token in hex.
    public var endpoint: String
    /// For Web Push: the subscription's keys, base64url.
    public var p256dh: String?
    public var auth: String?
    /// For APNs: the token is a development build's, sent through Apple's sandbox.
    public var sandbox: Bool?
    /// The optional fields written as an explicit null when they are nil, rather than
    /// left out: those that came as null, and those a request means as null.
    public var nulls: Set<Null> = []

    /// An optional field that may be written as null.
    public enum Null: Sendable, Hashable {
        case p256dh
        case auth
        case sandbox
    }

    public init(
        kind: PushSubscriptionKind,
        endpoint: String,
        p256dh: String? = nil,
        auth: String? = nil,
        sandbox: Bool? = nil,
        nulls: Set<Null> = []
    ) {
        self.kind = kind
        self.endpoint = endpoint
        self.p256dh = p256dh
        self.auth = auth
        self.sandbox = sandbox
        self.nulls = nulls
    }

    enum CodingKeys: String, CodingKey {
        case kind
        case endpoint
        case p256dh
        case auth
        case sandbox
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(PushSubscriptionKind.self, forKey: .kind)
        endpoint = try container.decode(String.self, forKey: .endpoint)
        p256dh = try container.decodeIfPresent(String.self, forKey: .p256dh)
        auth = try container.decodeIfPresent(String.self, forKey: .auth)
        sandbox = try container.decodeIfPresent(Bool.self, forKey: .sandbox)
        if container.contains(.p256dh), try container.decodeNil(forKey: .p256dh) { nulls.insert(.p256dh) }
        if container.contains(.auth), try container.decodeNil(forKey: .auth) { nulls.insert(.auth) }
        if container.contains(.sandbox), try container.decodeNil(forKey: .sandbox) { nulls.insert(.sandbox) }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(endpoint, forKey: .endpoint)
        if let p256dh { try container.encode(p256dh, forKey: .p256dh) } else if nulls.contains(.p256dh) { try container.encodeNil(forKey: .p256dh) }
        if let auth { try container.encode(auth, forKey: .auth) } else if nulls.contains(.auth) { try container.encodeNil(forKey: .auth) }
        if let sandbox { try container.encode(sandbox, forKey: .sandbox) } else if nulls.contains(.sandbox) { try container.encodeNil(forKey: .sandbox) }
    }
}

/// `POST /api/push/unsubscribe`: forget one device's subscription.
public struct PushUnsubscribeRequest: Codable, Sendable, Hashable {
    public var endpoint: String

    public init(
        endpoint: String
    ) {
        self.endpoint = endpoint
    }

    enum CodingKeys: String, CodingKey {
        case endpoint
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        endpoint = try container.decode(String.self, forKey: .endpoint)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(endpoint, forKey: .endpoint)
    }
}
