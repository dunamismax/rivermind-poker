import Foundation
import Testing
@testable import RiverMindKit

@Suite struct DeepAnalyticsTests {
    @Test func buildsStatsFilterQueryItemsAndOmitsDefaults() {
        var filter = StatsFilterQuery()
        #expect(filter.isEmpty)
        #expect(filter.queryItems.isEmpty)

        filter.window = .days7d
        filter.stakes = "50/100"
        filter.size = .hu
        filter.opponents = .humans
        #expect(!filter.isEmpty)

        let map = Dictionary(uniqueKeysWithValues: filter.queryItems.map { ($0.name, $0.value ?? "") })
        #expect(map == [
            "window": "7d",
            "stakes": "50/100",
            "size": "hu",
            "opponents": "humans",
        ])
    }

    @Test func decodesFullP152AnalyticsPayloadAndAllTenLeakMetrics() throws {
        let json = #"""
        {
          "stats": {"hands": 120, "net": 1450, "vpip": 26.5, "pfr": 21.0, "bb_per_100": 12.1, "practice_hands": 14},
          "bb_won": 14.5,
          "three_bet": 9.4,
          "saw_flop": 31.2,
          "wtsd": 28.0,
          "wsd": 55.5,
          "af": 2.35,
          "positions": [
            {"position": "BTN", "hands": 40, "vpip": 42.5, "pfr": 35.0, "net": 900, "bb_per_100": 22.5},
            {"position": "BB", "hands": 40, "vpip": 30.0, "pfr": 12.5, "net": -200, "bb_per_100": -5.0}
          ],
          "hu_positions": [
            {"position": "BTN", "hands": 25, "vpip": 72.0, "pfr": 60.0, "net": 600, "bb_per_100": 24.0},
            {"position": "BB", "hands": 25, "vpip": 48.0, "pfr": 16.0, "net": -100, "bb_per_100": -4.0}
          ],
          "ring_positions": [
            {"position": "CO", "hands": 15, "vpip": 26.7, "pfr": 20.0, "net": 300, "bb_per_100": 20.0},
            {"position": "BTN", "hands": 15, "vpip": 33.3, "pfr": 26.7, "net": 300, "bb_per_100": 20.0}
          ],
          "streets": [
            {"street": "flop", "seen": 38, "bets": 18, "calls": 9, "folds": 8, "af": 2.0, "afq": 51.4},
            {"street": "turn", "seen": 20, "bets": 8, "calls": 4, "folds": 3, "af": 2.0, "afq": 53.3},
            {"street": "river", "seen": 12, "bets": 5, "calls": 2, "folds": 2, "af": 2.5, "afq": 55.6}
          ],
          "biggest_pots": [
            {"hand_id": "9001", "pot": 4200, "net": 2100, "big_blind": 100, "at": 1700000100}
          ],
          "streaks": {"longest_won": 6, "longest_lost": 3, "current": 2},
          "badges": [{"key": "first-hand", "title": "Dealt in", "about": "Play a hand.", "earned": true}],
          "graph": [
            {"hand": 0, "net": 0, "bb": 0, "ev_net": 0, "ev_bb": 0, "showdown_net": 0, "showdown_bb": 0, "non_showdown_net": 0, "non_showdown_bb": 0},
            {"hand": 60, "net": 500, "bb": 5.0, "ev_net": 620.5, "ev_bb": 6.2, "showdown_net": 800, "showdown_bb": 8.0, "non_showdown_net": -300, "non_showdown_bb": -3.0},
            {"hand": 120, "net": 1450, "bb": 14.5, "ev_net": 1310.4, "ev_bb": 13.1, "showdown_net": 1600, "showdown_bb": 16.0, "non_showdown_net": -150, "non_showdown_bb": -1.5}
          ],
          "all_in_ev_net": 1310.4,
          "all_in_ev_bb": 13.1,
          "all_in_ev_bb_per_100": 10.9,
          "showdown_net": 1600,
          "showdown_bb": 16.0,
          "non_showdown_net": -150,
          "non_showdown_bb": -1.5,
          "cbet": 64.5,
          "fold_to_cbet": 42.1,
          "fold_to_three_bet": 51.0,
          "four_bet": 14.3,
          "steal": 38.2,
          "fold_to_steal": 61.5,
          "wwsf": 47.4,
          "limp": 4.2,
          "check_raise": 11.8,
          "afq": 52.5
        }
        """#
        let decoded = try JSONDecoder().decode(DeepAnalyticsResponse.self, from: Data(json.utf8))
        #expect(decoded.allInEvNet == 1310.4)
        #expect(decoded.allInEvBB == 13.1)
        #expect(decoded.allInEvBBPer100 == 10.9)
        #expect(decoded.showdownNet == 1600)
        #expect(decoded.nonShowdownNet == -150)
        #expect(decoded.huPositions.count == 2)
        #expect(decoded.ringPositions.count == 2)
        #expect(decoded.graph.count == 3)
        #expect(decoded.graph[1].evNet == 620.5)
        #expect(decoded.graph[1].showdownBB == 8.0)
        #expect(decoded.graph[1].nonShowdownBB == -3.0)
        #expect(decoded.streets[0].afq == 51.4)

        let leaks = DeepAnalyticsWords.leakLines(decoded)
        #expect(leaks.count == 10)
        let byKey = Dictionary(uniqueKeysWithValues: leaks.map { ($0.key, $0.value) })
        #expect(byKey["cbet"] == "64.5%")
        #expect(byKey["fold_to_cbet"] == "42.1%")
        #expect(byKey["fold_to_three_bet"] == "51.0%")
        #expect(byKey["four_bet"] == "14.3%")
        #expect(byKey["steal"] == "38.2%")
        #expect(byKey["fold_to_steal"] == "61.5%")
        #expect(byKey["wwsf"] == "47.4%")
        #expect(byKey["limp"] == "4.2%")
        #expect(byKey["check_raise"] == "11.8%")
        #expect(byKey["afq"] == "52.5%")

        // Interactive crosshair nearest-point lookup & series accessors
        let near = try #require(DeepAnalyticsWords.nearestPoint(in: decoded.graph, to: 48))
        #expect(near.hand == 60)
        #expect(GraphSeries.ev.value(of: near, inBigBlinds: true) == 6.2)
        #expect(GraphSeries.showdown.value(of: near, inBigBlinds: false) == 800)
        #expect(GraphSeries.nonShowdown.value(of: near, inBigBlinds: false) == -300)

        // HU vs ring split
        #expect(DeepAnalyticsWords.positions(of: decoded, split: .hu).count == 2)
        #expect(DeepAnalyticsWords.positions(of: decoded, split: .ring).first?.position == .co)

        // Practice line
        #expect(StatsWords.practiceLine(decoded.stats) == "14 practice hands not counted.")
    }

    @Test func decodesLegacyP113PayloadWithoutP152Fields() throws {
        let legacy = #"""
        {
          "stats": {"hands": 5, "net": 200, "vpip": 40.0, "pfr": 20.0, "bb_per_100": 40.0, "practice_hands": 0},
          "bb_won": 2.0,
          "three_bet": null,
          "saw_flop": 40.0,
          "wtsd": 50.0,
          "wsd": 100.0,
          "af": 1.5,
          "positions": [],
          "streets": [{"street": "flop", "seen": 2, "bets": 3, "calls": 2, "af": 1.5}],
          "biggest_pots": [],
          "streaks": {"longest_won": 2, "longest_lost": 1, "current": 1},
          "badges": [],
          "graph": [{"hand": 0, "net": 0, "bb": 0}, {"hand": 5, "net": 200, "bb": 2.0}]
        }
        """#
        let decoded = try JSONDecoder().decode(DeepAnalyticsResponse.self, from: Data(legacy.utf8))
        #expect(decoded.allInEvNet == 200)
        #expect(decoded.allInEvBB == 2.0)
        #expect(decoded.cbet == nil)
        #expect(decoded.huPositions.isEmpty)
        #expect(decoded.graph[1].evNet == 200)
    }

    @Test func sendsFilterQueryParamsToStatsAndAnalyticsEndpoints() async throws {
        let statsBody = #"{"hands":10,"net":500,"vpip":30,"pfr":20,"bb_per_100":50,"practice_hands":0}"#
        let analyticsBody = #"""
        {"stats":{"hands":10,"net":500,"vpip":30,"pfr":20,"bb_per_100":50,"practice_hands":0},
         "bb_won":5.0,"three_bet":null,"saw_flop":null,"wtsd":null,"wsd":null,"af":null,
         "positions":[],"streets":[],"biggest_pots":[],
         "streaks":{"longest_won":0,"longest_lost":0,"current":0},"badges":[],"graph":[]}
        """#
        let server = FakeServer([
            "GET /api/stats": [.init(body: Data(statsBody.utf8))],
            "GET /api/analytics": [.init(body: Data(analyticsBody.utf8))],
        ])
        let client = APIClient(server: local, transport: server.transport)
        let filter = StatsFilterQuery(window: .days30d, stakes: "25/50", size: .sixMax, opponents: .bots)

        _ = try await client.stats(filter: filter)
        _ = try await client.deepAnalytics(filter: filter)

        #expect(server.requests.count == 2)
        for req in server.requests {
            let url = try #require(req.url)
            let items = Dictionary(
                uniqueKeysWithValues: (URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? [])
                    .map { ($0.name, $0.value ?? "") })
            #expect(items["window"] == "30d")
            #expect(items["stakes"] == "25/50")
            #expect(items["size"] == "6max")
            #expect(items["opponents"] == "bots")
        }
    }

    @Test func formatsTournamentFinishRows() {
        let win = TournamentResultItem(
            tableID: "t1", place: 1, entrants: 6, buyIn: 1000, prize: 3900, at: 1_700_000_000)
        #expect(DeepAnalyticsWords.tournamentFinishTitle(win) == "1st of 6 · 1,000 chips")
        #expect(DeepAnalyticsWords.tournamentFinishSubtitle(win, timeZone: TimeZone(secondsFromGMT: 0)!).contains("Won 3,900 chips"))

        let bubble = TournamentResultItem(
            tableID: "t2", place: 4, entrants: 6, buyIn: 0, prize: 0, at: 1_700_000_000)
        #expect(DeepAnalyticsWords.tournamentFinishTitle(bubble) == "4th of 6 · Free")
        #expect(!DeepAnalyticsWords.tournamentFinishSubtitle(bubble, timeZone: TimeZone(secondsFromGMT: 0)!).contains("Won"))
    }
}

/// Live server integration test for P15.2 `/api/stats` & `/api/analytics` query filters & decoding.
@Suite(.enabled(if: Server.from(environment: ProcessInfo.processInfo.environment) != nil))
@MainActor
struct DeepAnalyticsLocalServerTests {
    let server = Server.from(environment: ProcessInfo.processInfo.environment)!

    @Test func decodesLiveDeepAnalyticsAndStatsWithFilters() async throws {
        let client = APIClient(server: server)
        _ = try await client.startSession()

        let all = try await client.deepAnalytics()
        #expect(all.huPositions.count == 2)
        #expect(all.ringPositions.count == 6)
        #expect(all.streets.count == 3)
        #expect(all.graph.count >= 1)

        let filtered = try await client.deepAnalytics(
            filter: StatsFilterQuery(window: .days7d, stakes: "50/100", size: .hu, opponents: .bots))
        #expect(filtered.stats.hands == 0)
        #expect(filtered.allInEvNet == 0)

        let statsFiltered = try await client.stats(
            filter: StatsFilterQuery(window: .day24h, size: .sixMax, opponents: .humans))
        #expect(statsFiltered.hands == 0)
    }
}
