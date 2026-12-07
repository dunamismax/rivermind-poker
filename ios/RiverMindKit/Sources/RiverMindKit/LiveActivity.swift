import Foundation

#if canImport(ActivityKit) && os(iOS)
    import ActivityKit
#endif

// Live Activities & Dynamic Island shared data model (P16.3).
//
// PRIVACY INVARIANT: Private hole cards (`SeatInfo.cards`) and made-hand strength are NEVER
// included in `TableLiveActivitySnapshot` or `RiverMindTableActivityAttributes`. Only public
// table context (table name, blinds, pot, turn countdown, status, and tournament rank/level
// timer) is surfaced on the Lock Screen and Dynamic Island.

/// Platform-neutral snapshot describing what a Live Activity displays for an active table.
/// Tested directly on macOS via `swift test` and converted to `RiverMindTableActivityAttributes`
/// on iOS.
public struct TableLiveActivitySnapshot: Codable, Sendable, Hashable {
    public var tableID: String
    public var tableName: String
    public var isTournament: Bool
    public var blindsText: String
    public var potText: String
    public var potChips: Int
    public var isMyTurn: Bool
    /// Local-clock deadline when the viewer's turn expires (nil when not the viewer's turn).
    public var turnDeadline: Date?
    public var statusText: String
    /// Tournament-only current standing rank (1-based).
    public var tournamentRank: Int?
    /// Tournament-only remaining players count.
    public var tournamentPlayersLeft: Int?
    /// Tournament-only current blind level (1-based).
    public var tournamentLevel: Int?
    /// Tournament-only local-clock date when the next blind level begins.
    public var nextLevelAt: Date?
    public var paused: Bool

    public init(
        tableID: String,
        tableName: String,
        isTournament: Bool,
        blindsText: String,
        potText: String,
        potChips: Int,
        isMyTurn: Bool,
        turnDeadline: Date?,
        statusText: String,
        tournamentRank: Int?,
        tournamentPlayersLeft: Int?,
        tournamentLevel: Int?,
        nextLevelAt: Date?,
        paused: Bool
    ) {
        self.tableID = tableID
        self.tableName = tableName
        self.isTournament = isTournament
        self.blindsText = blindsText
        self.potText = potText
        self.potChips = potChips
        self.isMyTurn = isMyTurn
        self.turnDeadline = turnDeadline
        self.statusText = statusText
        self.tournamentRank = tournamentRank
        self.tournamentPlayersLeft = tournamentPlayersLeft
        self.tournamentLevel = tournamentLevel
        self.nextLevelAt = nextLevelAt
        self.paused = paused
    }
}

/// Builds a privacy-safe `TableLiveActivitySnapshot` from a live `TableView`.
public enum TableLiveActivityBuilder {
    /// Returns `nil` when a Live Activity should end or not be started: practice tables,
    /// unseated spectators, or finished/cancelled tournaments.
    public static func snapshot(
        from view: TableView,
        clockOffset: Double = 0,
        tournamentDetail: TournamentDetailResponse? = nil,
        displayInBB: Bool = false
    ) -> TableLiveActivitySnapshot? {
        guard view.practice != true else { return nil }
        guard TableWords.me(view) != nil else { return nil }
        if let info = view.tournament, info.status == .finished || info.status == .cancelled {
            return nil
        }

        let bb = max(1, view.settings.bigBlind)
        let blindsText = ChipFormat.blinds(
            small: view.settings.smallBlind,
            big: view.settings.bigBlind,
            ante: view.settings.ante,
            inBB: displayInBB)

        let potChips = view.hand?.pot ?? 0
        let potText = potChips > 0
            ? "Pot \(ChipFormat.amount(potChips, bigBlind: bb, inBB: displayInBB))"
            : "Between hands"

        let myTurn = TableWords.myTurn(view)
        let turnDeadline: Date? = myTurn
            ? view.turn.map { Date(timeIntervalSince1970: $0.final + clockOffset) }
            : nil

        let paused = view.paused == true
        let statusText: String
        if paused {
            statusText = "Paused by host"
        } else if myTurn {
            statusText = "Your turn"
        } else if view.you.sittingOut {
            statusText = "Sitting out"
        } else if let waiting = TableWords.waitingFor(view) {
            statusText = "Waiting for \(waiting)"
        } else if view.hand?.result != nil {
            statusText = "Next hand soon"
        } else if let info = view.tournament, info.status == .registering {
            statusText = "Registering (\(info.entrants)/\(info.field ?? info.seats))"
        } else {
            statusText = "Waiting for hand"
        }

        let isTournament = view.tournament != nil
        var tournamentRank: Int?
        var tournamentPlayersLeft: Int?
        var tournamentLevel: Int?
        var nextLevelAt: Date?

        if let info = view.tournament {
            tournamentPlayersLeft = tournamentDetail?.remainingCount ?? info.left
            tournamentLevel = info.level
            if let nextAt = info.nextLevelAt {
                nextLevelAt = Date(timeIntervalSince1970: nextAt + clockOffset)
            }
            if let detailRank = tournamentDetail?.viewer.rank
                ?? tournamentDetail?.leaderboard.first(where: \.you)?.rank
            {
                tournamentRank = detailRank
            }
        }

        return TableLiveActivitySnapshot(
            tableID: view.tableID,
            tableName: view.name,
            isTournament: isTournament,
            blindsText: blindsText,
            potText: potText,
            potChips: potChips,
            isMyTurn: myTurn,
            turnDeadline: turnDeadline,
            statusText: statusText,
            tournamentRank: tournamentRank,
            tournamentPlayersLeft: tournamentPlayersLeft,
            tournamentLevel: tournamentLevel,
            nextLevelAt: nextLevelAt,
            paused: paused
        )
    }

    /// Deep-link URL used by the Live Activity / Dynamic Island to jump directly back to the table.
    public static func tableURL(origin: URL = Server.live.origin, tableID: String) -> URL? {
        var components = URLComponents(url: origin, resolvingAgainstBaseURL: false)
        components?.path = "/"
        components?.queryItems = [URLQueryItem(name: "table", value: tableID)]
        return components?.url
    }
}

#if canImport(ActivityKit) && os(iOS)
    /// Shared `ActivityAttributes` linking the main app and the `RiverMindLiveActivity` Widget Extension.
    /// Contains zero hole-card fields so private hand data can never leak onto the Lock Screen.
    public struct RiverMindTableActivityAttributes: ActivityAttributes, Sendable {
        public struct ContentState: Codable, Hashable, Sendable {
            public var blindsText: String
            public var potText: String
            public var potChips: Int
            public var isMyTurn: Bool
            public var turnDeadline: Date?
            public var statusText: String
            public var tournamentRank: Int?
            public var tournamentPlayersLeft: Int?
            public var tournamentLevel: Int?
            public var nextLevelAt: Date?
            public var paused: Bool

            public init(
                blindsText: String,
                potText: String,
                potChips: Int,
                isMyTurn: Bool,
                turnDeadline: Date? = nil,
                statusText: String,
                tournamentRank: Int? = nil,
                tournamentPlayersLeft: Int? = nil,
                tournamentLevel: Int? = nil,
                nextLevelAt: Date? = nil,
                paused: Bool = false
            ) {
                self.blindsText = blindsText
                self.potText = potText
                self.potChips = potChips
                self.isMyTurn = isMyTurn
                self.turnDeadline = turnDeadline
                self.statusText = statusText
                self.tournamentRank = tournamentRank
                self.tournamentPlayersLeft = tournamentPlayersLeft
                self.tournamentLevel = tournamentLevel
                self.nextLevelAt = nextLevelAt
                self.paused = paused
            }

            public init(snapshot: TableLiveActivitySnapshot) {
                self.init(
                    blindsText: snapshot.blindsText,
                    potText: snapshot.potText,
                    potChips: snapshot.potChips,
                    isMyTurn: snapshot.isMyTurn,
                    turnDeadline: snapshot.turnDeadline,
                    statusText: snapshot.statusText,
                    tournamentRank: snapshot.tournamentRank,
                    tournamentPlayersLeft: snapshot.tournamentPlayersLeft,
                    tournamentLevel: snapshot.tournamentLevel,
                    nextLevelAt: snapshot.nextLevelAt,
                    paused: snapshot.paused
                )
            }
        }

        public var tableID: String
        public var tableName: String
        public var isTournament: Bool

        public init(tableID: String, tableName: String, isTournament: Bool) {
            self.tableID = tableID
            self.tableName = tableName
            self.isTournament = isTournament
        }

        public init(snapshot: TableLiveActivitySnapshot) {
            self.init(
                tableID: snapshot.tableID,
                tableName: snapshot.tableName,
                isTournament: snapshot.isTournament
            )
        }
    }
#endif
