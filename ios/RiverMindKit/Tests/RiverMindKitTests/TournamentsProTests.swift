import Foundation
import Testing

@testable import RiverMindKit

/// P16.1 & P16.2 iOS kit tests: tournament detail lobby, MTT railbird switcher, PKO seat bounties,
/// scheduled MTTs, presets, BBA, re-entry/add-on, instant MTT auto-seat, and HUD/finish helpers.
@MainActor
@Suite struct TournamentsProTests {
    private static let mttDetailJSON = #"""
        {
          "id": "mtt_alpha",
          "name": "Daily 1,000-Chip PKO",
          "kind": "mtt",
          "status": "running",
          "private": false,
          "club_id": null,
          "structure": "turbo",
          "ante_mode": "bba",
          "starting_stack": 1500,
          "buy_in": 1000,
          "level_seconds": 180,
          "break_every_levels": 4,
          "break_seconds": 300,
          "on_break": false,
          "break_ends_at": null,
          "late_reg_levels": 3,
          "late_reg_open": false,
          "reentry_allowed": true,
          "max_reentries": 1,
          "addon_allowed": true,
          "addon_chips": 1500,
          "addon_cost": 1000,
          "pko": true,
          "starting_bounty": 500,
          "hand_for_hand": true,
          "bubble": true,
          "remaining_count": 6,
          "paid_places": 5,
          "average_stack": 4500,
          "average_stack_bb": 22.5,
          "blind_schedule": [
            {"level":1,"small_blind":10,"big_blind":20,"ante":0,"ante_mode":"bba","duration_seconds":180,"is_break_after":false},
            {"level":4,"small_blind":50,"big_blind":100,"ante":0,"ante_mode":"bba","duration_seconds":180,"is_break_after":true},
            {"level":6,"small_blind":100,"big_blind":200,"ante":200,"ante_mode":"bba","duration_seconds":180,"is_break_after":false}
          ],
          "payout_tiers": [
            {"place":1,"percent":40,"prize":3600},
            {"place":2,"percent":25,"prize":2250}
          ],
          "leaderboard": [
            {"rank":1,"name":"Alice","ref":"aaaa1111aaaa1111","bot":false,"chips":7200,"chips_bb":36.0,"table_id":"tbl_1","seat":0,"bounty":750,"bounties_won":250,"you":true},
            {"rank":2,"name":"Maya","ref":"bbbb2222bbbb2222","bot":true,"chips":5100,"chips_bb":25.5,"table_id":"tbl_1","seat":2,"bounty":500,"bounties_won":0,"you":false},
            {"rank":3,"name":"Carlos","ref":"cccc3333cccc3333","bot":true,"chips":3900,"chips_bb":19.5,"table_id":"tbl_2","seat":1,"bounty":625,"bounties_won":125,"you":false}
          ],
          "table_ids": ["tbl_1", "tbl_2"],
          "tables": [
            {"table_id":"tbl_1","name":"Table 1","players":3,"avg_stack":4800,"min_stack":2100,"max_stack":7200,"hand_in_progress":true},
            {"table_id":"tbl_2","name":"Table 2","players":3,"avg_stack":4200,"min_stack":3000,"max_stack":5400,"hand_in_progress":false}
          ],
          "places": [
            {"place":7,"name":"Dave","bot":false,"prize":0,"bounties_won":0,"you":false}
          ],
          "viewer": {
            "registered": true,
            "seated": true,
            "eliminated": false,
            "rank": 1,
            "place": null,
            "chips": 7200,
            "bounty": 750,
            "bounties_won": 250,
            "table_id": "tbl_1",
            "status": "bubble",
            "reentries_used": 0,
            "can_reentry": false,
            "can_addon": true
          },
          "tournament": {
            "status": "running",
            "buy_in": 1000,
            "start_stack": 1500,
            "level_seconds": 180,
            "level": 6,
            "small_blind": 100,
            "big_blind": 200,
            "ante": 200,
            "next": {"small_blind":150,"big_blind":300,"ante":300},
            "next_level_at": 1700000180,
            "started_at": 1700000000,
            "finished_at": null,
            "seats": 6,
            "entrants": 18,
            "left": 6,
            "pool": 9000,
            "payouts": [3600, 2250, 1350, 1080, 720],
            "places": [],
            "host": true,
            "fill": "lifelike",
            "kind": "mtt",
            "field": 18,
            "tables": 2,
            "your_table": "tbl_1",
            "table_ids": ["tbl_1", "tbl_2"]
          }
        }
        """#

    private static let mttListJSON = #"""
        {
          "tournaments": [
            {
              "table_id": "mtt_alpha",
              "name": "Daily 1,000-Chip PKO",
              "seat_count": 6,
              "small_blind": 100,
              "big_blind": 200,
              "min_buy_in": 1500,
              "max_buy_in": 1500,
              "private": false,
              "people": 1,
              "bots": 5,
              "free_seats": 0,
              "bot_seats": 0,
              "holds": 0,
              "waitlist": 0,
              "hand_no": 0,
              "seated": true,
              "hold": null,
              "waitlist_position": null,
              "blocked": false,
              "tournament": {
                "status": "running",
                "buy_in": 1000,
                "start_stack": 1500,
                "level_seconds": 180,
                "level": 6,
                "small_blind": 100,
                "big_blind": 200,
                "ante": 200,
                "next": null,
                "next_level_at": null,
                "started_at": 1700000000,
                "finished_at": null,
                "seats": 6,
                "entrants": 18,
                "left": 6,
                "pool": 9000,
                "payouts": [3600, 2250],
                "places": [],
                "host": true,
                "fill": "lifelike",
                "kind": "mtt",
                "field": 18,
                "tables": 2,
                "your_table": "tbl_1",
                "table_ids": ["tbl_1", "tbl_2"]
              }
            }
          ]
        }
        """#

    private static let scheduledListJSON = #"""
        {
          "scheduled": [
            {
              "id": "sched_daily_pko",
              "name": "Daily 1,000-Chip PKO",
              "recurrence": "daily",
              "next_start_at": 1700000900,
              "starts_in_seconds": 900,
              "seats": 6,
              "field": 18,
              "buy_in": 1000,
              "level_seconds": 180,
              "structure": "turbo",
              "ante_mode": "bba",
              "bots": "lifelike",
              "late_reg_levels": 3,
              "reentry_allowed": true,
              "addon_allowed": false,
              "pko": true,
              "break_every_levels": 4,
              "club_id": null,
              "active_tournament_id": "mtt_open_1",
              "registered_count": 4,
              "registered": false,
              "can_delete": false
            }
          ]
        }
        """#

    @Test func detailModelResolvesMttTableUUIDAndExtractsPkoSeatBounties() async throws {
        let server = FakeServer([
            "GET /api/tournaments": [.init(body: Data(Self.mttListJSON.utf8))],
            "GET /api/tournaments/mtt_alpha": [.init(body: Data(Self.mttDetailJSON.utf8))],
        ])
        let client = APIClient(server: local, transport: server.transport)
        let model = TournamentDetailModel(client: client, tournamentOrTableID: "tbl_1", isMttTable: true)
        await model.load()

        #expect(model.resolvedTournamentID == "mtt_alpha")
        let detail = try #require(model.detail)
        #expect(detail.anteMode == .bba)
        #expect(detail.pko)
        #expect(detail.handForHand)
        #expect(detail.bubble)
        #expect(detail.tables.count == 2)
        #expect(detail.tableIDs == ["tbl_1", "tbl_2"])
        #expect(detail.blindSchedule.count == 3)
        #expect(detail.blindSchedule[1].isBreakAfter)
        #expect(detail.viewer.canAddon)
        #expect(detail.seatBounties(forTable: "tbl_1") == [0: 750, 2: 500])
        #expect(detail.seatBounties(forTable: "tbl_2") == [1: 625])
    }

    @Test func reentryAndAddonEndpointsDecodeAndUpdateModel() async throws {
        let server = FakeServer([
            "POST /api/tournaments/mtt_alpha/reentry": [
                .init(body: Data(#"{"table_id":"tbl_2","seat":4}"#.utf8))
            ],
            "POST /api/tournaments/mtt_alpha/addon": [
                .init(body: Data(#"{"chips":1500,"cost":1000}"#.utf8))
            ],
            "GET /api/tournaments/mtt_alpha": [
                .init(body: Data(Self.mttDetailJSON.utf8)),
                .init(body: Data(Self.mttDetailJSON.utf8)),
            ],
        ])
        let client = APIClient(server: local, transport: server.transport)
        let model = TournamentDetailModel(client: client, tournamentOrTableID: "mtt_alpha")

        let reentryTable = await model.reenter()
        #expect(reentryTable == "tbl_2")

        let addon = await model.addon()
        #expect(addon == TournamentAddonResponse(chips: 1500, cost: 1000))
        #expect(model.notice == "Added 1,500 tournament chips.")
    }

    @Test func scheduledMttLoadsAndOneClickRegisters() async throws {
        let server = FakeServer([
            "GET /api/tournaments/scheduled": [
                .init(body: Data(Self.scheduledListJSON.utf8)),
                .init(body: Data(Self.scheduledListJSON.utf8)),
            ],
            "POST /api/tournaments/mtt_open_1/register": [
                .init(body: Data(#"{"table_id":"mtt_open_1","seat":0,"invite":null}"#.utf8))
            ],
            "GET /api/tournaments/mtt_open_1": [
                .init(status: 404, body: Data(#"{"detail":"gone"}"#.utf8))
            ],
            "GET /api/tournaments": [.init(body: Data(#"{"tournaments":[]}"#.utf8))],
        ])
        let model = TournamentsModel(client: APIClient(server: local, transport: server.transport))
        await model.loadScheduled()
        let item = try #require(model.scheduled.value?.scheduled.first)
        #expect(item.id == "sched_daily_pko")
        #expect(item.pko && item.anteMode == .bba && item.reentryAllowed)
        #expect(item.activeTournamentID == "mtt_open_1")

        _ = await model.registerScheduled(item)
        #expect(server.requests.contains { $0.httpMethod == "POST" && $0.url?.path() == "/api/tournaments/mtt_open_1/register" })
    }

    @Test func mttStartReturnsAssignedTableImmediatelyForAutoSeat() async throws {
        let server = FakeServer([
            "POST /api/tournaments/mtt_alpha/start": [.init(status: 204, body: Data())],
            "GET /api/tournaments/mtt_alpha": [.init(body: Data(Self.mttDetailJSON.utf8))],
            "GET /api/tournaments": [.init(body: Data(Self.mttListJSON.utf8))],
        ])
        let model = TournamentsModel(client: APIClient(server: local, transport: server.transport))
        let summary = try JSONDecoder().decode(TournamentListResponse.self, from: Data(Self.mttListJSON.utf8)).tournaments[0]
        let startedTable = await model.start(summary)
        #expect(startedTable == "tbl_1")
        #expect(model.startedTableID(forWaiting: ["mtt_alpha"]) == "tbl_1")
    }

    @Test func structurePresetsAndPkoValidationSyncCorrectly() throws {
        let config = ConfigResponse(
            protocolVersion: 2,
            bots: [
                BotOption(kind: "heuristic", label: "RiverMind Easy"),
                BotOption(kind: "lifelike", label: "RiverMind Lifelike", seats: [2, 6, 9]),
            ],
            seatCounts: [2, 6, 9],
            stakes: [],
            reactions: [],
            practiceStack: 10000,
            oldestAppBuild: 12)
        let model = TournamentsModel(client: APIClient(server: local))
        model.kind = .mtt
        model.buyIn = 0
        model.pko = true
        model.syncSelections(from: config)
        #expect(!model.pko) // PKO requires buyIn > 0

        model.applyStructure(.hyper, from: config)
        #expect(model.levelSeconds == 90)
        #expect(model.offeredLevelSeconds(from: config) == [90])

        model.applyStructure(.shootout, from: config)
        #expect(model.seats == 2)
        #expect(model.offeredSeats(from: config) == [2])
        #expect(model.offeredFields(from: config).contains(4))

        model.buyIn = 1000
        model.pko = true
        model.anteMode = .bba
        model.lateRegLevels = 3
        model.reentryAllowed = true
        model.addonAllowed = true
        model.bots = nil
        let encoded = try JSONEncoder().encode(
            NewTournamentProRequest(
                seats: model.seats, buyIn: model.buyIn, levelSeconds: model.levelSeconds,
                bots: model.bots, isPrivate: false, kind: .mtt, field: 8,
                structure: .shootout, anteMode: .bba, breakEveryLevels: 4,
                lateRegLevels: 3, reentryAllowed: true, addonAllowed: true, pko: true))
        let obj = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        #expect(obj["structure"] as? String == "shootout")
        #expect(obj["ante_mode"] as? String == "bba")
        #expect(obj["late_reg_levels"] as? Int == 3)
        #expect(obj["reentry_allowed"] as? Bool == true)
        #expect(obj["addon_allowed"] as? Bool == true)
        #expect(obj["pko"] as? Bool == true)
        #expect(obj["bots"] is NSNull)
    }

    @Test func hudWordsAndAutoOpenFinishDeduplicateCleanly() throws {
        #expect(TournamentProWords.hudBlinds(small: 100, big: 200, ante: 200, anteMode: .bba) == "100/200 BBA 200")
        #expect(TournamentProWords.hudBlinds(small: 75, big: 150, ante: 10, anteMode: .classic) == "75/150 a10")
        #expect(TournamentProWords.hudBlinds(small: 10, big: 20, ante: 0, anteMode: .bba) == "10/20")
        #expect(TournamentProWords.rankText(rank: 12, remaining: 27) == "12 / 27")
        #expect(TournamentProWords.rankText(rank: nil, remaining: 27) == nil)
        #expect(TournamentProWords.averageStackText(averageStack: 4500, bigBlind: 200, inBB: false) == "Avg 4,500")
        #expect(TournamentProWords.averageStackText(averageStack: 4500, bigBlind: 200, inBB: true) == "Avg 22.5 BB")
        #expect(TournamentProWords.startsIn(1000 + 75, now: 1000) == "1:15")
        #expect(TournamentProWords.startsIn(1000 + 7500, now: 1000) == "2h 5m")
        #expect(TournamentProWords.startsIn(1000 + 90000, now: 1000) == "1d 1h")
        #expect(TournamentProWords.startsIn(1000, now: 1000) == "Starting now")

        var detail = try JSONDecoder().decode(TournamentDetailResponse.self, from: Data(Self.mttDetailJSON.utf8))
        #expect(TournamentProWords.statusBadge(for: detail) == .handForHand)
        detail.onBreak = true
        #expect(TournamentProWords.statusBadge(for: detail) == .onBreak)
        detail.onBreak = false
        detail.handForHand = false
        #expect(TournamentProWords.statusBadge(for: detail) == .bubble)
        detail.bubble = false
        detail.viewer.status = .itm
        #expect(TournamentProWords.statusBadge(for: detail) == .itm)

        var info = detail.tournament
        #expect(TournamentProWords.shouldAutoOpenFinish(tournamentID: "mtt_alpha", info: info, lastShownKey: nil) == nil)
        info.places = [TournamentPlace(place: 6, name: "Alice", bot: false, prize: 0, you: true)]
        let key1 = TournamentProWords.shouldAutoOpenFinish(tournamentID: "mtt_alpha", info: info, lastShownKey: nil)
        #expect(key1 == "mtt_alpha:place:6")
        // Already shown -> does not re-open.
        #expect(TournamentProWords.shouldAutoOpenFinish(tournamentID: "mtt_alpha", info: info, lastShownKey: key1) == nil)
    }
}
