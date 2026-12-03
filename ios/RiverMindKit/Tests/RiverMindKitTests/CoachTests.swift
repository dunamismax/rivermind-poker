import Foundation
import Testing
@testable import RiverMindKit

@MainActor
struct CoachTests {
    @Test func sessionStatsTrackLocalAccuracy() {
        var stats = CoachSessionStats.empty
        #expect(stats.accuracyPct == nil)
        stats = stats.recording(.solid)
        #expect(stats.total == 1)
        #expect(stats.accuracyPct == 100)
        stats = stats.recording(.mixed)
        #expect(stats.accuracyPct == 100)
        stats = stats.recording(.unusual)
        #expect(stats.total == 3)
        #expect(stats.accuracyPct == 67)
    }

    @Test func coachEndpointsEncodeAndDecodeCleanly() async throws {
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            let response = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            if url.path == "/api/practice/coach" {
                let body = """
                {
                  "action_index": null,
                  "street": "river",
                  "position": "Big Blind",
                  "effective_bb": 100,
                  "pot": 500,
                  "to_call": 350,
                  "pot_odds_pct": 41.2,
                  "equity_pct": 68.5,
                  "hand_label": "a pair of kings",
                  "principles": ["Pot odds: calling 350 to win 850 needs 41.2% equity."],
                  "bot": {
                    "bot": "hard",
                    "label": "RiverMind Hard",
                    "champion": "hu-m1-s0-1024m",
                    "report": "docs/evaluations/hu-m1-s0-1024m-served.md",
                    "trained_depths": [50, 100],
                    "depth_used": 100,
                    "approximate": false,
                    "notes": [],
                    "actions": [
                      {"action": "fold", "amount": null, "label": "Fold", "probability": 0.25},
                      {"action": "call", "amount": null, "label": "Call 350", "probability": 0.75}
                    ]
                  }
                }
                """
                return (Data(body.utf8), response)
            }
            if url.path == "/api/hands/42/coach" {
                let body = """
                {"hand_id": "42", "can_replay_from_here": true, "decisions": []}
                """
                return (Data(body.utf8), response)
            }
            if url.path == "/api/practice/setup" {
                let body = """
                {
                  "table_id": "t_drill",
                  "seat": 0,
                  "created": true,
                  "bot": "hard",
                  "stack": 10000,
                  "setup": {"kind": "drill", "label": "River bluff-catching", "drill": "river_bluff_catch"}
                }
                """
                return (Data(body.utf8), response)
            }
            throw APIError.status(404, detail: "unexpected path \(url.path)")
        }

        let advice = try await client.practiceCoach(table: "t_1")
        #expect(advice.street == Street.river)
        #expect(advice.potOddsPct == 41.2)
        #expect(advice.bot?.actions.count == 2)

        let handCoach = try await client.handCoach("42")
        #expect(handCoach.handID == "42")
        #expect(handCoach.canReplayFromHere == true)

        let setup = try await client.practiceSetup(
            PracticeSetupRequest(kind: .drill, drill: .riverBluffCatch))
        #expect(setup.tableID == "t_drill")
        #expect(setup.setup?.drill == DrillKind.riverBluffCatch)
    }
}
