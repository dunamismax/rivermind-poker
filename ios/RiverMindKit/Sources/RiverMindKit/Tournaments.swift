import Foundation
import Observation

// Sit & Go tournaments (P11.6): the API calls and the lobby's model, as the site's lobby
// has them (`NlTournaments.svelte`). Play money only (D-1): a buy-in and a prize are play
// chips; the server keeps the tournament, its clock and its places.

extension APIClient {
    /// `GET /api/tournaments`: those registering or under way, and this player's own.
    public func tournaments() async throws -> TournamentListResponse {
        try await send("GET", "/api/tournaments")
    }

    /// `POST /api/tournaments`: make a Sit & Go and take a seat in it.
    public func newTournament(_ request: NewTournamentRequest) async throws -> NewTableResponse {
        try await send("POST", "/api/tournaments", body: request)
    }

    /// `POST /api/tournaments/{table}/register`: take a seat, paying the buy-in.
    public func registerTournament(table: String, invite: String? = nil) async throws -> NewTableResponse {
        try await send(
            "POST", "/api/tournaments/\(Self.segment(table))/register",
            body: TournamentRegisterRequest(invite: invite))
    }

    /// `POST /api/tournaments/{table}/unregister`: give the seat up before the start.
    public func unregisterTournament(table: String) async throws {
        let _: Empty? = try await send("POST", "/api/tournaments/\(Self.segment(table))/unregister")
    }

    /// `POST /api/tournaments/{table}/start`: the host starts it early.
    public func startTournament(table: String) async throws {
        let _: Empty? = try await send("POST", "/api/tournaments/\(Self.segment(table))/start")
    }

    /// `GET /api/tournaments/history`: this player's finishes and record.
    public func tournamentHistory() async throws -> TournamentHistoryResponse {
        try await send("GET", "/api/tournaments/history")
    }

    /// `GET /api/tournaments/leaderboard`: the tournament leaderboard over a period.
    public func tournamentBoard(period: LeaderboardPeriod) async throws -> TournamentBoardResponse {
        try await send(
            "GET", "/api/tournaments/leaderboard", query: [URLQueryItem(name: "period", value: period.rawValue)])
    }
}

/// The lobby's Sit & Go screen: the list, and the form for a tournament of one's own.
@MainActor
@Observable
public final class TournamentsModel {
    public let list = Loaded<TournamentListResponse>()
    public let history = Loaded<TournamentHistoryResponse>()
    public var seats = 6
    public var buyIn = 0
    public var levelSeconds = 180
    /// A bot kind for the empty seats at an early start, or nil to wait for people.
    public var bots: String? = "heuristic"
    public var isPrivate = false
    /// A Sit & Go at one table, or a multi-table tournament (MTT).
    public var kind: TournamentKind = .sng
    /// An MTT's field, made up with bots at the start.
    public var field = 12
    /// What a finished action says, shown once.
    public private(set) var notice: String?
    public private(set) var busy = false
    private let client: APIClient

    public static let mttSeats = [6, 9]
    /// Lifelike's personas belong to one table, so it fills Sit & Gos alone.
    public static let mttBots: Set<String> = ["heuristic", "medium", "hard", "random", "calling_station"]

    public init(client: APIClient) { self.client = client }

    /// Bot kinds offered for the current tournament kind and table size.
    public func offeredBots(from config: ConfigResponse) -> [BotOption] {
        config.bots.filter {
            ($0.seats?.contains(seats) ?? true) && (kind == .sng || Self.mttBots.contains($0.kind))
        }
    }

    /// Keeps `seats` and `bots` valid when switching between Sit & Go and Multi-table or changing seats
    /// (for example resetting `lifelike` when switching to MTT).
    public func syncSelections(from config: ConfigResponse) {
        if kind == .mtt && !Self.mttSeats.contains(seats) { seats = 9 }
        let offered = offeredBots(from: config)
        if let selected = bots, !offered.contains(where: { $0.kind == selected }) {
            bots = offered.first(where: { $0.kind == "heuristic" })?.kind ?? offered.first?.kind
        }
    }

    /// Whether the player's current balance covers `buyIn` (nil balance means not yet loaded: allow).
    public static func canAfford(buyIn: Int, balance: Int?) -> Bool {
        guard buyIn > 0, let balance else { return true }
        return balance >= buyIn
    }

    public func load() async {
        await list.run { try await client.tournaments() }
    }

    public func loadHistory() async {
        await history.run { try await client.tournamentHistory() }
    }

    /// Run `task`, then read the list again; resolves to the table to follow, if any.
    private func act(_ task: () async throws -> String?) async -> String? {
        busy = true
        notice = nil
        defer { busy = false }
        do {
            let table = try await task()
            await load()
            return table
        } catch {
            notice = error.localizedDescription
            await load()
            return nil
        }
    }

    /// Make a tournament; resolves to its table, where this player has a seat, or nil for an
    /// MTT, whose tables open at its start.
    public func create() async -> String? {
        let mtt = kind == .mtt
        let request = NewTournamentRequest(
            seats: seats, buyIn: buyIn, levelSeconds: levelSeconds, bots: bots, isPrivate: isPrivate,
            kind: kind, field: mtt ? field : nil, nulls: bots == nil ? [.bots] : [])
        return await act {
            let made = try await client.newTournament(request)
            return mtt ? nil : made.tableID
        }
    }

    /// Register for a tournament; resolves to its table, or nil for an MTT not yet started.
    public func register(_ table: TableSummary) async -> String? {
        let mtt = table.tournament?.kind == .mtt
        return await act {
            let id = try await client.registerTournament(table: table.tableID).tableID
            return mtt ? nil : id
        }
    }

    public func unregister(_ table: TableSummary) async {
        _ = await act {
            try await client.unregisterTournament(table: table.tableID)
            return nil
        }
    }

    public func start(_ table: TableSummary) async {
        _ = await act {
            try await client.startTournament(table: table.tableID)
            return nil
        }
    }
}
