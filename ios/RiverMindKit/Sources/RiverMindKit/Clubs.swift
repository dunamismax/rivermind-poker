import Foundation
import Observation

// Play-money Home-Game Clubs and recurring club leaderboards (P14.3), matching
// `web/src/lib/server/api/clubs.ts` and `api.ts`.
//
// Strictly preserves:
// - D-1: Play money only, forever — club standings track play-chip net & points only.
// - Q-4: Zero club text chat — no club messages, chat feeds or free-text posts.
// - Q-6: Zero third-party tracking.

/// Open club role string matching `CLUB_ROLES` (`owner`, `admin`, `member`).
public struct ClubRole: RawRepresentable, Codable, Sendable, Hashable {
    public let rawValue: String
    public init(rawValue: String) { self.rawValue = rawValue }

    public static let owner = Self(rawValue: "owner")
    public static let admin = Self(rawValue: "admin")
    public static let member = Self(rawValue: "member")

    public var label: String {
        switch self {
        case .owner: "Owner"
        case .admin: "Admin"
        case .member: "Member"
        default: rawValue.capitalized
        }
    }
}

/// Leaderboard period selector for `GET /api/clubs/{id}/leaderboard` (P14.3).
public enum ClubLeaderboardPeriod: String, CaseIterable, Codable, Sendable, Hashable, Identifiable {
    case season
    case all

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .season: "Season"
        case .all: "All-time"
        }
    }
}

/// One club row returned by `GET /api/clubs` (P14.3).
public struct ClubSummary: Codable, Sendable, Hashable, Identifiable {
    public var id: String
    public var name: String
    public var tag: String
    public var inviteCode: String
    public var role: ClubRole
    public var memberCount: Int
    public var activeGames: Int
    public var seasonStartedAt: Double
    public var createdAt: Double

    public init(
        id: String,
        name: String,
        tag: String,
        inviteCode: String,
        role: ClubRole,
        memberCount: Int,
        activeGames: Int,
        seasonStartedAt: Double,
        createdAt: Double
    ) {
        self.id = id
        self.name = name
        self.tag = tag
        self.inviteCode = inviteCode
        self.role = role
        self.memberCount = memberCount
        self.activeGames = activeGames
        self.seasonStartedAt = seasonStartedAt
        self.createdAt = createdAt
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case tag
        case inviteCode = "invite_code"
        case role
        case memberCount = "member_count"
        case activeGames = "active_games"
        case seasonStartedAt = "season_started_at"
        case createdAt = "created_at"
    }
}

/// Response from `GET /api/clubs` (P14.3).
public struct ClubListResponse: Codable, Sendable, Hashable {
    public var clubs: [ClubSummary]
    public var unable: String?

    public init(clubs: [ClubSummary], unable: String? = nil) {
        self.clubs = clubs
        self.unable = unable
    }
}

/// One member in `GET /api/clubs/{id}` (P14.3).
public struct ClubMember: Codable, Sendable, Hashable, Identifiable {
    public var ref: String
    public var name: String
    public var role: ClubRole
    public var joinedAt: Double
    public var you: Bool

    public var id: String { ref }

    public init(ref: String, name: String, role: ClubRole, joinedAt: Double, you: Bool) {
        self.ref = ref
        self.name = name
        self.role = role
        self.joinedAt = joinedAt
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case name
        case role
        case joinedAt = "joined_at"
        case you
    }
}

/// Full club detail from `GET /api/clubs/{id}`, `POST /api/clubs`, `POST /api/clubs/join` (P14.3).
public struct ClubDetail: Codable, Sendable, Hashable, Identifiable {
    public var id: String
    public var name: String
    public var tag: String
    public var inviteCode: String
    public var role: ClubRole
    public var memberCount: Int
    public var seasonStartedAt: Double
    public var createdAt: Double
    public var members: [ClubMember]
    public var tables: [TableSummary]
    public var tournaments: [TableSummary]

    public init(
        id: String,
        name: String,
        tag: String,
        inviteCode: String,
        role: ClubRole,
        memberCount: Int,
        seasonStartedAt: Double,
        createdAt: Double,
        members: [ClubMember],
        tables: [TableSummary],
        tournaments: [TableSummary]
    ) {
        self.id = id
        self.name = name
        self.tag = tag
        self.inviteCode = inviteCode
        self.role = role
        self.memberCount = memberCount
        self.seasonStartedAt = seasonStartedAt
        self.createdAt = createdAt
        self.members = members
        self.tables = tables
        self.tournaments = tournaments
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case tag
        case inviteCode = "invite_code"
        case role
        case memberCount = "member_count"
        case seasonStartedAt = "season_started_at"
        case createdAt = "created_at"
        case members
        case tables
        case tournaments
    }

    public var activeGamesCount: Int {
        tables.count + tournaments.count
    }
}

/// One row of a club leaderboard (`GET /api/clubs/{id}/leaderboard`, P14.3).
public struct ClubLeaderboardEntry: Codable, Sendable, Hashable, Identifiable {
    public var rank: Int
    public var ref: String
    public var name: String
    public var role: ClubRole
    public var hands: Int
    public var cashNet: Int
    public var bbPer100: Double?
    public var tournamentsPlayed: Int
    public var tournamentWins: Int
    public var tournamentCashes: Int
    public var tournamentNet: Int
    public var tournamentPoints: Int
    public var you: Bool

    public var id: String { ref }

    public var totalNet: Int { cashNet + tournamentNet }

    public init(
        rank: Int,
        ref: String,
        name: String,
        role: ClubRole,
        hands: Int,
        cashNet: Int,
        bbPer100: Double? = nil,
        tournamentsPlayed: Int,
        tournamentWins: Int,
        tournamentCashes: Int,
        tournamentNet: Int,
        tournamentPoints: Int,
        you: Bool
    ) {
        self.rank = rank
        self.ref = ref
        self.name = name
        self.role = role
        self.hands = hands
        self.cashNet = cashNet
        self.bbPer100 = bbPer100
        self.tournamentsPlayed = tournamentsPlayed
        self.tournamentWins = tournamentWins
        self.tournamentCashes = tournamentCashes
        self.tournamentNet = tournamentNet
        self.tournamentPoints = tournamentPoints
        self.you = you
    }

    enum CodingKeys: String, CodingKey {
        case rank
        case ref
        case name
        case role
        case hands
        case cashNet = "cash_net"
        case bbPer100 = "bb_per_100"
        case tournamentsPlayed = "tournaments_played"
        case tournamentWins = "tournament_wins"
        case tournamentCashes = "tournament_cashes"
        case tournamentNet = "tournament_net"
        case tournamentPoints = "tournament_points"
        case you
    }
}

/// Response from `GET /api/clubs/{id}/leaderboard` (P14.3).
public struct ClubLeaderboardResponse: Codable, Sendable, Hashable {
    public var clubID: String
    public var period: ClubLeaderboardPeriod
    public var seasonStartedAt: Double
    public var entries: [ClubLeaderboardEntry]

    public init(
        clubID: String,
        period: ClubLeaderboardPeriod,
        seasonStartedAt: Double,
        entries: [ClubLeaderboardEntry]
    ) {
        self.clubID = clubID
        self.period = period
        self.seasonStartedAt = seasonStartedAt
        self.entries = entries
    }

    enum CodingKeys: String, CodingKey {
        case clubID = "club_id"
        case period
        case seasonStartedAt = "season_started_at"
        case entries
    }
}

// MARK: - Requests

struct CreateClubRequest: Encodable, Sendable {
    var name: String
    var tag: String
}

struct JoinClubRequest: Encodable, Sendable {
    var inviteCode: String
    enum CodingKeys: String, CodingKey { case inviteCode = "invite_code" }
}

struct ClubRoleRequest: Encodable, Sendable {
    var role: ClubRole
}

/// Additive `POST /api/tables` body launching a private club cash table (P14.3).
public struct NewClubTableRequest: Encodable, Sendable, Hashable {
    public var seats: Int
    /// Bot kind, or nil to wait for club members (always encoded explicitly as `null` when nil).
    public var bots: String?
    public var bigBlind: Int
    public var buyIn: Int?
    public var isPrivate: Bool
    public var clubID: String

    public init(
        seats: Int = 6,
        bots: String? = nil,
        bigBlind: Int = 100,
        buyIn: Int? = nil,
        isPrivate: Bool = true,
        clubID: String
    ) {
        self.seats = seats
        self.bots = bots
        self.bigBlind = bigBlind
        self.buyIn = buyIn
        self.isPrivate = isPrivate
        self.clubID = clubID
    }

    enum CodingKeys: String, CodingKey {
        case seats
        case bots
        case bigBlind = "big_blind"
        case buyIn = "buy_in"
        case isPrivate = "private"
        case clubID = "club_id"
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(seats, forKey: .seats)
        if let bots {
            try c.encode(bots, forKey: .bots)
        } else {
            try c.encodeNil(forKey: .bots)
        }
        try c.encode(bigBlind, forKey: .bigBlind)
        try c.encodeIfPresent(buyIn, forKey: .buyIn)
        try c.encode(isPrivate, forKey: .isPrivate)
        try c.encode(clubID, forKey: .clubID)
    }
}

/// Additive `POST /api/tournaments` body launching a private club SNG/MTT tournament (P14.3).
public struct NewClubTournamentRequest: Encodable, Sendable, Hashable {
    public var seats: Int
    public var buyIn: Int
    public var levelSeconds: Int
    /// Bot kind for empty seats at early start, or nil to wait for club members (encoded as `null`).
    public var bots: String?
    public var isPrivate: Bool
    public var kind: TournamentKind
    public var field: Int?
    public var clubID: String

    public init(
        seats: Int = 6,
        buyIn: Int = 0,
        levelSeconds: Int = 180,
        bots: String? = "heuristic",
        isPrivate: Bool = true,
        kind: TournamentKind = .sng,
        field: Int? = nil,
        clubID: String
    ) {
        self.seats = seats
        self.buyIn = buyIn
        self.levelSeconds = levelSeconds
        self.bots = bots
        self.isPrivate = isPrivate
        self.kind = kind
        self.field = field
        self.clubID = clubID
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
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(seats, forKey: .seats)
        try c.encode(buyIn, forKey: .buyIn)
        try c.encode(levelSeconds, forKey: .levelSeconds)
        if let bots {
            try c.encode(bots, forKey: .bots)
        } else {
            try c.encodeNil(forKey: .bots)
        }
        try c.encode(isPrivate, forKey: .isPrivate)
        try c.encode(kind, forKey: .kind)
        try c.encodeIfPresent(field, forKey: .field)
        try c.encode(clubID, forKey: .clubID)
    }
}

// MARK: - API Client Extensions

extension APIClient {
    /// `GET /api/clubs`: clubs this player belongs to and whether they can create/join clubs.
    public func clubs() async throws -> ClubListResponse {
        try await send("GET", "/api/clubs")
    }

    /// `POST /api/clubs`: create a new invite-only play-money club.
    public func createClub(name: String, tag: String) async throws -> ClubDetail {
        try await send("POST", "/api/clubs", body: CreateClubRequest(name: name, tag: tag))
    }

    /// `POST /api/clubs/join`: join an existing club using its invite code.
    public func joinClub(inviteCode: String) async throws -> ClubDetail {
        try await send("POST", "/api/clubs/join", body: JoinClubRequest(inviteCode: inviteCode))
    }

    /// `GET /api/clubs/{id}`: member roster, active club cash tables, and club tournaments.
    public func club(_ id: String) async throws -> ClubDetail {
        try await send("GET", "/api/clubs/\(Self.segment(id))")
    }

    /// `POST /api/clubs/{id}/leave`: leave a club (transfers ownership or deletes if empty).
    public func leaveClub(_ id: String) async throws {
        let _: Empty? = try await send("POST", "/api/clubs/\(Self.segment(id))/leave")
    }

    /// `POST /api/clubs/{id}/members/{ref}/role`: owner promotes/demotes/transfers ownership.
    public func setClubMemberRole(clubID: String, ref: String, role: ClubRole) async throws -> ClubDetail {
        try await send(
            "POST", "/api/clubs/\(Self.segment(clubID))/members/\(Self.segment(ref))/role",
            body: ClubRoleRequest(role: role))
    }

    /// `DELETE /api/clubs/{id}/members/{ref}`: owner or admin removes a member.
    public func removeClubMember(clubID: String, ref: String) async throws {
        let _: Empty? = try await send(
            "DELETE", "/api/clubs/\(Self.segment(clubID))/members/\(Self.segment(ref))")
    }

    /// `GET /api/clubs/{id}/leaderboard?period=season|all`: club-only standings (free reloads excluded).
    public func clubLeaderboard(_ id: String, period: ClubLeaderboardPeriod) async throws -> ClubLeaderboardResponse {
        try await send(
            "GET", "/api/clubs/\(Self.segment(id))/leaderboard",
            query: [URLQueryItem(name: "period", value: period.rawValue)])
    }

    /// `POST /api/tables`: launch a club-scoped private cash table (P14.3).
    public func newClubTable(_ request: NewClubTableRequest) async throws -> NewTableResponse {
        try await send("POST", "/api/tables", body: request)
    }

    /// `POST /api/tournaments`: launch a club-scoped private SNG or MTT tournament (P14.3).
    public func newClubTournament(_ request: NewClubTournamentRequest) async throws -> NewTableResponse {
        try await send("POST", "/api/tournaments", body: request)
    }
}

// MARK: - Validation & Wording

public enum ClubsWords {
    public static let maxMembers = 50
    public static let playMoneyNote =
        "Home-game clubs are invite-only and play money only, with end-to-end encrypted voice at their tables and no club text chat."
    public static let leaderboardNote =
        "Standings count only hands and tournaments played at this club’s tables. Free play-chip reloads are never counted."

    public static func canManageRoles(myRole: ClubRole) -> Bool {
        myRole == .owner
    }

    public static func canRemove(myRole: ClubRole, target: ClubMember) -> Bool {
        guard !target.you else { return false }
        if myRole == .owner { return target.role != .owner }
        if myRole == .admin { return target.role == .member }
        return false
    }

    public static func nameProblem(_ raw: String) -> String? {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.count < 3 || name.count > 32 {
            return "A club name has 3 to 32 characters."
        }
        return nil
    }

    public static func tagProblem(_ raw: String) -> String? {
        let tag = raw.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        if tag.count < 2 || tag.count > 5 {
            return "A club tag has 2 to 5 characters."
        }
        if tag.range(of: "^[A-Z0-9]+$", options: .regularExpression) == nil {
            return "A club tag uses only letters and digits."
        }
        return nil
    }

    public static func formatBB100(_ value: Double?) -> String {
        guard let value else { return "—" }
        let rounded = (value * 10).rounded() / 10
        let sign = rounded > 0 ? "+" : ""
        return "\(sign)\(String(format: "%.1f", rounded))"
    }
}

// MARK: - Observable Models

@MainActor
@Observable
public final class ClubsModel {
    public let list = Loaded<ClubListResponse>()
    public var newName = ""
    public var newTag = ""
    public var joinCode = ""
    public private(set) var busy = false
    public private(set) var notice: String?
    private let client: APIClient

    public init(client: APIClient) {
        self.client = client
    }

    public func load() async {
        await list.run { try await client.clubs() }
    }

    public func create() async -> ClubDetail? {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        let tag = newTag.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        if let problem = ClubsWords.nameProblem(name) {
            notice = problem
            return nil
        }
        if let problem = ClubsWords.tagProblem(tag) {
            notice = problem
            return nil
        }
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let detail = try await client.createClub(name: name, tag: tag)
            newName = ""
            newTag = ""
            await load()
            return detail
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }

    public func join() async -> ClubDetail? {
        let code = joinCode.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        guard !code.isEmpty else {
            notice = "Enter a club invite code."
            return nil
        }
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let detail = try await client.joinClub(inviteCode: code)
            joinCode = ""
            await load()
            return detail
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }
}

@MainActor
@Observable
public final class ClubDetailModel {
    public let clubID: String
    public let detail = Loaded<ClubDetail>()
    public let board = Loaded<ClubLeaderboardResponse>()
    public var period: ClubLeaderboardPeriod = .season
    public private(set) var busy = false
    public private(set) var notice: String?
    public private(set) var left = false
    private let client: APIClient

    public init(clubID: String, client: APIClient) {
        self.clubID = clubID
        self.client = client
    }

    public func load() async {
        await detail.run { try await client.club(clubID) }
    }

    public func loadLeaderboard() async {
        let selected = period
        await board.run { try await client.clubLeaderboard(clubID, period: selected) }
    }

    public func setRole(ref: String, role: ClubRole) async {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let updated = try await client.setClubMemberRole(clubID: clubID, ref: ref, role: role)
            await detail.run { updated }
            await loadLeaderboard()
        } catch {
            notice = error.localizedDescription
        }
    }

    public func removeMember(ref: String) async {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            try await client.removeClubMember(clubID: clubID, ref: ref)
            await load()
            await loadLeaderboard()
        } catch {
            notice = error.localizedDescription
        }
    }

    public func leave() async -> Bool {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            try await client.leaveClub(clubID)
            left = true
            return true
        } catch {
            notice = error.localizedDescription
            return false
        }
    }

    public func createCashTable(seats: Int, bots: String?, bigBlind: Int, buyIn: Int) async -> String? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let made = try await client.newClubTable(
                NewClubTableRequest(
                    seats: seats, bots: bots, bigBlind: bigBlind, buyIn: buyIn, isPrivate: true, clubID: clubID))
            await load()
            return made.tableID
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }

    public func createTournament(
        kind: TournamentKind, seats: Int, buyIn: Int, levelSeconds: Int, bots: String?, field: Int?
    ) async -> String? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let made = try await client.newClubTournament(
                NewClubTournamentRequest(
                    seats: seats, buyIn: buyIn, levelSeconds: levelSeconds, bots: bots,
                    isPrivate: true, kind: kind, field: kind == .mtt ? field : nil, clubID: clubID))
            await load()
            return kind == .mtt ? nil : made.tableID
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }

    public func registerTournament(_ table: TableSummary) async -> String? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let res = try await client.registerTournament(table: table.tableID)
            await load()
            return table.tournament?.kind == .mtt ? nil : res.tableID
        } catch {
            notice = error.localizedDescription
            return nil
        }
    }

    public func unregisterTournament(_ table: TableSummary) async {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            try await client.unregisterTournament(table: table.tableID)
            await load()
        } catch {
            notice = error.localizedDescription
        }
    }

    public func startTournament(_ table: TableSummary) async {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            try await client.startTournament(table: table.tableID)
            await load()
        } catch {
            notice = error.localizedDescription
        }
    }
}
