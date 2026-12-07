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

/// The lobby's Sit & Go & MTT screen: scheduled events, open tournaments, and the creation form.
@MainActor
@Observable
public final class TournamentsModel {
    public let list = Loaded<TournamentListResponse>()
    public let scheduled = Loaded<ScheduledTournamentListResponse>()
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
    /// Structure preset (`standard`, `turbo`, `hyper`, `shootout`, P16.2).
    public var structure: TournamentStructure = .turbo
    /// Ante format: classic per-seat or Big-Blind Ante (`bba`, P16.1).
    public var anteMode: AnteMode = .classic
    /// Opening levels where late registration stays open (0 = disabled, P16.2).
    public var lateRegLevels = 0
    /// Play-chip re-entry after elimination during the re-entry window (P16.2, D-1).
    public var reentryAllowed = false
    /// Single play-chip add-on while seated during the add-on window (P16.2, D-1).
    public var addonAllowed = false
    /// Progressive Knockout play-chip bounty mode (requires `buyIn > 0`, P16.2, D-1).
    public var pko = false
    /// Synchronized 5-minute break interval in levels (0 = disabled, P16.1).
    public var breakEveryLevels = 0
    /// What a finished action says, shown once.
    public private(set) var notice: String?
    public private(set) var busy = false
    private let client: APIClient

    public static let mttSeats = [6, 9]
    public static let shootoutFields = [4, 8, 12, 16, 18, 27, 36]
    public static let lateRegOptions = [0, 2, 3, 4, 6]
    /// Bots that may fill an MTT's field, including `RiverMind Lifelike` personas (P16.1).
    public static let mttBots: Set<String> = ["heuristic", "medium", "hard", "lifelike", "random", "calling_station"]

    public init(client: APIClient) { self.client = client }

    /// Bot kinds offered for the current tournament kind and table size.
    public func offeredBots(from config: ConfigResponse) -> [BotOption] {
        config.bots.filter {
            ($0.seats?.contains(seats) ?? true) && (kind == .sng || Self.mttBots.contains($0.kind))
        }
    }

    /// Seat count options allowed for the current kind and structure preset.
    public func offeredSeats(from config: ConfigResponse) -> [Int] {
        if let fixed = structure.fixedSeats { return [fixed] }
        return kind == .mtt ? Self.mttSeats : config.seatCounts
    }

    /// Field size options allowed for an MTT (shootout adds 4, 8, 16).
    public func offeredFields(from config: ConfigResponse) -> [Int] {
        if structure == .shootout { return Self.shootoutFields }
        return config.tournamentFields ?? [12, 18, 27, 36]
    }

    /// Level speed options allowed for the current structure preset.
    public func offeredLevelSeconds(from config: ConfigResponse) -> [Int] {
        if structure == .hyper { return [90] }
        return config.tournamentLevelSeconds ?? [180, 300]
    }

    /// Apply a newly chosen structure preset, keeping seats, speed, field, and bots valid.
    public func applyStructure(_ next: TournamentStructure, from config: ConfigResponse) {
        structure = next
        levelSeconds = next.defaultLevelSeconds
        if let fixed = next.fixedSeats {
            seats = fixed
        }
        syncSelections(from: config)
    }

    /// Keeps `seats`, `field`, `levelSeconds`, `pko`, and `bots` valid when changing form options.
    public func syncSelections(from config: ConfigResponse) {
        let validSeats = offeredSeats(from: config)
        if !validSeats.contains(seats) {
            seats = validSeats.contains(9) && kind == .mtt ? 9 : (validSeats.first ?? 6)
        }
        if kind == .mtt {
            let validFields = offeredFields(from: config)
            if !validFields.contains(field) {
                field = validFields.first ?? 12
            }
        }
        let validSpeeds = offeredLevelSeconds(from: config)
        if !validSpeeds.contains(levelSeconds) {
            levelSeconds = structure.defaultLevelSeconds
        }
        if buyIn <= 0 {
            pko = false
        }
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

    /// Registering MTT IDs this viewer is currently waiting on to start (for instant auto-seat polling).
    public var waitingMttIDs: Set<String> {
        guard let tournaments = list.value?.tournaments else { return [] }
        return Set(
            tournaments.compactMap { t in
                guard t.seated, let info = t.tournament, info.kind == .mtt, info.status == .registering else {
                    return nil
                }
                return t.tableID
            })
    }

    /// Returns the first table ID to auto-seat into if any previously waiting MTT has started.
    public func startedTableID(forWaiting waiting: Set<String>) -> String? {
        guard !waiting.isEmpty, let tournaments = list.value?.tournaments else { return nil }
        for t in tournaments where waiting.contains(t.tableID) {
            if let info = t.tournament, info.status == .running, let yours = info.yourTable {
                return yours
            }
        }
        return nil
    }

    public func load() async {
        await list.run { try await client.tournaments() }
    }

    public func loadScheduled() async {
        await scheduled.run { try await client.scheduledTournaments() }
    }

    public func loadHistory() async {
        await history.run { try await client.tournamentHistory() }
    }

    /// Run `task`, then read the tournament list again; resolves to the table to follow, if any.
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
        let request = NewTournamentProRequest(
            seats: seats,
            buyIn: buyIn,
            levelSeconds: levelSeconds,
            bots: bots,
            isPrivate: isPrivate,
            kind: kind,
            field: mtt ? field : nil,
            structure: structure,
            anteMode: anteMode,
            breakEveryLevels: breakEveryLevels > 0 ? breakEveryLevels : nil,
            lateRegLevels: lateRegLevels > 0 ? lateRegLevels : nil,
            reentryAllowed: reentryAllowed ? true : nil,
            addonAllowed: addonAllowed ? true : nil,
            pko: (pko && buyIn > 0) ? true : nil
        )
        return await act {
            let made = try await client.newTournamentPro(request)
            return mtt ? nil : made.tableID
        }
    }

    /// Register for a tournament; resolves to its table, or nil for an MTT not yet started.
    public func register(_ table: TableSummary) async -> String? {
        let mtt = table.tournament?.kind == .mtt
        return await act {
            let made = try await client.registerTournament(table: table.tableID)
            if mtt {
                // Late registration into a running MTT seats the player immediately; check detail.
                if table.tournament?.status == .running,
                   let detail = try? await client.tournamentDetail(id: table.tableID),
                   let tableID = detail.viewer.tableID ?? detail.tournament.yourTable
                {
                    return tableID
                }
                return nil
            }
            return made.tableID
        }
    }

    public func unregister(_ table: TableSummary) async {
        _ = await act {
            try await client.unregisterTournament(table: table.tableID)
            return nil
        }
    }

    /// Start a tournament now; for an MTT, resolves immediately to the viewer's seated table ID
    /// so the app opens the table without requiring manual pull-to-refresh (P16.1).
    @discardableResult
    public func start(_ table: TableSummary) async -> String? {
        let mtt = table.tournament?.kind == .mtt
        return await act {
            try await client.startTournament(table: table.tableID)
            guard mtt else { return nil }
            if let detail = try? await client.tournamentDetail(id: table.tableID),
               let assigned = detail.viewer.tableID ?? detail.tournament.yourTable ?? detail.tableIDs.first
            {
                return assigned
            }
            let refreshed = try await client.tournaments()
            if let found = refreshed.tournaments.first(where: { $0.tableID == table.tableID }),
               let assigned = found.tournament?.yourTable ?? found.tournament?.tableIds?.first
            {
                return assigned
            }
            return nil
        }
    }

    /// 1-click register for an open scheduled MTT (`activeTournamentID != nil`, P16.2).
    public func registerScheduled(_ item: ScheduledTournamentView) async -> String? {
        guard let activeID = item.activeTournamentID else { return nil }
        let tableID = await act {
            _ = try await client.registerTournament(table: activeID)
            if let detail = try? await client.tournamentDetail(id: activeID),
               detail.status == .running,
               let seatedTable = detail.viewer.tableID ?? detail.tournament.yourTable
            {
                return seatedTable
            }
            return nil
        }
        await loadScheduled()
        return tableID
    }

    /// 1-click unregister from an open scheduled MTT (P16.2).
    public func unregisterScheduled(_ item: ScheduledTournamentView) async {
        guard let activeID = item.activeTournamentID else { return }
        _ = await act {
            try await client.unregisterTournament(table: activeID)
            return nil
        }
        await loadScheduled()
    }
}
