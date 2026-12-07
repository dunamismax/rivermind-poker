import Foundation
import Observation

// Leaderboards, analytics (P11.3, P15.2), friends, profiles and invites to tables (P11.4, P14.2):
// the API calls and the models the app's screens draw from, as the site's pages have them.

/// Extended `Friend` entry decoding `table_id` for 1-click Watch/Join on public tables (P14.2),
/// while keeping generated `ProtocolV2.Friend` untouched for `ProtocolFixtureTests`.
public struct FriendEntry: Codable, Sendable, Hashable, Identifiable {
    public var ref: String
    public var name: String
    public var status: FriendStatus
    public var since: Double
    public var presence: Presence?
    public var tableName: String?
    /// Public table ID when the friend is playing at a non-private table, otherwise nil (P14.2).
    public var tableID: String?

    public var id: String { ref }

    public init(
        ref: String,
        name: String,
        status: FriendStatus,
        since: Double,
        presence: Presence? = nil,
        tableName: String? = nil,
        tableID: String? = nil
    ) {
        self.ref = ref
        self.name = name
        self.status = status
        self.since = since
        self.presence = presence
        self.tableName = tableName
        self.tableID = tableID
    }

    enum CodingKeys: String, CodingKey {
        case ref
        case name
        case status
        case since
        case presence
        case tableName = "table_name"
        case tableID = "table_id"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ref = try c.decode(String.self, forKey: .ref)
        name = try c.decode(String.self, forKey: .name)
        status = try c.decode(FriendStatus.self, forKey: .status)
        since = try c.decode(Double.self, forKey: .since)
        presence = try c.decodeIfPresent(Presence.self, forKey: .presence)
        tableName = try c.decodeIfPresent(String.self, forKey: .tableName)
        tableID = try c.decodeIfPresent(String.self, forKey: .tableID)
    }

    /// Base `Friend` value for `FriendWords.friendLine`.
    public var base: Friend {
        Friend(ref: ref, name: name, status: status, since: since, presence: presence, tableName: tableName)
    }
}

/// Extended `GET /api/friends` response carrying `FriendEntry.tableID` (P14.2).
public struct FriendsListResponse: Codable, Sendable, Hashable {
    public var friends: [FriendEntry]
    public var invites: [FriendInvite]
    public var unable: String?

    public init(friends: [FriendEntry], invites: [FriendInvite], unable: String? = nil) {
        self.friends = friends
        self.invites = invites
        self.unable = unable
    }
}

struct FriendRefRequest: Encodable, Sendable {
    let ref: String
}

extension APIClient {
    /// `GET /api/analytics`: the deeper figures, from the same hands as the stats (P11.3).
    public func analytics() async throws -> AnalyticsResponse {
        try await send("GET", "/api/analytics")
    }

    /// `GET /api/analytics` with P15.2 filters, All-in EV, blue/red line, 10 leak metrics & HU/ring splits.
    public func deepAnalytics(filter: StatsFilterQuery = StatsFilterQuery()) async throws -> DeepAnalyticsResponse {
        try await send("GET", "/api/analytics", query: filter.queryItems)
    }

    /// `GET /api/leaderboard`: a page of a leaderboard and where this player stands (P11.3).
    public func leaderboard(period: LeaderboardPeriod, rank: LeaderboardRank, page: Int = 1) async throws
        -> LeaderboardResponse
    {
        try await send(
            "GET", "/api/leaderboard",
            query: [
                URLQueryItem(name: "period", value: period.rawValue),
                URLQueryItem(name: "rank", value: rank.rawValue),
                URLQueryItem(name: "page", value: String(page)),
            ])
    }

    /// `PUT /api/account/listed`: show or hide the account on leaderboards and its profile.
    public func setListed(_ listed: Bool) async throws -> AccountResponse {
        try await send("PUT", "/api/account/listed", body: ListedRequest(listed: listed))
    }

    /// `GET /api/friends`: friends, requests and invites to tables (P11.4).
    public func friends() async throws -> FriendsResponse {
        try await send("GET", "/api/friends")
    }

    /// `GET /api/friends` decoding `table_id` on each friend (P14.2).
    public func friendsList() async throws -> FriendsListResponse {
        try await send("GET", "/api/friends")
    }

    /// `POST /api/friends`: ask someone to be friends by username, or accept their request.
    public func askFriend(_ username: String) async throws -> FriendsResponse {
        try await send("POST", "/api/friends", body: FriendRequest(username: username))
    }

    /// `POST /api/friends` by username, decoding `table_id` on friends (P14.2).
    public func askFriendList(_ username: String) async throws -> FriendsListResponse {
        try await send("POST", "/api/friends", body: FriendRequest(username: username))
    }

    /// `POST /api/friends` by seat public `ref` for one-tap Add friend from `SeatMenu` (P14.2).
    public func askFriend(ref: String) async throws -> FriendsListResponse {
        try await send("POST", "/api/friends", body: FriendRefRequest(ref: PlayerNotesStore.normalizeRef(ref)))
    }

    public func acceptFriend(ref: String) async throws -> FriendsResponse {
        try await send("POST", "/api/friends/\(Self.segment(ref))/accept")
    }

    public func acceptFriendList(ref: String) async throws -> FriendsListResponse {
        try await send("POST", "/api/friends/\(Self.segment(ref))/accept")
    }

    /// `DELETE /api/friends/{ref}`: decline, cancel or unfriend.
    public func removeFriend(ref: String) async throws -> FriendsResponse {
        try await send("DELETE", "/api/friends/\(Self.segment(ref))")
    }

    public func removeFriendList(ref: String) async throws -> FriendsListResponse {
        try await send("DELETE", "/api/friends/\(Self.segment(ref))")
    }

    public func dismissFriendInvite(code: String) async throws -> FriendsResponse {
        try await send("DELETE", "/api/friends/invites/\(Self.segment(code))")
    }

    public func dismissFriendInviteList(code: String) async throws -> FriendsListResponse {
        try await send("DELETE", "/api/friends/invites/\(Self.segment(code))")
    }

    /// `POST /api/friends/{ref}/invite`: invite a friend to a table this player is at.
    public func inviteFriend(ref: String, table: String) async throws {
        let _: Empty? = try await send(
            "POST", "/api/friends/\(Self.segment(ref))/invite", body: FriendInviteRequest(tableID: table))
    }

    /// `GET /api/players/{username}`: a player's public profile.
    public func profile(_ username: String) async throws -> PublicProfile {
        try await send("GET", "/api/players/\(Self.segment(username))")
    }
}

/// What a screen shows while it loads: nothing yet, the answer, or what went wrong.
@MainActor
@Observable
public final class Loaded<Value: Sendable> {
    public private(set) var value: Value?
    public private(set) var error: String?
    public private(set) var busy = false

    public init() {}

    /// Run `task`, keeping its answer, or its error in words.
    public func run(_ task: () async throws -> Value) async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            value = try await task()
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// The leaderboards (P11.3, P11.6): the period, the rank, the cash board page and the
/// tournament board for the same period.
@MainActor
@Observable
public final class LeaderboardModel {
    public var period: LeaderboardPeriod = .week
    public var rank: LeaderboardRank = .net
    public let board = Loaded<LeaderboardResponse>()
    public let tournaments = Loaded<TournamentBoardResponse>()
    private let client: APIClient

    public init(client: APIClient) { self.client = client }

    public func load(page: Int = 1) async {
        let (period, rank) = (period, rank)
        async let cash: Void = board.run { try await client.leaderboard(period: period, rank: rank, page: page) }
        async let tourneys: Void = tournaments.run { try await client.tournamentBoard(period: period) }
        _ = await (cash, tourneys)
    }

    public func loadBoard(page: Int = 1) async {
        let (period, rank) = (period, rank)
        await board.run { try await client.leaderboard(period: period, rank: rank, page: page) }
    }

    public func loadTournaments() async {
        let period = period
        await tournaments.run { try await client.tournamentBoard(period: period) }
    }
}

/// Friends and invites (P11.4, P14.2), with the field for a username to add and `table_id` for Watch/Join.
@MainActor
@Observable
public final class FriendsModel {
    public let list = Loaded<FriendsListResponse>()
    public var name = ""
    /// What a finished action says, shown once.
    public private(set) var notice: String?
    /// Friends invited to a table from here, so their buttons say so.
    public private(set) var invited: Set<String> = []
    private let client: APIClient

    public init(client: APIClient) { self.client = client }

    public func load() async { await list.run { try await client.friendsList() } }

    public func add() async {
        let asked = name.trimmingCharacters(in: .whitespaces)
        guard !asked.isEmpty else { return }
        notice = nil
        await list.run { try await client.askFriendList(asked) }
        if list.error == nil {
            notice = "Asked \(asked) to be your friend."
            name = ""
        }
    }

    public func accept(_ friend: FriendEntry) async {
        notice = nil
        await list.run { try await client.acceptFriendList(ref: friend.ref) }
        if list.error == nil { notice = "You and \(friend.name) are friends." }
    }

    public func remove(_ friend: FriendEntry) async {
        notice = nil
        await list.run { try await client.removeFriendList(ref: friend.ref) }
    }

    public func dismiss(_ invite: FriendInvite) async {
        await list.run { try await client.dismissFriendInviteList(code: invite.code) }
    }

    /// Invite a friend to `table`; the error, if any, shows with the list.
    public func invite(_ friend: FriendEntry, to table: String) async {
        do {
            try await client.inviteFriend(ref: friend.ref, table: table)
            invited.insert(friend.ref)
        } catch {
            notice = error.localizedDescription
        }
    }

    /// Friends, those on the site first, for inviting to a table.
    public var invitable: [FriendEntry] {
        let order: [Presence: Int] = [.online: 0, .playing: 1, .offline: 2]
        return (list.value?.friends ?? [])
            .filter { $0.status == .friends }
            .sorted { order[$0.presence ?? .offline, default: 2] < order[$1.presence ?? .offline, default: 2] }
    }
}

/// A player's public profile (P11.4), and its friend button.
@MainActor
@Observable
public final class PlayerProfileModel {
    public let name: String
    public let profile = Loaded<PublicProfile>()
    private let client: APIClient

    public init(client: APIClient, name: String) {
        self.client = client
        self.name = name
    }

    public func load() async {
        let name = name
        await profile.run { try await client.profile(name) }
    }

    /// Do what the profile's friend button says, then show the profile again.
    public func act() async {
        guard let shown = profile.value, let action = FriendWords.relationAction(shown) else { return }
        let ref = shown.ref
        let name = shown.name
        await profile.run {
            switch action.kind {
            case .add: _ = try await client.askFriend(name)
            case .accept: _ = try await client.acceptFriend(ref: ref)
            case .remove: _ = try await client.removeFriend(ref: ref)
            }
            return try await client.profile(name)
        }
    }
}
