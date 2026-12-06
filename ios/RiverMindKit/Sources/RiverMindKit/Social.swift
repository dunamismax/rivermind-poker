import Foundation
import Observation

// Leaderboards, analytics (P11.3), friends, profiles and invites to tables (P11.4): the
// API calls and the models the app's screens draw from, as the site's pages have them.

extension APIClient {
    /// `GET /api/analytics`: the deeper figures, from the same hands as the stats (P11.3).
    public func analytics() async throws -> AnalyticsResponse {
        try await send("GET", "/api/analytics")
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

    /// `POST /api/friends`: ask someone to be friends by username, or accept their request.
    public func askFriend(_ username: String) async throws -> FriendsResponse {
        try await send("POST", "/api/friends", body: FriendRequest(username: username))
    }

    public func acceptFriend(ref: String) async throws -> FriendsResponse {
        try await send("POST", "/api/friends/\(Self.segment(ref))/accept")
    }

    /// `DELETE /api/friends/{ref}`: decline, cancel or unfriend.
    public func removeFriend(ref: String) async throws -> FriendsResponse {
        try await send("DELETE", "/api/friends/\(Self.segment(ref))")
    }

    public func dismissFriendInvite(code: String) async throws -> FriendsResponse {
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

/// Friends and invites (P11.4), with the field for a username to add.
@MainActor
@Observable
public final class FriendsModel {
    public let list = Loaded<FriendsResponse>()
    public var name = ""
    /// What a finished action says, shown once.
    public private(set) var notice: String?
    /// Friends invited to a table from here, so their buttons say so.
    public private(set) var invited: Set<String> = []
    private let client: APIClient

    public init(client: APIClient) { self.client = client }

    public func load() async { await list.run { try await client.friends() } }

    public func add() async {
        let asked = name.trimmingCharacters(in: .whitespaces)
        guard !asked.isEmpty else { return }
        notice = nil
        await list.run { try await client.askFriend(asked) }
        if list.error == nil {
            notice = "Asked \(asked) to be your friend."
            name = ""
        }
    }

    public func accept(_ friend: Friend) async {
        notice = nil
        await list.run { try await client.acceptFriend(ref: friend.ref) }
        if list.error == nil { notice = "You and \(friend.name) are friends." }
    }

    public func remove(_ friend: Friend) async {
        notice = nil
        await list.run { try await client.removeFriend(ref: friend.ref) }
    }

    public func dismiss(_ invite: FriendInvite) async {
        await list.run { try await client.dismissFriendInvite(code: invite.code) }
    }

    /// Invite a friend to `table`; the error, if any, shows with the list.
    public func invite(_ friend: Friend, to table: String) async {
        do {
            try await client.inviteFriend(ref: friend.ref, table: table)
            invited.insert(friend.ref)
        } catch {
            notice = error.localizedDescription
        }
    }

    /// Friends, those on the site first, for inviting to a table.
    public var invitable: [Friend] {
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
