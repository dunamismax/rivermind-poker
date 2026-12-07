import Foundation
import Testing
@testable import RiverMindKit

@Suite struct HandStudioTests {
    @Test func buildsAllQueryFiltersAndCountsActiveOnes() {
        var filters = HandStudioFilters()
        #expect(filters.isEmpty && filters.activeCount == 0)
        #expect(filters.queryItems().isEmpty)

        filters.kind = .cash
        filters.stakes = "50/100"
        filters.seats = 6
        filters.result = .big
        filters.showdown = true
        filters.position = .btn
        filters.opponent = "RiverMind"
        filters.from = Date(timeIntervalSince1970: 1_700_000_000)
        filters.to = Date(timeIntervalSince1970: 1_700_086_400)
        filters.bookmarked = true
        filters.tag = "Bluff"

        #expect(!filters.isEmpty)
        #expect(filters.activeCount == 11)

        let items = Dictionary(
            uniqueKeysWithValues: filters.queryItems(limit: 25, before: "42", format: .pokerstars)
                .map { ($0.name, $0.value ?? "") })
        #expect(items["format"] == "pokerstars")
        #expect(items["limit"] == "25")
        #expect(items["before"] == "42")
        #expect(items["kind"] == "cash")
        #expect(items["stakes"] == "50/100")
        #expect(items["seats"] == "6")
        #expect(items["result"] == "big")
        #expect(items["showdown"] == "true")
        #expect(items["position"] == "BTN")
        #expect(items["opponent"] == "RiverMind")
        #expect(items["from"] == "1700000000")
        #expect(items["to"] == "1700086400")
        #expect(items["bookmarked"] == "true")
        #expect(items["tag"] == "Bluff")
    }

    @Test func togglesBookmarkTagsCaseInsensitivelyWithinLimits() {
        var tags: [String] = []
        tags = HandStudio.toggleTag(tags, "Review")
        #expect(tags == ["Review"])
        tags = HandStudio.toggleTag(tags, "  review  ")
        #expect(tags.isEmpty)
        tags = HandStudio.toggleTag(tags, "")
        #expect(tags.isEmpty)
        tags = HandStudio.toggleTag(tags, String(repeating: "x", count: 33))
        #expect(tags.isEmpty)
        for i in 1...12 {
            tags = HandStudio.toggleTag(tags, "Tag\(i)")
        }
        #expect(tags.count == HandStudio.maxTags)
    }

    @Test func decodesStudioSummaryAndDetailWithOptionalBookmarkAndTournament() throws {
        let summaryJSON = """
        {
          "hand_id": "99",
          "table_id": "t1",
          "table_name": "Night SNG",
          "hand_no": 4,
          "at": 1795877100,
          "seat": 0,
          "seat_count": 6,
          "small_blind": 50,
          "big_blind": 100,
          "cards": [{"rank": 14, "suit": "s"}, {"rank": 13, "suit": "s"}],
          "board": [],
          "pot": 450,
          "net": 250,
          "showdown": false,
          "practice": false,
          "tournament": true,
          "bookmark": {"tags": ["Review", "3-Bet Pot"], "note": "Check turn sizing"}
        }
        """
        let item = try JSONDecoder().decode(HandStudioSummary.self, from: Data(summaryJSON.utf8))
        #expect(item.handID == "99")
        #expect(item.tournament)
        #expect(item.bookmark == HandBookmark(tags: ["Review", "3-Bet Pot"], note: "Check turn sizing"))
    }

    @Test func computesStartingStacksSprStreetJumpsNextDecisionAndCoachOverview() throws {
        let detail = try #require(DisplayFixture.shared.replays.first { !$0.detail.hand.board.isEmpty }?.detail)
        let steps = Replay.steps(detail)
        let stacks = HandStudio.parseStartingStacks(detail)
        #expect(stacks.count == detail.seats.count)
        for seat in detail.seats {
            let start = try #require(stacks[seat.seat])
            #expect(start > 0)
        }

        // First step (posts) has live stack = start - posted blind and positive SPR.
        if let first = steps.first {
            for seat in first.seats {
                let live = try #require(HandStudio.liveSeatStack(step: first, seat: seat.seat, startingStacks: stacks))
                #expect(live == max(0, (stacks[seat.seat] ?? 0) - seat.total))
            }
            if first.pot > 0 {
                let spr = try #require(HandStudio.stepSpr(step: first, startingStacks: stacks))
                #expect(spr.pot == first.pot)
                #expect(spr.ratio >= 0)
            }
        }
        // Result step has nil SPR.
        if let last = steps.last, last.kind == .result {
            #expect(HandStudio.stepSpr(step: last, startingStacks: stacks) == nil)
            #expect(HandStudio.activeJumpStage(last) == nil)
        }

        // Street jumps always have Pre at 0 and non-nil flop since board is non-empty.
        let jumps = HandStudio.streetJumpTargets(steps)
        #expect(jumps.map(\.id) == [.pre, .flop, .turn, .river, .showdown])
        #expect(jumps[0].stepIndex == 0)
        #expect(jumps[1].stepIndex != nil)
        if let flopIdx = jumps[1].stepIndex {
            #expect(HandStudio.activeJumpStage(steps[flopIdx]) == .flop)
        }

        // Next decision wraps from the last step to the first hero decision.
        let viewer = detail.seats.first(where: { $0.you })?.seat
        let decisions = HandStudio.heroDecisionSteps(steps, viewerSeat: viewer)
        if let firstDecision = decisions.first {
            #expect(HandStudio.nextDecisionStep(steps, currentIndex: steps.count - 1, viewerSeat: viewer) == firstDecision)
        }

        // Coach overview maps action_index -> replay step index cleanly.
        let byAction = HandStudio.stepIndexByAction(steps)
        if let firstActionIdx = byAction.keys.min(), let expectedStep = byAction[firstActionIdx] {
            let advice = CoachAdvice(
                actionIndex: firstActionIdx,
                street: .preFlop,
                position: "BTN",
                effectiveBB: 100,
                pot: 150,
                toCall: 50,
                handLabel: "Top pair",
                principles: [],
                verdict: CoachVerdict(
                    action: .call, amount: nil, label: "Call", rating: .solid,
                    summary: "Good", chosenProbability: 0.6)
            )
            let overview = HandStudio.coachOverviewItems(steps, decisions: [advice])
            #expect(overview.count == 1)
            #expect(overview[0].stepIndex == expectedStep)
            #expect(overview[0].ratingLabel == "Solid")
            #expect(overview[0].streetLabel == "Pre")
        }
    }
}

/// Live server integration tests for P15.1 Hand Studio filters, bookmarks and personal exports.
@Suite(.enabled(if: Server.from(environment: ProcessInfo.processInfo.environment) != nil))
@MainActor
struct HandStudioLocalServerTests {
    let server = Server.from(environment: ProcessInfo.processInfo.environment)!

    @Test func filtersBookmarksAndExportsAPlayedHand() async throws {
        let client = APIClient(server: server)
        _ = try await client.startSession()

        // Play one quick practice hand to completion.
        let started = try await client.practice()
        let connection = TableConnection(client: client)
        connection.follow(started.tableID)
        let deadline = Date().addingTimeInterval(60)
        while Date() < deadline {
            if let view = connection.view, let hand = view.hand,
               hand.result != nil || hand.handNo > 1,
               TableWords.dealtIn(view) || hand.handNo > 1
            {
                break
            }
            if let legal = connection.view?.you.legal, !connection.pending {
                _ = connection.act(legal.canCheck ? .check : .call)
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        connection.leave()

        let model = HandsModel(client: client)
        await model.applyFilters(HandStudioFilters(kind: .practice))
        let first = try #require(model.items.first)
        #expect(first.practice)

        // Save a private bookmark with tags & study note.
        let saved = try await model.saveBookmark(
            handID: first.handID,
            tags: ["Review", "Bluff"],
            note: "Check river value threshold"
        )
        #expect(saved.tags == ["Review", "Bluff"])
        #expect(saved.note == "Check river value threshold")
        #expect(model.items.first(where: { $0.handID == first.handID })?.bookmark == saved)

        // Filter by bookmarked + tag.
        await model.applyFilters(HandStudioFilters(bookmarked: true, tag: "Review"))
        #expect(model.items.contains { $0.handID == first.handID })

        // Open detail and verify bookmark persists.
        await model.show(first.handID)
        #expect(model.open?.hand.handID == first.handID)
        #expect(model.openBookmark == saved)

        // Personal exports in all three formats (PokerStars, PHH, JSON).
        for format in HandExportFormat.allCases {
            let exported = try await model.exportHand(first.handID, format: format)
            #expect(!exported.content.isEmpty)
            #expect(exported.filename.hasSuffix(".\(format.fileExtension(single: true))"))
        }

        // Delete bookmark and verify filtered bookmarked query is empty.
        try await model.deleteBookmark(handID: first.handID)
        #expect(model.openBookmark == nil)
        await model.applyFilters(HandStudioFilters(bookmarked: true))
        #expect(!model.items.contains { $0.handID == first.handID })
    }
}
