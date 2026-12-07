import Foundation
import Observation

// Tournament Pro (P16.1, P16.2): additive models, API calls and formatting helpers for
// the dedicated Tournament Lobby/Detail endpoint (`GET /api/tournaments/:id`), scheduled
// recurring play-money MTTs (`GET /api/tournaments/scheduled`), structure presets, BBA,
// late registration, play-chip re-entry/add-on (`POST /api/tournaments/:id/{reentry,addon}`),
// and Progressive Knockout (PKO) bounties. Kept outside generated `ProtocolV2.swift` so
// generated protocol fixtures stay untouched. Play money only (D-1).

/// Structure preset defining starting stack and blind cadence (P16.2).
public enum TournamentStructure: String, CaseIterable, Codable, Sendable, Hashable {
    case standard
    case turbo
    case hyper
    case shootout

    public init(from decoder: any Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = TournamentStructure(rawValue: raw) ?? .standard
    }

    public var title: String {
        switch self {
        case .standard: "Standard"
        case .turbo: "Turbo"
        case .hyper: "Hyper-Turbo"
        case .shootout: "Heads-Up Shootout"
        }
    }

    public var shortTag: String {
        switch self {
        case .standard: "Standard"
        case .turbo: "Turbo"
        case .hyper: "Hyper"
        case .shootout: "Shootout"
        }
    }

    public var defaultLevelSeconds: Int {
        switch self {
        case .standard: 300
        case .turbo: 180
        case .hyper: 90
        case .shootout: 180
        }
    }

    public var defaultStartStack: Int {
        self == .hyper ? 500 : 1500
    }

    public var fixedSeats: Int? {
        self == .shootout ? 2 : nil
    }

    public var summary: String {
        switch self {
        case .standard: "1,500 chips · 5-min levels"
        case .turbo: "1,500 chips · 3-min levels"
        case .hyper: "500 chips · 90-sec levels"
        case .shootout: "1,500 chips · 2-seat tables"
        }
    }
}

/// Ante format for a tournament (P16.1).
public enum AnteMode: String, CaseIterable, Codable, Sendable, Hashable {
    case classic
    case bba

    public init(from decoder: any Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = AnteMode(rawValue: raw) ?? .classic
    }

    public var title: String {
        switch self {
        case .classic: "Classic ante"
        case .bba: "Big-Blind Ante (BBA)"
        }
    }
}

/// Recurrence cadence for a scheduled play-money MTT (P16.2).
public enum ScheduledRecurrence: String, CaseIterable, Codable, Sendable, Hashable {
    case once
    case daily
    case weekly

    public init(from decoder: any Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = ScheduledRecurrence(rawValue: raw) ?? .once
    }

    public var title: String {
        switch self {
        case .once: "One-time"
        case .daily: "Daily"
        case .weekly: "Weekly"
        }
    }
}

/// Viewer's current standing inside a tournament (P16.1).
public enum TournamentViewerStatus: String, Codable, Sendable, Hashable {
    case none
    case registered
    case playing
    case bubble
    case itm
    case eliminated

    public init(from decoder: any Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = TournamentViewerStatus(rawValue: raw) ?? .none
    }
}

/// Additive request body for `POST /api/tournaments` supporting P16.1/P16.2 options and clubs.
public struct NewTournamentProRequest: Encodable, Sendable, Equatable {
    public var seats: Int
    public var buyIn: Int
    public var levelSeconds: Int
    public var bots: String?
    public var isPrivate: Bool
    public var kind: TournamentKind
    public var field: Int?
    public var clubID: String?
    public var structure: TournamentStructure
    public var anteMode: AnteMode
    public var breakEveryLevels: Int?
    public var breakSeconds: Int?
    public var lateRegLevels: Int?
    public var reentryAllowed: Bool?
    public var maxReentries: Int?
    public var addonAllowed: Bool?
    public var addonChips: Int?
    public var addonCost: Int?
    public var pko: Bool?

    public init(
        seats: Int = 6,
        buyIn: Int = 0,
        levelSeconds: Int = 180,
        bots: String? = "heuristic",
        isPrivate: Bool = false,
        kind: TournamentKind = .sng,
        field: Int? = nil,
        clubID: String? = nil,
        structure: TournamentStructure = .turbo,
        anteMode: AnteMode = .classic,
        breakEveryLevels: Int? = nil,
        breakSeconds: Int? = nil,
        lateRegLevels: Int? = nil,
        reentryAllowed: Bool? = nil,
        maxReentries: Int? = nil,
        addonAllowed: Bool? = nil,
        addonChips: Int? = nil,
        addonCost: Int? = nil,
        pko: Bool? = nil
    ) {
        self.seats = seats
        self.buyIn = buyIn
        self.levelSeconds = levelSeconds
        self.bots = bots
        self.isPrivate = isPrivate
        self.kind = kind
        self.field = field
        self.clubID = clubID
        self.structure = structure
        self.anteMode = anteMode
        self.breakEveryLevels = breakEveryLevels
        self.breakSeconds = breakSeconds
        self.lateRegLevels = lateRegLevels
        self.reentryAllowed = reentryAllowed
        self.maxReentries = maxReentries
        self.addonAllowed = addonAllowed
        self.addonChips = addonChips
        self.addonCost = addonCost
        self.pko = pko
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case buyIn = "buy_in"
        case levelSeconds = "level_seconds"
        case bots
        case isPrivate = "private"
        case kind
        case field
        case clubID = "club_id"
        case structure
        case anteMode = "ante_mode"
        case breakEveryLevels = "break_every_levels"
        case breakSeconds = "break_seconds"
        case lateRegLevels = "late_reg_levels"
        case reentryAllowed = "reentry_allowed"
        case maxReentries = "max_reentries"
        case addonAllowed = "addon_allowed"
        case addonChips = "addon_chips"
        case addonCost = "addon_cost"
        case pko
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(seats, forKey: .seats)
        try c.encode(buyIn, forKey: .buyIn)
        try c.encode(levelSeconds, forKey: .levelSeconds)
        // Explicit null for "Wait for people" so the server does not default to heuristic.
        if let bots { try c.encode(bots, forKey: .bots) } else { try c.encodeNil(forKey: .bots) }
        try c.encode(isPrivate, forKey: .isPrivate)
        try c.encode(kind, forKey: .kind)
        if let field { try c.encode(field, forKey: .field) }
        if let clubID { try c.encode(clubID, forKey: .clubID) }
        try c.encode(structure, forKey: .structure)
        try c.encode(anteMode, forKey: .anteMode)
        if let breakEveryLevels, breakEveryLevels > 0 { try c.encode(breakEveryLevels, forKey: .breakEveryLevels) }
        if let breakSeconds { try c.encode(breakSeconds, forKey: .breakSeconds) }
        if let lateRegLevels, lateRegLevels > 0 { try c.encode(lateRegLevels, forKey: .lateRegLevels) }
        if let reentryAllowed { try c.encode(reentryAllowed, forKey: .reentryAllowed) }
        if let maxReentries { try c.encode(maxReentries, forKey: .maxReentries) }
        if let addonAllowed { try c.encode(addonAllowed, forKey: .addonAllowed) }
        if let addonChips { try c.encode(addonChips, forKey: .addonChips) }
        if let addonCost { try c.encode(addonCost, forKey: .addonCost) }
        if let pko { try c.encode(pko, forKey: .pko) }
    }
}

/// One level in the blind schedule preview (`GET /api/tournaments/:id`, P16.1).
public struct BlindScheduleLevel: Codable, Sendable, Hashable, Identifiable {
    public var level: Int
    public var smallBlind: Int
    public var bigBlind: Int
    public var ante: Int
    public var anteMode: AnteMode
    public var durationSeconds: Int
    public var isBreakAfter: Bool

    public var id: Int { level }

    public init(
        level: Int, smallBlind: Int, bigBlind: Int, ante: Int,
        anteMode: AnteMode, durationSeconds: Int, isBreakAfter: Bool
    ) {
        self.level = level
        self.smallBlind = smallBlind
        self.bigBlind = bigBlind
        self.ante = ante
        self.anteMode = anteMode
        self.durationSeconds = durationSeconds
        self.isBreakAfter = isBreakAfter
    }

    enum CodingKeys: String, CodingKey {
        case level
        case smallBlind = "small_blind"
        case bigBlind = "big_blind"
        case ante
        case anteMode = "ante_mode"
        case durationSeconds = "duration_seconds"
        case isBreakAfter = "is_break_after"
    }
}

/// One payout tier in a tournament's prize breakdown (`GET /api/tournaments/:id`).
public struct TournamentPayoutTier: Codable, Sendable, Hashable, Identifiable {
    public var place: Int
    public var percent: Int
    public var prize: Int

    public var id: Int { place }

    public init(place: Int, percent: Int, prize: Int) {
        self.place = place
        self.percent = percent
        self.prize = prize
    }
}

/// One live chip-count leaderboard row (`GET /api/tournaments/:id`, P16.1/P16.2).
public struct TournamentLeaderboardEntry: Codable, Sendable, Hashable, Identifiable {
    public var rank: Int
    public var name: String
    public var ref: String
    public var bot: Bool
    public var chips: Int
    public var chipsBB: Double
    public var tableID: String?
    public var seat: Int?
    public var bounty: Int?
    public var bountiesWon: Int
    public var you: Bool

    public var id: String { "\(rank)-\(ref)" }

    public init(
        rank: Int, name: String, ref: String, bot: Bool, chips: Int, chipsBB: Double,
        tableID: String? = nil, seat: Int? = nil, bounty: Int? = nil, bountiesWon: Int = 0, you: Bool = false
    ) {
        self.rank = rank
        self.name = name
        self.ref = ref
        self.bot = bot
        self.chips = chips
        self.chipsBB = chipsBB
        self.tableID = tableID
        self.seat = seat
        self.bounty = bounty
        self.bountiesWon = bountiesWon
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case rank, name, ref, bot, chips
        case chipsBB = "chips_bb"
        case tableID = "table_id"
        case seat, bounty
        case bountiesWon = "bounties_won"
        case you
    }
}

/// One open table row inside `GET /api/tournaments/:id` for MTT railbird switching (P16.1).
public struct TournamentTableRow: Codable, Sendable, Hashable, Identifiable {
    public var tableID: String
    public var name: String
    public var players: Int
    public var avgStack: Int
    public var minStack: Int
    public var maxStack: Int
    public var handInProgress: Bool

    public var id: String { tableID }

    public init(
        tableID: String, name: String, players: Int, avgStack: Int,
        minStack: Int, maxStack: Int, handInProgress: Bool
    ) {
        self.tableID = tableID
        self.name = name
        self.players = players
        self.avgStack = avgStack
        self.minStack = minStack
        self.maxStack = maxStack
        self.handInProgress = handInProgress
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case name, players
        case avgStack = "avg_stack"
        case minStack = "min_stack"
        case maxStack = "max_stack"
        case handInProgress = "hand_in_progress"
    }
}

/// One placed/finished entrant inside `GET /api/tournaments/:id` (with PKO `bounties_won`).
public struct TournamentPlacePro: Codable, Sendable, Hashable, Identifiable {
    public var place: Int
    public var name: String
    public var bot: Bool
    public var prize: Int
    public var bountiesWon: Int
    public var you: Bool

    public var id: Int { place }

    public init(place: Int, name: String, bot: Bool, prize: Int, bountiesWon: Int = 0, you: Bool = false) {
        self.place = place
        self.name = name
        self.bot = bot
        self.prize = prize
        self.bountiesWon = bountiesWon
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case place, name, bot, prize
        case bountiesWon = "bounties_won"
        case you
    }
}

/// Viewer-specific state inside `GET /api/tournaments/:id` (P16.1, P16.2).
public struct TournamentViewerState: Codable, Sendable, Hashable {
    public var registered: Bool
    public var seated: Bool
    public var eliminated: Bool
    public var rank: Int?
    public var place: Int?
    public var chips: Int?
    public var bounty: Int?
    public var bountiesWon: Int
    public var tableID: String?
    public var status: TournamentViewerStatus
    public var reentriesUsed: Int
    public var canReentry: Bool
    public var canAddon: Bool

    public init(
        registered: Bool = false, seated: Bool = false, eliminated: Bool = false,
        rank: Int? = nil, place: Int? = nil, chips: Int? = nil, bounty: Int? = nil,
        bountiesWon: Int = 0, tableID: String? = nil, status: TournamentViewerStatus = .none,
        reentriesUsed: Int = 0, canReentry: Bool = false, canAddon: Bool = false
    ) {
        self.registered = registered
        self.seated = seated
        self.eliminated = eliminated
        self.rank = rank
        self.place = place
        self.chips = chips
        self.bounty = bounty
        self.bountiesWon = bountiesWon
        self.tableID = tableID
        self.status = status
        self.reentriesUsed = reentriesUsed
        self.canReentry = canReentry
        self.canAddon = canAddon
    }

    enum CodingKeys: String, CodingKey {
        case registered, seated, eliminated, rank, place, chips, bounty
        case bountiesWon = "bounties_won"
        case tableID = "table_id"
        case status
        case reentriesUsed = "reentries_used"
        case canReentry = "can_reentry"
        case canAddon = "can_addon"
    }
}

/// Full live tournament lobby detail returned by `GET /api/tournaments/:id` (P16.1, P16.2).
public struct TournamentDetailResponse: Codable, Sendable, Hashable {
    public var id: String
    public var name: String
    public var kind: TournamentKind
    public var status: TournamentStatus
    public var isPrivate: Bool
    public var clubID: String?
    public var structure: TournamentStructure
    public var anteMode: AnteMode
    public var startingStack: Int
    public var buyIn: Int
    public var levelSeconds: Int
    public var breakEveryLevels: Int
    public var breakSeconds: Int
    public var onBreak: Bool
    public var breakEndsAt: Double?
    public var lateRegLevels: Int
    public var lateRegOpen: Bool
    public var reentryAllowed: Bool
    public var maxReentries: Int
    public var addonAllowed: Bool
    public var addonChips: Int
    public var addonCost: Int
    public var pko: Bool
    public var startingBounty: Int
    public var handForHand: Bool
    public var bubble: Bool
    public var remainingCount: Int
    public var paidPlaces: Int
    public var averageStack: Int
    public var averageStackBB: Double
    public var blindSchedule: [BlindScheduleLevel]
    public var payoutTiers: [TournamentPayoutTier]
    public var leaderboard: [TournamentLeaderboardEntry]
    public var tableIDs: [String]
    public var tables: [TournamentTableRow]
    public var places: [TournamentPlacePro]
    public var viewer: TournamentViewerState
    public var tournament: TournamentInfo

    enum CodingKeys: String, CodingKey {
        case id, name, kind, status
        case isPrivate = "private"
        case clubID = "club_id"
        case structure
        case anteMode = "ante_mode"
        case startingStack = "starting_stack"
        case buyIn = "buy_in"
        case levelSeconds = "level_seconds"
        case breakEveryLevels = "break_every_levels"
        case breakSeconds = "break_seconds"
        case onBreak = "on_break"
        case breakEndsAt = "break_ends_at"
        case lateRegLevels = "late_reg_levels"
        case lateRegOpen = "late_reg_open"
        case reentryAllowed = "reentry_allowed"
        case maxReentries = "max_reentries"
        case addonAllowed = "addon_allowed"
        case addonChips = "addon_chips"
        case addonCost = "addon_cost"
        case pko
        case startingBounty = "starting_bounty"
        case handForHand = "hand_for_hand"
        case bubble
        case remainingCount = "remaining_count"
        case paidPlaces = "paid_places"
        case averageStack = "average_stack"
        case averageStackBB = "average_stack_bb"
        case blindSchedule = "blind_schedule"
        case payoutTiers = "payout_tiers"
        case leaderboard
        case tableIDs = "table_ids"
        case tables, places, viewer, tournament
    }

    /// Map of seat index -> live play-chip PKO bounty for the given `tableID`.
    public func seatBounties(forTable tableID: String) -> [Int: Int] {
        guard pko else { return [:] }
        var map: [Int: Int] = [:]
        for entry in leaderboard {
            guard entry.tableID == tableID, let seat = entry.seat, let bounty = entry.bounty, bounty > 0 else {
                continue
            }
            map[seat] = bounty
        }
        return map
    }
}

/// Response from `POST /api/tournaments/:id/reentry` (P16.2, D-1 play chips).
public struct TournamentReentryResponse: Codable, Sendable, Hashable {
    public var tableID: String
    public var seat: Int

    public init(tableID: String, seat: Int) {
        self.tableID = tableID
        self.seat = seat
    }

    enum CodingKeys: String, CodingKey {
        case tableID = "table_id"
        case seat
    }
}

/// Response from `POST /api/tournaments/:id/addon` (P16.2, D-1 play chips).
public struct TournamentAddonResponse: Codable, Sendable, Hashable {
    public var chips: Int
    public var cost: Int

    public init(chips: Int, cost: Int) {
        self.chips = chips
        self.cost = cost
    }
}

/// One recurring/scheduled play-money MTT from `GET /api/tournaments/scheduled` (P16.2).
public struct ScheduledTournamentView: Codable, Sendable, Hashable, Identifiable {
    public var id: String
    public var name: String
    public var recurrence: ScheduledRecurrence
    public var nextStartAt: Double
    public var startsInSeconds: Int
    public var seats: Int
    public var field: Int
    public var buyIn: Int
    public var levelSeconds: Int
    public var structure: TournamentStructure
    public var anteMode: AnteMode
    public var bots: String?
    public var lateRegLevels: Int
    public var reentryAllowed: Bool
    public var addonAllowed: Bool
    public var pko: Bool
    public var breakEveryLevels: Int
    public var clubID: String?
    public var activeTournamentID: String?
    public var registeredCount: Int
    public var registered: Bool
    public var canDelete: Bool

    enum CodingKeys: String, CodingKey {
        case id, name, recurrence
        case nextStartAt = "next_start_at"
        case startsInSeconds = "starts_in_seconds"
        case seats, field
        case buyIn = "buy_in"
        case levelSeconds = "level_seconds"
        case structure
        case anteMode = "ante_mode"
        case bots
        case lateRegLevels = "late_reg_levels"
        case reentryAllowed = "reentry_allowed"
        case addonAllowed = "addon_allowed"
        case pko
        case breakEveryLevels = "break_every_levels"
        case clubID = "club_id"
        case activeTournamentID = "active_tournament_id"
        case registeredCount = "registered_count"
        case registered
        case canDelete = "can_delete"
    }
}

/// Response wrapper for `GET /api/tournaments/scheduled` (P16.2).
public struct ScheduledTournamentListResponse: Codable, Sendable, Hashable {
    public var scheduled: [ScheduledTournamentView]

    public init(scheduled: [ScheduledTournamentView]) {
        self.scheduled = scheduled
    }
}

// MARK: - API Client extensions

extension APIClient {
    /// `POST /api/tournaments` with P16.1/P16.2 structure, BBA, late reg, re-entry, add-on, and PKO options.
    public func newTournamentPro(_ request: NewTournamentProRequest) async throws -> NewTableResponse {
        try await send("POST", "/api/tournaments", body: request)
    }

    /// `GET /api/tournaments/:id`: full live tournament lobby, blind schedule, payouts, standings & table IDs (P16.1).
    public func tournamentDetail(id: String, invite: String? = nil) async throws -> TournamentDetailResponse {
        var query: [URLQueryItem] = []
        if let invite, !invite.isEmpty {
            query.append(URLQueryItem(name: "invite", value: invite))
        }
        return try await send("GET", "/api/tournaments/\(Self.segment(id))", query: query)
    }

    /// `POST /api/tournaments/:id/reentry`: play-chip re-entry after elimination during the re-entry window (P16.2, D-1).
    public func reentryTournament(id: String) async throws -> TournamentReentryResponse {
        try await send("POST", "/api/tournaments/\(Self.segment(id))/reentry", body: Optional<Empty>.none)
    }

    /// `POST /api/tournaments/:id/addon`: one play-chip add-on while seated during the add-on window (P16.2, D-1).
    public func addonTournament(id: String) async throws -> TournamentAddonResponse {
        try await send("POST", "/api/tournaments/\(Self.segment(id))/addon", body: Optional<Empty>.none)
    }

    /// `GET /api/tournaments/scheduled`: upcoming recurring daily/weekly play-money MTTs with live countdowns (P16.2).
    public func scheduledTournaments() async throws -> ScheduledTournamentListResponse {
        try await send("GET", "/api/tournaments/scheduled")
    }
}

// MARK: - Formatting & HUD helpers

/// Pure display helpers for the P16.1 tournament HUD, detail screen, and P16.2 scheduled MTTs & PKO badges.
public enum TournamentProWords {
    /// Status badge displayed in the table HUD and detail header (ordered by urgency).
    public enum StatusBadge: String, Sendable, Hashable {
        case onBreak = "On break"
        case handForHand = "Hand-for-hand"
        case bubble = "Bubble"
        case itm = "ITM"
        case lateReg = "Late reg"
    }

    /// The highest-priority live tournament badge for `detail`, if any.
    public static func statusBadge(for detail: TournamentDetailResponse) -> StatusBadge? {
        if detail.onBreak { return .onBreak }
        if detail.handForHand { return .handForHand }
        if detail.bubble || detail.viewer.status == .bubble { return .bubble }
        if detail.viewer.status == .itm { return .itm }
        if detail.status == .running && detail.lateRegOpen { return .lateReg }
        return nil
    }

    /// Compact blinds + ante readout for the table top-bar HUD, marking BBA when active.
    public static func hudBlinds(
        small: Int, big: Int, ante: Int, anteMode: AnteMode = .classic
    ) -> String {
        let base = "\(ConfigResponse.chips(small))/\(ConfigResponse.chips(big))"
        guard ante > 0 else { return base }
        return anteMode == .bba
            ? "\(base) BBA \(ConfigResponse.chips(ante))"
            : "\(base) a\(ConfigResponse.chips(ante))"
    }

    /// Live rank string (`12 / 27`) when the viewer is alive, or nil.
    public static func rankText(rank: Int?, remaining: Int) -> String? {
        guard let rank, remaining > 0 else { return nil }
        return "\(rank) / \(remaining)"
    }

    /// Average stack label respecting chips vs BB display preference.
    public static func averageStackText(averageStack: Int, bigBlind: Int, inBB: Bool) -> String {
        let formatted = ChipFormat.amount(averageStack, bigBlind: bigBlind, inBB: inBB)
        return "Avg \(formatted)"
    }

    /// Compact PKO bounty badge text (`500` or `1.2k` for large values? Use comma-formatted chips for clarity).
    public static func bountyBadge(_ chips: Int) -> String {
        ConfigResponse.chips(chips)
    }

    /// Human-friendly countdown until a scheduled MTT starts (`2d 4h`, `3h 15m`, `12:45`, `Starting now`).
    public static func startsIn(_ nextStartAt: Double, now: Double) -> String {
        let left = max(0, Int((nextStartAt - now).rounded(.up)))
        if left == 0 { return "Starting now" }
        if left < 3600 {
            let mins = left / 60
            let secs = left % 60
            return "\(mins):\(secs < 10 ? "0" : "")\(secs)"
        }
        let hours = left / 3600
        let mins = (left % 3600) / 60
        if hours < 24 {
            return mins > 0 ? "\(hours)h \(mins)m" : "\(hours)h"
        }
        let days = hours / 24
        let remHours = hours % 24
        return remHours > 0 ? "\(days)d \(remHours)h" : "\(days)d"
    }

    /// One-line feature tags for a scheduled MTT or tournament detail (`Turbo`, `BBA`, `PKO`, `Late reg`, `Re-entry`, `Add-on`).
    public static func featureTags(
        structure: TournamentStructure,
        anteMode: AnteMode,
        pko: Bool,
        lateRegLevels: Int,
        reentryAllowed: Bool,
        addonAllowed: Bool
    ) -> [String] {
        var tags: [String] = [structure.shortTag]
        if anteMode == .bba { tags.append("BBA") }
        if pko { tags.append("PKO") }
        if lateRegLevels > 0 { tags.append("Late reg L\(lateRegLevels)") }
        if reentryAllowed { tags.append("Re-entry") }
        if addonAllowed { tags.append("Add-on") }
        return tags
    }

    /// Key identifying a viewer's tournament finish event for auto-opening the finish sheet once.
    /// Returns nil while the viewer is still playing in a running/registering tournament.
    public static func finishEventKey(tournamentID: String, info: TournamentInfo?) -> String? {
        guard let info else { return nil }
        if let mine = info.places.first(where: \.you) {
            return "\(tournamentID):place:\(mine.place)"
        }
        if info.status == .finished {
            return "\(tournamentID):finished"
        }
        return nil
    }

    /// Determines whether the finish sheet should auto-open given the current key and what was already shown.
    public static func shouldAutoOpenFinish(
        tournamentID: String, info: TournamentInfo?, lastShownKey: String?
    ) -> String? {
        guard let key = finishEventKey(tournamentID: tournamentID, info: info), key != lastShownKey else {
            return nil
        }
        return key
    }

    /// Level duration label (`90s`, `3m`, `5m`).
    public static func durationLabel(_ seconds: Int) -> String {
        if seconds < 60 || seconds % 60 != 0 {
            return "\(seconds)s"
        }
        return "\(seconds / 60)m"
    }
}

// MARK: - Tournament Detail Observable Model

/// Observable model backing `TournamentDetailView` and the always-visible table tournament HUD (P16.1, P16.2).
@MainActor
@Observable
public final class TournamentDetailModel {
    public private(set) var detail: TournamentDetailResponse?
    public private(set) var loading = false
    public private(set) var error: String?
    public private(set) var busy = false
    public private(set) var notice: String?
    /// Resolved tournament ID (`mtt_...` for an MTT table, or the SNG table ID).
    public private(set) var resolvedTournamentID: String

    private let client: APIClient
    private let initialID: String
    private let isMttTableUUID: Bool
    private var hasResolvedMttID = false

    /// - Parameters:
    ///   - tournamentOrTableID: either a tournament ID (`mtt_...` or SNG table ID) or a running MTT table's UUID.
    ///   - isMttTable: true when `tournamentOrTableID` is a running MTT table's UUID rather than `mtt_...`.
    public init(client: APIClient, tournamentOrTableID: String, isMttTable: Bool = false) {
        self.client = client
        self.initialID = tournamentOrTableID
        self.resolvedTournamentID = tournamentOrTableID
        self.isMttTableUUID = isMttTable && !tournamentOrTableID.hasPrefix("mtt_")
    }

    /// Resolves an MTT table's UUID to its `mtt_...` coordinator ID once via `GET /api/tournaments`,
    /// then fetches `GET /api/tournaments/:id`.
    public func load(invite: String? = nil) async {
        loading = detail == nil
        defer { loading = false }
        if isMttTableUUID && !hasResolvedMttID {
            if let list = try? await client.tournaments(),
               let match = list.tournaments.first(where: { $0.tournament?.tableIds?.contains(initialID) == true })
            {
                resolvedTournamentID = match.tableID
                hasResolvedMttID = true
            }
        }
        do {
            detail = try await client.tournamentDetail(id: resolvedTournamentID, invite: invite)
            error = nil
        } catch {
            // Preserve the last good snapshot if a background HUD refresh fails transiently.
            if detail == nil {
                self.error = error.localizedDescription
            }
        }
    }

    /// Live play-chip PKO bounties keyed by seat number for `tableID`.
    public func seatBounties(forTable tableID: String) -> [Int: Int] {
        detail?.seatBounties(forTable: tableID) ?? [:]
    }

    /// Start the tournament now (host action). Returns the table ID to follow immediately when started.
    public func start() async -> String? {
        await performAction {
            try await client.startTournament(table: resolvedTournamentID)
            let updated = try await client.tournamentDetail(id: resolvedTournamentID)
            detail = updated
            return updated.viewer.tableID ?? updated.tournament.yourTable ?? updated.tableIDs.first
        }
    }

    /// Register for the tournament. Returns the table ID to follow when seated immediately (SNG or late-reg).
    public func register(invite: String? = nil) async -> String? {
        await performAction {
            let made = try await client.registerTournament(table: resolvedTournamentID, invite: invite)
            let updated = try await client.tournamentDetail(id: resolvedTournamentID, invite: invite)
            detail = updated
            if updated.kind == .mtt {
                return updated.viewer.tableID ?? updated.tournament.yourTable
            }
            return made.tableID
        }
    }

    /// Unregister before the tournament starts.
    public func unregister() async {
        _ = await performAction {
            try await client.unregisterTournament(table: resolvedTournamentID)
            detail = try? await client.tournamentDetail(id: resolvedTournamentID)
            return nil
        }
    }

    /// Re-enter after busting during the play-chip re-entry window (`POST /api/tournaments/:id/reentry`).
    /// Returns the seated `table_id` to follow immediately.
    public func reenter() async -> String? {
        await performAction {
            let res = try await client.reentryTournament(id: resolvedTournamentID)
            detail = try? await client.tournamentDetail(id: resolvedTournamentID)
            return res.tableID
        }
    }

    /// Buy one play-chip add-on (`POST /api/tournaments/:id/addon`). Returns the granted chips on success.
    public func addon() async -> TournamentAddonResponse? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let res = try await client.addonTournament(id: resolvedTournamentID)
            detail = try? await client.tournamentDetail(id: resolvedTournamentID)
            notice = "Added \(ConfigResponse.chips(res.chips)) tournament chips."
            return res
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }

    private func performAction(_ work: () async throws -> String?) async -> String? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            return try await work()
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }
}
