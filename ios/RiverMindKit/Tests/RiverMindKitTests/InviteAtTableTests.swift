import Foundation
import Testing
@testable import RiverMindKit

/// An invite opened while the app is at a table (P6A.3), and a table reached before the
/// lobby has the config.

private let offeredBots = """
    {"protocol":2,"seat_counts":[2,3,4,5,6,7,8,9],
     "stakes":[{"small_blind":50,"big_blind":100}],
     "reactions":[],"practice_stack":10000,"oldest_app_build":1,
     "bots":[{"kind":"random","label":"Random bot"},{"kind":"heuristic","label":"RiverMind Easy"}]}
    """
private let newGuest = #"{"player_id":"p1","name":"Keen Marten 47","created":true,"balance":20000}"#
private let walletBody = #"{"balance":20000,"notice":"Play money only.","entries":[]}"#

private func invited(_ id: String, free: Int = 1, position: Int? = nil) -> String {
    """
    {"table_id":"\(id)","name":"Friends","seat_count":6,"small_blind":50,"big_blind":100,"min_buy_in":4000,
     "max_buy_in":10000,"private":true,"people":\(6 - free),"bots":0,"free_seats":\(free),"bot_seats":0,
     "holds":0,"waitlist":0,"hand_no":3,"seated":false,"hold":null,
     "waitlist_position":\(position.map(String.init) ?? "null"),"blocked":false}
    """
}

@MainActor
private final class AtTable {
    let server: FakeServer
    let sockets = Sockets()
    let lobby: LobbyModel
    let table: TableConnection

    init(_ routes: [String: [FakeServer.Reply]]) {
        server = FakeServer(routes)
        let client = APIClient(server: Server(origin: "http://127.0.0.1:9")!, transport: server.transport)
        lobby = LobbyModel(client: client)
        let made = sockets
        table = TableConnection(
            client: client,
            makeSocket: { request in
                let socket = FakeSocket(request: request)
                made.add(socket)
                return socket
            }, memory: MemoryTableMemory(), schedule: ManualScheduler().scheduler)
    }

    /// The guest is at table `t1`, its socket open.
    func seated() async {
        table.follow("t1")
        await eventually { table.connected && sockets.all.first?.types == ["hello", "join_table"] }
    }

    var first: FakeSocket { sockets.all[0] }
    func posted(_ path: String) -> Bool { server.requests.contains { $0.url!.path() == path && $0.httpMethod == "POST" } }
}

private func reply(_ text: String, _ status: Int = 200) -> FakeServer.Reply {
    .init(status: status, body: Data(text.utf8))
}

@MainActor
@Suite struct InviteAtTableTests {
    @Test func joinsTheInvitedTableBeforeLeavingThisOne() async throws {
        let h = AtTable([
            "GET /api/invites/abc": [reply(invited("t5"))],
            "POST /api/tables/t5/seat": [reply(#"{"table_id":"t5","seat":2,"seated":true,"hold":null}"#)],
            "GET /api/wallet": [reply(walletBody)],
        ])
        await h.seated()
        await h.lobby.openInvite("abc")
        #expect(InviteAtTable.offer(try #require(h.lobby.invite), at: nil, balance: 20_000) == .join(full: false, short: nil))

        await h.lobby.leaveAndAcceptInvite(on: h.table)
        #expect(h.lobby.invite == nil && h.lobby.busy == nil)
        // The seat was asked for with the invite, then the old table was left over its socket.
        let seat = try #require(h.server.requests.first { $0.url!.path() == "/api/tables/t5/seat" })
        let sent = try JSONSerialization.jsonObject(with: seat.httpBody ?? Data()) as? [String: Any]
        #expect(sent?["invite"] as? String == "abc")
        await eventually { h.first.closed }
        #expect(h.first.types == ["hello", "join_table", "leave_table"])
        #expect(h.first.sent.last?["table_id"] as? String == "t1")
        // And the invited table is followed.
        #expect(h.table.tableID == "t5")
        await eventually { h.sockets.all.count == 2 && h.sockets.all[1].sent.last?["table_id"] as? String == "t5" }
    }

    @Test func aRefusedSeatLeavesTheGuestWhereTheyWere() async throws {
        let h = AtTable([
            "GET /api/invites/abc": [reply(invited("t5"))],
            "POST /api/tables/t5/seat": [reply(#"{"detail":"That seat was just taken."}"#, 409)],
        ])
        await h.seated()
        await h.lobby.openInvite("abc")
        await h.lobby.leaveAndAcceptInvite(on: h.table)
        #expect(h.lobby.invite?.refused == "That seat was just taken.")
        #expect(h.table.tableID == "t1" && h.table.connected)
        #expect(h.first.types == ["hello", "join_table"] && !h.first.closed)
        #expect(h.sockets.all.count == 1)

        // “Stay here” puts the invite away and leaves the table as it was.
        h.lobby.dismissInvite()
        #expect(h.lobby.invite == nil && h.table.tableID == "t1")
    }

    @Test func aFullTablesLineIsJoinedAndTheLobbyShowsThePlace() async throws {
        let h = AtTable([
            "GET /api/invites/abc": [reply(invited("t5", free: 0)), reply(invited("t5", free: 0, position: 1))],
            "POST /api/tables/t5/waitlist": [reply(#"{"table_id":"t5","position":1}"#)],
            "GET /api/wallet": [reply(walletBody)],
        ])
        await h.seated()
        await h.lobby.openInvite("abc")
        #expect(InviteAtTable.offer(try #require(h.lobby.invite), at: nil, balance: 20_000) == .join(full: true, short: nil))
        await h.lobby.leaveAndAcceptInvite(on: h.table)
        await eventually { h.first.closed }
        #expect(h.first.types.last == "leave_table")
        #expect(h.table.tableID == nil)
        #expect(h.lobby.invite?.table?.waitlistPosition == 1)
        #expect(InviteAtTable.offer(try #require(h.lobby.invite), at: nil, balance: 20_000) == .waiting(1))
        #expect(!h.posted("/api/tables/t5/seat"))
    }

    @Test func aClosedInviteSaysSo() async throws {
        let h = AtTable(["GET /api/invites/old": [reply(#"{"detail":"That invite has expired."}"#, 404)]])
        await h.seated()
        await h.lobby.openInvite("old")
        let invite = try #require(h.lobby.invite)
        #expect(InviteAtTable.offer(invite, at: nil, balance: nil) == .unusable("That invite has expired."))
        // Nothing can be joined, so nothing is left.
        await h.lobby.leaveAndAcceptInvite(on: h.table)
        #expect(h.table.tableID == "t1" && h.first.types == ["hello", "join_table"])
    }

    @Test func theWalletMustCoverTheBuyIn() throws {
        let listed = try JSONDecoder().decode(TableSummary.self, from: Data(invited("t5").utf8))
        let invite = LobbyModel.InviteState(code: "abc", table: listed)
        guard case let .join(full, short) = InviteAtTable.offer(invite, at: nil, balance: 1_000) else {
            Issue.record("no join"); return
        }
        #expect(!full && short == LobbyWords.inviteShort(listed, balance: 1_000) && short != nil)
        #expect(InviteAtTable.seatsLine(listed) == "6 seats, 1 free.")
    }

    @Test func anInviteToTheTableTheGuestSitsAtSaysSo() throws {
        let message = recordedTable { you($0)["legal"] is [String: Any] }
        let view = try JSONDecoder().decode(TableMessage.self, from: JSONSerialization.data(withJSONObject: message)).view
        #expect(view.you.seat != nil)
        let listed = try JSONDecoder().decode(TableSummary.self, from: Data(invited(view.tableID).utf8))
        #expect(InviteAtTable.offer(.init(code: "abc", table: listed), at: view, balance: 20_000) == .here)
    }

    @Test func leavingInAHandSaysWhatItCosts() throws {
        // The guest's turn at the recorded table: dealt in and not folded.
        let message = recordedTable { you($0)["legal"] is [String: Any] }
        var view = try JSONDecoder().decode(TableMessage.self, from: JSONSerialization.data(withJSONObject: message)).view
        let seat = try #require(view.you.seat)
        let hand = try #require(view.hand)
        let put = hand.posts.filter { $0.seat == seat }.map(\.amount).reduce(0, +)
            + hand.actions.filter { $0.seat == seat }.map(\.added).reduce(0, +)
        #expect(InviteAtTable.inPot(view) == put)

        view.practice = false
        let cost = try #require(InviteAtTable.leaveCost(view))
        #expect(cost.hasPrefix("You are in a hand here: leaving folds it"))
        #expect(cost.contains(put == 0 ? "folds it." : "\(ConfigResponse.chips(put)) play chips you have put in"))
        view.practice = true
        #expect(InviteAtTable.leaveCost(view) == "You are in a hand here: leaving folds it.")

        view.seats[seat]?.allIn = true
        #expect(InviteAtTable.leaveCost(view) == "You are all in here: the hand is played out without you.")
        view.seats[seat]?.allIn = false

        // Folded, between hands or only watching: leaving costs nothing.
        view.seats[seat]?.folded = true
        #expect(InviteAtTable.leaveCost(view) == nil)
        view.seats[seat]?.folded = false
        view.you.seat = nil
        #expect(InviteAtTable.leaveCost(view) == nil)
        #expect(InviteAtTable.leaveCost(nil) == nil)
    }

    @Test func aTableReachedBeforeTheConfigListsItsOpponentsWhenItComes() async throws {
        let server = FakeServer(["GET /api/config": (200, offeredBots), "POST /api/session": (200, newGuest)])
        let client = APIClient(server: Server(origin: "http://127.0.0.1:9")!, transport: server.transport)
        let lobby = LobbyModel(client: client)
        // A launch into a remembered table makes its model before the lobby has loaded.
        let model = TableModel(connection: TableConnection(client: client), client: client) { lobby.config }
        #expect(model.opponents.isEmpty)
        await lobby.load()
        #expect(model.opponents.map(\.kind) == ["heuristic"])
    }
}
