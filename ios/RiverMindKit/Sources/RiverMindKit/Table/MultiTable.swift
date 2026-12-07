import Foundation
import Observation

// Multi-table session manager for native iOS (P13.4): follows and plays up to 4
// simultaneous tables with turn-urgency badges and an optional automatic jump-to-turn
// behavior, while keeping E2E voice (D-15) strictly scoped to the single active table.

/// Summary shown inside each quick-switch table pill (P13.4).
public struct TablePillSummary: Sendable, Hashable, Identifiable {
    public let id: String
    public let title: String
    public let holeCards: [Card]
    public let pot: Int
    public let bigBlind: Int
    public let isMyTurn: Bool
    public let turnFinal: Double?
    public let clockOffset: Double
    public let isActive: Bool
    public let isSeated: Bool

    public init(
        id: String,
        title: String,
        holeCards: [Card],
        pot: Int,
        bigBlind: Int,
        isMyTurn: Bool,
        turnFinal: Double?,
        clockOffset: Double,
        isActive: Bool,
        isSeated: Bool
    ) {
        self.id = id
        self.title = title
        self.holeCards = holeCards
        self.pot = pot
        self.bigBlind = bigBlind
        self.isMyTurn = isMyTurn
        self.turnFinal = turnFinal
        self.clockOffset = clockOffset
        self.isActive = isActive
        self.isSeated = isSeated
    }

    @MainActor
    public static func from(connection: TableConnection, tableID: String, isActive: Bool) -> TablePillSummary {
        guard let view = connection.view else {
            return TablePillSummary(
                id: tableID, title: "Joining…", holeCards: [], pot: 0, bigBlind: 100,
                isMyTurn: false, turnFinal: nil, clockOffset: connection.clockOffset,
                isActive: isActive, isSeated: false)
        }
        let me = TableWords.me(view)
        let cards = (me != nil && me?.folded == false) ? (me?.cards ?? []) : []
        let myTurn = TableWords.myTurn(view)
        let shortTitle: String
        if view.practice == true {
            shortTitle = "Practice"
        } else if view.tournament != nil {
            shortTitle = "Tourn \(view.settings.smallBlind)/\(view.settings.bigBlind)"
        } else {
            shortTitle = "\(view.settings.smallBlind)/\(view.settings.bigBlind)"
        }
        return TablePillSummary(
            id: tableID,
            title: shortTitle,
            holeCards: cards,
            pot: view.hand?.pot ?? 0,
            bigBlind: view.settings.bigBlind,
            isMyTurn: myTurn,
            turnFinal: myTurn ? view.turn?.final : nil,
            clockOffset: connection.clockOffset,
            isActive: isActive,
            isSeated: me != nil
        )
    }
}

/// Manages up to 4 simultaneous `TableConnection` instances (P13.4).
@MainActor
@Observable
public final class MultiTableSession {
    /// Maximum simultaneous tables allowed in the app (matches P13.4 server cap).
    public nonisolated static let maxTables = 4

    /// Ordered IDs of currently open tables (up to `maxTables`).
    public private(set) var order: [String] = []
    /// Live connections keyed by `tableID`.
    public private(set) var connections: [String: TableConnection] = [:]
    /// Currently displayed table ID, or `nil` when viewing the Lobby.
    public private(set) var activeTableID: String?
    /// Standby connection handed to the Lobby so opening a table adopts into this manager seamlessly.
    public private(set) var standby: TableConnection
    /// Last closed-table notice when a table closes unexpectedly.
    public private(set) var closedMessage: String?
    /// User-facing notice (e.g., when already at the 4-table cap).
    public private(set) var limitMessage: String?
    /// Whether automatic jump-to-turn is active (synced from `Preferences.autoJumpTurn`).
    public var autoJumpToTurn = false

    private let client: APIClient
    private let makeSocket: SocketMaker
    private let primaryMemory: TableMemory?
    private let schedule: Scheduler?
    private let now: @Sendable () -> Double
    /// Tracks which turn sequence already triggered an auto-jump per table, so manual switches are respected.
    private var jumpedTurnSeq: [String: Int] = [:]
    private var watchingNetwork = false
    private var currentPhase: TableConnection.AppPhase = .active

    public init(
        client: APIClient,
        makeSocket: @escaping SocketMaker = URLSessionTableSocket.maker,
        memory: TableMemory? = nil,
        schedule: Scheduler? = nil,
        now: @escaping @Sendable () -> Double = { Date().timeIntervalSince1970 }
    ) {
        self.client = client
        self.makeSocket = makeSocket
        self.primaryMemory = memory
        self.schedule = schedule
        self.now = now
        self.standby = TableConnection(
            client: client, makeSocket: makeSocket, memory: nil, schedule: schedule, now: now)
        wireStandby(self.standby)
    }

    /// The currently active `TableConnection`, if viewing a table.
    public var activeConnection: TableConnection? {
        guard let activeTableID else { return nil }
        return connections[activeTableID]
    }

    /// The connection to hand to Lobby/Invite screens: active table when on a table,
    /// otherwise the standby slot ready to join a new table without disturbing open ones.
    public var targetConnection: TableConnection {
        activeConnection ?? standby
    }

    /// Whether another table can be added right now.
    public var canAddTable: Bool {
        order.count < Self.maxTables
    }

    /// Quick-switch pill summaries for every open table in order.
    public var pills: [TablePillSummary] {
        order.compactMap { id in
            guard let conn = connections[id] else { return nil }
            return TablePillSummary.from(connection: conn, tableID: id, isActive: id == activeTableID)
        }
    }

    /// Count of background tables currently awaiting the player's turn.
    public var urgentBackgroundCount: Int {
        pills.filter { !$0.isActive && $0.isMyTurn }.count
    }

    /// Restores the remembered table from an earlier launch (preserving single-table launch behavior).
    @discardableResult
    public func start() -> Bool {
        guard let saved = primaryMemory?.load(), !saved.isEmpty else { return false }
        openOrFocus(saved)
        return true
    }

    /// Starts network-change watching across all current and future connections.
    public func watchNetwork() {
        watchingNetwork = true
        for conn in connections.values { conn.watchNetwork() }
    }

    /// Forwards SwiftUI scene phase to every open table connection.
    public func phase(_ phase: TableConnection.AppPhase) {
        currentPhase = phase
        for conn in connections.values { conn.phase(phase) }
    }

    /// Syncs wallet balance across open and standby connections for auto-sit buy-ins.
    public func syncBalance(_ balance: Int?) {
        standby.balance = balance
        for conn in connections.values { conn.balance = balance }
    }

    /// Switches immediately to an already-open table.
    public func focus(_ tableID: String) {
        guard connections[tableID] != nil else { return }
        limitMessage = nil
        activeTableID = tableID
        persistPrimary()
    }

    /// Jumps straight to `tableID` (used by deep-link push `/?table=<id>`): focuses it if
    /// already open, or opens it (making room if at the 4-table cap).
    public func openOrFocus(_ tableID: String) {
        limitMessage = nil
        if connections[tableID] != nil {
            activeTableID = tableID
            persistPrimary()
            return
        }
        if order.count >= Self.maxTables {
            // Free an unseated/spectated slot first; otherwise disconnect the oldest background slot.
            let victim = order.first(where: { id in
                guard let view = connections[id]?.view else { return true }
                return TableWords.me(view) == nil
            }) ?? order.first(where: { $0 != activeTableID }) ?? order.first
            if let victim {
                detach(victim)
            }
        }
        standby.follow(tableID)
    }

    /// Shows the Lobby while keeping all open tables connected in the background.
    public func showLobby() {
        limitMessage = nil
        activeTableID = nil
    }

    /// Leaves a specific open table cleanly (sends `leave_table` and removes its slot).
    public func leave(_ tableID: String) {
        guard let conn = connections[tableID] else { return }
        conn.leave()
    }

    /// Forgets every open table without sending `leave_table` (e.g. after deleting the guest).
    public func forgetAll() {
        let all = Array(connections.values)
        order = []
        connections = [:]
        activeTableID = nil
        jumpedTurnSeq = [:]
        primaryMemory?.save(nil)
        for conn in all {
            conn.onStop = nil
            conn.onFollow = nil
            conn.onTable = nil
            conn.forgetTable()
        }
        standby.onStop = nil
        standby.onFollow = nil
        standby.forgetTable()
        wireStandby(standby)
    }

    // MARK: - Internal lifecycle wiring

    private func makeConnection() -> TableConnection {
        let conn = TableConnection(
            client: client, makeSocket: makeSocket, memory: nil, schedule: schedule, now: now)
        conn.balance = standby.balance
        if watchingNetwork { conn.watchNetwork() }
        return conn
    }

    private func wireStandby(_ conn: TableConnection) {
        conn.onFollow = { [weak self, weak conn] _, nextID in
            guard let self, let conn else { return }
            self.adoptStandby(conn, tableID: nextID)
        }
        conn.onStop = { _, _ in }
    }

    private func adoptStandby(_ conn: TableConnection, tableID: String) {
        limitMessage = nil
        // Already open? Focus the existing connection and drop the duplicate standby without leaving.
        if connections[tableID] != nil {
            conn.onFollow = nil
            conn.onStop = nil
            conn.forgetTable()
            standby = makeConnection()
            wireStandby(standby)
            activeTableID = tableID
            persistPrimary()
            return
        }
        if order.count >= Self.maxTables {
            conn.onFollow = nil
            conn.onStop = nil
            conn.forgetTable()
            standby = makeConnection()
            wireStandby(standby)
            limitMessage = "You can follow at most \(Self.maxTables) tables at once. Leave a table to open another."
            return
        }
        if watchingNetwork { conn.watchNetwork() }
        connections[tableID] = conn
        order.append(tableID)
        activeTableID = tableID
        closedMessage = nil
        wireManaged(conn)
        standby = makeConnection()
        wireStandby(standby)
        persistPrimary()
    }

    private func wireManaged(_ conn: TableConnection) {
        conn.onFollow = { [weak self, weak conn] previousID, nextID in
            guard let self, let conn else { return }
            self.rekeyManaged(conn, from: previousID, to: nextID)
        }
        conn.onStop = { [weak self, weak conn] previousID, closed in
            guard let self, let conn else { return }
            self.handleStopped(conn, tableID: previousID, closedMessage: closed)
        }
        conn.onTable = { [weak self] message in
            self?.handleTableUpdate(message)
        }
    }

    private func rekeyManaged(_ conn: TableConnection, from previousID: String?, to nextID: String) {
        if previousID == nextID { return }
        // If `nextID` is already managed by another connection, drop the old one and focus the existing one.
        if let existing = connections[nextID], existing !== conn {
            if let previousID {
                connections.removeValue(forKey: previousID)
                order.removeAll { $0 == previousID }
            }
            conn.onFollow = nil
            conn.onStop = nil
            conn.onTable = nil
            conn.forgetTable()
            activeTableID = nextID
            persistPrimary()
            return
        }
        if let previousID, let idx = order.firstIndex(of: previousID) {
            connections.removeValue(forKey: previousID)
            order[idx] = nextID
        } else if !order.contains(nextID) {
            order.append(nextID)
        }
        connections[nextID] = conn
        if activeTableID == previousID { activeTableID = nextID }
        persistPrimary()
    }

    private func handleStopped(_ conn: TableConnection, tableID: String?, closedMessage: String?) {
        let key = tableID ?? connections.first(where: { $0.value === conn })?.key
        guard let key else { return }
        if connections[key] === conn {
            connections.removeValue(forKey: key)
        }
        order.removeAll { $0 == key }
        jumpedTurnSeq.removeValue(forKey: key)
        if let closedMessage { self.closedMessage = closedMessage }
        if activeTableID == key {
            activeTableID = order.first
        }
        persistPrimary()
    }

    private func detach(_ tableID: String) {
        guard let conn = connections.removeValue(forKey: tableID) else { return }
        order.removeAll { $0 == tableID }
        jumpedTurnSeq.removeValue(forKey: tableID)
        conn.onFollow = nil
        conn.onStop = nil
        conn.onTable = nil
        conn.disconnect()
        if activeTableID == tableID { activeTableID = order.first }
        persistPrimary()
    }

    private func handleTableUpdate(_ message: TableMessage) {
        guard autoJumpToTurn,
              let activeID = activeTableID,
              activeID != message.tableID,
              TableWords.myTurn(message.view),
              let seq = message.view.turn?.seq
        else { return }
        // Never yank focus away if the currently active table also needs the player's action.
        if let activeView = connections[activeID]?.view, TableWords.myTurn(activeView) {
            return
        }
        if jumpedTurnSeq[message.tableID] == seq { return }
        jumpedTurnSeq[message.tableID] = seq
        activeTableID = message.tableID
        persistPrimary()
    }

    private func persistPrimary() {
        primaryMemory?.save(activeTableID ?? order.first)
    }
}
