import Foundation
import Testing

@testable import RiverMindKit

/// Unit tests for P15.3 `feltprep-engine` exact postflop solver coaching, 13×13 range matrix,
/// 10 strategy drill packs + SM-2 progress, 2/6/9-seat & 20–200 BB practice/setup, Automated
/// Leak Finder, and ephemeral PokerStars/PHH hand import (Q-18).
@MainActor
struct CoachP153Tests {
    @Test func decodesDeepCoachAdviceWithFeltprepSolverAndRangeMatrix() async throws {
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let solverBody = """
        {
          "action_index": 3,
          "street": "flop",
          "position": "Button (SB)",
          "effective_bb": 100,
          "pot": 600,
          "to_call": 0,
          "pot_odds_pct": null,
          "equity_pct": 64.2,
          "hand_label": "top pair",
          "principles": ["In position on a dry board, small continuation bets deny equity."],
          "verdict": {
            "action": "bet",
            "amount": 200,
            "label": "Bet 200",
            "rating": "solid",
            "summary": "Solver top line (78% frequency, 0.00 BB EV loss).",
            "ev_loss_bb": 0.0,
            "ev_loss_pct_of_pot": 0.0,
            "solver_grade": "best"
          },
          "bot": {
            "bot": "hard",
            "label": "RiverMind Hard",
            "champion": "hu-m2-s0-3500m",
            "report": "docs/evaluations/hu-m2-s0-3500m-served.md",
            "trained_depths": [50, 100, 200],
            "depth_used": 100,
            "approximate": false,
            "notes": ["Live heads-up flop search ran."],
            "actions": [
              {"action": "check", "amount": null, "label": "Check", "probability": 0.22},
              {"action": "bet", "amount": 200, "label": "Bet 200", "probability": 0.78}
            ],
            "searched": true,
            "search_action": "Bet 200",
            "search_seconds": 0.412
          },
          "solver": {
            "engine": "feltprep-engine",
            "street": "flop",
            "board": ["Ks", "7d", "2c"],
            "line": "check",
            "line_matched": true,
            "acting_position": "ip",
            "pot": 600,
            "effective_stack": 9700,
            "big_blind": 100,
            "oop_range": "22+,A2s+",
            "ip_range": "22+,A2s+,KQo",
            "iterations": 80,
            "exploitability_pct_of_pot": 0.6,
            "reached_target": true,
            "timed_out": false,
            "elapsed_ms": 145,
            "range_equity": 56.4,
            "opponent_range_equity": 43.6,
            "range_ev_chips": 348.5,
            "range_ev_bb": 3.49,
            "range_eqr": 1.03,
            "actions": [
              {
                "index": 0, "label": "Check", "text": "Check", "short_code": "x",
                "amount_to": null, "percent_of_pot": null,
                "range_frequency": 0.25, "hero_frequency": 0.22,
                "hero_ev_chips": 412.0, "hero_ev_bb": 4.12,
                "hero_ev_loss_bb": 0.31, "hero_ev_loss_pct_of_pot": 5.2, "grade": "inaccuracy"
              },
              {
                "index": 1, "label": "Bet 33%", "text": "Bet 200", "short_code": "b33",
                "amount_to": 200, "percent_of_pot": 33,
                "range_frequency": 0.75, "hero_frequency": 0.78,
                "hero_ev_chips": 443.0, "hero_ev_bb": 4.43,
                "hero_ev_loss_bb": 0.0, "hero_ev_loss_pct_of_pot": 0.0, "grade": "best"
              }
            ],
            "hero": {
              "cards": "KhQd",
              "hand_class": "KQo",
              "reach": 1.0,
              "equity": 0.742,
              "eqr": 1.05,
              "ev_chips": 443.0,
              "ev_bb": 4.43,
              "best_ev_chips": 443.0,
              "best_ev_bb": 4.43,
              "best_action_index": 1,
              "made_hand": "Top Pair",
              "draws": [],
              "chosen_action": {
                "action_index": 1, "label": "Bet 33%", "short_code": "b33",
                "frequency": 0.78, "ev_chips": 443.0, "ev_bb": 4.43,
                "ev_loss_bb": 0.0, "ev_loss_pct_of_pot": 0.0, "grade": "best"
              }
            },
            "range_matrix": [
              {"row": 0, "col": 0, "label": "AA", "combo_count": 6, "reach": 1.0, "action_freqs": [0.15, 0.85], "ev_chips": 510.0, "ev_bb": 5.10, "equity": 0.86},
              {"row": 2, "col": 1, "label": "KQo", "combo_count": 9, "reach": 0.9, "action_freqs": [0.22, 0.78], "ev_chips": 443.0, "ev_bb": 4.43, "equity": 0.74}
            ],
            "caveats": [
              "Computed by feltprep-engine (MIT) as a bounded heads-up subgame equilibrium."
            ]
          },
          "solver_note": null
        }
        """

        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            if url.path == "/api/practice/coach" {
                return (Data(solverBody.utf8), http)
            }
            if url.path == "/api/hands/h_99/coach" && request.httpMethod == "POST" {
                let resp = #"{"hand_id":"h_99","can_replay_from_here":true,"decisions":[\#(solverBody)]}"#
                return (Data(resp.utf8), http)
            }
            throw APIError.status(404, detail: "unexpected \(url.path)")
        }

        let advice = try await client.practiceCoachDeep(table: "t_1", actionIndex: 3, solve: true)
        #expect(advice.verdict?.evLossBB == 0.0)
        #expect(advice.verdict?.solverGrade == "best")
        #expect(advice.bot?.searched == true)
        #expect(advice.bot?.searchAction == "Bet 200")
        let solver = try #require(advice.solver)
        #expect(solver.engine == "feltprep-engine")
        #expect(solver.rangeEquity == 56.4)
        #expect(solver.actions.count == 2)
        #expect(solver.hero?.handClass == "KQo")
        #expect(solver.cell(row: 2, col: 1)?.dominantActionIndex == 1)
        #expect(solver.caveats.count == 1)

        let handSolved = try await client.handCoachSolve("h_99", actionIndex: 3, solve: true)
        #expect(handSolved.handID == "h_99")
        #expect(handSolved.decisions.first?.solver?.iterations == 80)
    }

    @Test func tenDrillPacksAndSM2ProgressRoundTrip() async throws {
        #expect(StrategyDrillCatalog.all.count == 10)
        let ids = Set(StrategyDrillCatalog.all.map(\.id))
        for expected in ["preflop_open", "facing_3bet", "short_stack", "river_bluff_catch",
                         "cbet_ip", "facing_cbet", "bb_defense", "turn_barrel", "squeeze_spot", "icm_short_stack"]
        {
            #expect(ids.contains(expected))
        }
        let squeeze = try #require(StrategyDrillCatalog.all.first { $0.id == "squeeze_spot" })
        #expect(StrategyDrillCatalog.resolvedSeats(for: squeeze, preferred: 2) == 6)
        #expect(StrategyDrillCatalog.resolvedSeats(for: squeeze, preferred: 9) == 9)

        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let recordedBody = """
        {
          "recorded": {
            "drill_id": "cbet_ip", "attempts": 5, "solid_count": 5, "mixed_count": 0, "unusual_count": 0,
            "streak": 5, "best_streak": 5, "mastery_score": 86.2, "ease_factor": 2.6,
            "interval_days": 3, "next_review_at": 1800000000, "last_practiced_at": 1799740800, "due": false
          },
          "drills": [
            {
              "id": "cbet_ip", "title": "Flop C-bet in position",
              "summary": "Raise IP and face BB check.", "focus": "Board texture.",
              "default_seats": 2, "supported_seats": [2, 6], "default_stack_bb": 100,
              "progress": {
                "drill_id": "cbet_ip", "attempts": 5, "solid_count": 5, "mixed_count": 0, "unusual_count": 0,
                "streak": 5, "best_streak": 5, "mastery_score": 86.2, "ease_factor": 2.6,
                "interval_days": 3, "next_review_at": 1800000000, "last_practiced_at": 1799740800, "due": false
              }
            }
          ],
          "summary": {"total_attempts": 5, "mastered_count": 1, "due_count": 9, "average_mastery": 8.6}
        }
        """

        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            if url.path == "/api/drills/progress" && request.httpMethod == "POST" {
                let raw = String(decoding: request.httpBody ?? Data(), as: UTF8.self)
                #expect(raw.contains(#""drill_id":"cbet_ip""#))
                #expect(raw.contains(#""rating":"solid""#))
                return (Data(recordedBody.utf8), http)
            }
            if url.path == "/api/practice" && request.httpMethod == "POST" {
                let raw = String(decoding: request.httpBody ?? Data(), as: UTF8.self)
                #expect(raw.contains(#""seats":6"#))
                #expect(raw.contains(#""stack_bb":200"#))
                let resp = #"{"table_id":"t_p6","seat":0,"created":true,"bot":"hard","stack":20000}"#
                return (Data(resp.utf8), http)
            }
            if url.path == "/api/practice/setup" && request.httpMethod == "POST" {
                let raw = String(decoding: request.httpBody ?? Data(), as: UTF8.self)
                #expect(raw.contains(#""drill":"icm_short_stack""#))
                #expect(raw.contains(#""seats":6"#))
                let resp = #"{"table_id":"t_d6","seat":0,"created":true,"bot":"hard","stack":1200}"#
                return (Data(resp.utf8), http)
            }
            throw APIError.status(404, detail: "unexpected \(url.path)")
        }

        let updated = try await client.recordDrillProgress(drillID: "cbet_ip", rating: .solid, evLossBB: 0.0)
        #expect(updated.recorded.isMastered)
        #expect(updated.summary.masteredCount == 1)

        let p = try await client.practiceExtended(PracticeExtendedRequest(bot: "hard", seats: 6, stackBB: 200))
        #expect(p.tableID == "t_p6")
        let s = try await client.practiceSetupExtended(
            PracticeSetupExtendedRequest(kind: .drill, drill: "icm_short_stack", seats: 6, stackBB: 20))
        #expect(s.tableID == "t_d6")
    }

    @Test func leakFinderDecodesAndFormatsTopLeaks() async throws {
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let body = """
        {
          "hands_analyzed": 85,
          "min_sample_hands": 20,
          "sufficient_sample": true,
          "leaks": [
            {
              "id": "fold_to_3bet_high",
              "metric": "fold_to_three_bet",
              "title": "Over-folding against 3-bets",
              "severity": "high",
              "observed": 74.5,
              "baseline_min": 42,
              "baseline_max": 58,
              "unit": "%",
              "explanation": "You fold to 74.5% of 3-bets (baseline 42–58%).",
              "recommended_drills": ["facing_3bet"]
            }
          ]
        }
        """

        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            #expect(url.path == "/api/analytics/leaks")
            #expect(url.query?.contains("window=7d") == true)
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            return (Data(body.utf8), http)
        }

        let res = try await client.analyticsLeaks(filter: StatsFilterQuery(window: .days7d))
        #expect(res.sufficientSample)
        #expect(res.handsAnalyzed == 85)
        let first = try #require(res.leaks.first)
        #expect(first.severity == .high)
        #expect(first.observedFormatted == "74.5%")
        #expect(first.baselineFormatted == "42–58%")
        #expect(first.recommendedDrills == ["facing_3bet"])
    }

    @Test func ephemeralImportDecodesAndBuildsReplayableSyntheticHandDetail() async throws {
        let server = try #require(Server(origin: "http://127.0.0.1:4320"))
        let body = """
        {
          "ephemeral": true,
          "notice": "Imported hand is parsed in memory only (Q-18).",
          "parsed": {
            "format": "pokerstars",
            "hand_id": "249100001",
            "table_name": "Study Table",
            "is_tournament": false,
            "unit_kind": "chips",
            "currency": null,
            "small_blind": 50,
            "big_blind": 100,
            "ante": 0,
            "player_count": 2,
            "hero_name": "Hero",
            "hero_cards": "Ah Kd",
            "pot_type": "single_raised",
            "board": ["As", "7c", "2d"],
            "seats": [
              {"seat_number": 1, "name": "Hero", "position": "BTN", "starting_stack": 10000, "hole_cards": "Ah Kd", "is_hero": true},
              {"seat_number": 2, "name": "Villain", "position": "BB", "starting_stack": 10000, "hole_cards": null, "is_hero": false}
            ],
            "actions": [
              {"street": "preflop", "player": "Hero", "kind": "post_sb", "amount": 50, "all_in": false},
              {"street": "preflop", "player": "Villain", "kind": "post_bb", "amount": 100, "all_in": false},
              {"street": "preflop", "player": "Hero", "kind": "raise", "amount": 250, "all_in": false},
              {"street": "preflop", "player": "Villain", "kind": "call", "amount": 150, "all_in": false},
              {"street": "flop", "player": "Villain", "kind": "check", "amount": null, "all_in": false},
              {"street": "flop", "player": "Hero", "kind": "bet", "amount": 200, "all_in": false}
            ],
            "spots": [
              {
                "street": "flop",
                "board": "As 7c 2d",
                "board_cards": ["As", "7c", "2d"],
                "active_players": 2,
                "solvable_heads_up": true,
                "unsolvable_reason": null,
                "oop_position": "BB",
                "ip_position": "BTN",
                "oop_player": "Villain",
                "ip_player": "Hero",
                "starting_pot_raw": 500,
                "effective_stack_raw": 9750,
                "starting_pot_bb": 5.0,
                "effective_stack_bb": 97.5,
                "pot_type": "single_raised",
                "preflop_aggressor": "ip",
                "suggested_ranges": {"oop_range": "22+,A2s+", "ip_range": "22+,A2s+,AKo"},
                "street_summary": "Flop As 7c 2d · 2 players · Pot 5 BB"
              }
            ],
            "warnings": []
          },
          "spots": [
            {
              "street": "flop",
              "board": "As 7c 2d",
              "board_cards": ["As", "7c", "2d"],
              "active_players": 2,
              "solvable_heads_up": true,
              "unsolvable_reason": null,
              "oop_position": "BB",
              "ip_position": "BTN",
              "oop_player": "Villain",
              "ip_player": "Hero",
              "starting_pot_raw": 500,
              "effective_stack_raw": 9750,
              "starting_pot_bb": 5.0,
              "effective_stack_bb": 97.5,
              "pot_type": "single_raised",
              "preflop_aggressor": "ip",
              "suggested_ranges": {"oop_range": "22+,A2s+", "ip_range": "22+,A2s+,AKo"},
              "street_summary": "Flop As 7c 2d · 2 players · Pot 5 BB"
            }
          ],
          "solved_spot_index": null,
          "solved_spot": null,
          "caveats": ["Computed by feltprep-engine (MIT)."]
        }
        """

        let client = APIClient(server: server, session: MemorySessionStore()) { request in
            let url = try #require(request.url)
            #expect(url.path == "/api/practice/import-hand")
            let http = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: nil,
                headerFields: ["Content-Type": "application/json"])!
            return (Data(body.utf8), http)
        }

        let imported = try await client.importPracticeHand(text: "PokerStars Hand #249100001")
        #expect(imported.ephemeral)
        #expect(imported.spots.count == 1)
        let detail = try #require(CoachSolverWords.syntheticHandDetail(from: imported.parsed, rawText: "raw"))
        #expect(detail.seats.count == 2)
        #expect(detail.hand.board.count == 3)
        #expect(detail.hand.cards.count == 2)
        let steps = Replay.steps(detail)
        #expect(steps.count >= 5)
    }
}
