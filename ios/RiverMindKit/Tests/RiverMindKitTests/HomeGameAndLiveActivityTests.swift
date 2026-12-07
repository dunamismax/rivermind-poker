import Foundation
import Testing
@testable import RiverMindKit

private let homeGameConfigJSON = """
    {"protocol":2,"seat_counts":[2,3,4,5,6,7,8,9],
     "stakes":[{"small_blind":1,"big_blind":2},{"small_blind":50,"big_blind":100},{"small_blind":500,"big_blind":1000}],
     "reactions":[],"practice_stack":10000,"oldest_app_build":1,
     "bots":[{"kind":"heuristic","label":"RiverMind Easy"},
             {"kind":"medium","label":"RiverMind Medium"},
             {"kind":"hard","label":"RiverMind Hard","seats":[2,3,4,5,6]},
             {"kind":"lifelike","label":"RiverMind Lifelike"}]}
    """

private func homeGameConfig() throws -> ConfigResponse {
    try JSONDecoder().decode(ConfigResponse.self, from: Data(homeGameConfigJSON.utf8))
}

private func makeView(
    isPrivate: Bool = false,
    practice: Bool? = nil,
    tournament: TournamentInfo? = nil,
    seated: Bool = true,
    sittingOut: Bool = false,
    sittingOutNext: Bool = false,
    sitOutNextBB: Bool? = nil,
    minBuyInForYou: Int? = nil,
    host: Bool? = nil,
    paused: Bool? = nil,
    myTurn: Bool = false,
    ante: Int = 0,
    cards: [Card]? = [Card(rank: 14, suit: .spades), Card(rank: 13, suit: .hearts)]
) -> TableView {
    let settings = TableSettings(
        seatCount: 6, smallBlind: 50, bigBlind: 100, ante: ante,
        minBuyIn: 4000, maxBuyIn: 10000, actionSeconds: 20, timeBankSeconds: 30,
        allowRunItTwice: isPrivate ? true : nil, allowRabbitHunt: isPrivate ? true : nil)
    let seat0: SeatInfo? = seated
        ? SeatInfo(
            seat: 0, name: "Hero", kind: .human, ref: "hero-ref", bot: nil,
            stack: 9500, bet: 100, inHand: true, folded: false, allIn: false,
            sittingOut: sittingOut, leaving: false, connected: true, hasCards: true,
            cards: cards, sitOutNextBB: sitOutNextBB, host: host)
        : nil
    let seat1 = SeatInfo(
        seat: 1, name: "Alice", kind: .human, ref: "alice-ref", bot: nil,
        stack: 10500, bet: 100, inHand: true, folded: false, allIn: false,
        sittingOut: false, leaving: false, connected: true, hasCards: true, cards: nil)
    let legal = myTurn
        ? Legal(canFold: true, canCheck: false, call: 100, raiseKind: .raise, minTo: 200, maxTo: 9600)
        : nil
    let hand = HandInfo(
        handNo: 7, button: 0, smallBlindSeat: 0, bigBlindSeat: 1, street: .flop,
        board: [Card(rank: 10, suit: .clubs), Card(rank: 7, suit: .diamonds), Card(rank: 2, suit: .spades)],
        pot: 450, currentBet: 100, toAct: myTurn ? 0 : 1, posts: [], actions: [], result: nil)
    let turn = Turn(seat: myTurn ? 0 : 1, seq: 12, started: 1000, deadline: 1020, final: 1050)
    let you = You(
        playerID: "p1", seat: seated ? 0 : nil, hold: nil, waitlistPosition: nil,
        legal: legal, timeBank: 30, pendingRebuy: 0, sittingOut: sittingOut,
        sittingOutNext: sittingOutNext, sitOutNextBB: sitOutNextBB,
        minBuyInForYou: minBuyInForYou, host: host)
    return TableView(
        tableID: "tbl_42", name: "Friday Night Hold'em", seq: 12, serverTime: 1010,
        settings: settings, seats: [seat0, seat1, nil, nil, nil, nil],
        hand: hand, turn: turn, you: you, isPrivate: isPrivate,
        invite: isPrivate ? "INVITE42" : nil, holds: [], waitlist: 0,
        practice: practice, tournament: tournament, paused: paused)
}

@MainActor
private func connectedTable() async -> (TableConnection, FakeSocket) {
    let client = APIClient(server: local) { _ in
        (Data(), HTTPURLResponse(url: local.origin, statusCode: 200, httpVersion: nil, headerFields: nil)!)
    }
    let sockets = Sockets()
    let table = TableConnection(
        client: client,
        makeSocket: { request in
            let sock = FakeSocket(request: request)
            sockets.add(sock)
            return sock
        },
        memory: MemoryTableMemory(),
        schedule: ManualScheduler().scheduler)
    table.follow("tbl_42")
    for _ in 0..<50 where !table.connected { await Task.yield() }
    return (table, sockets.all.first!)
}

@Suite struct HomeGameAndLiveActivityTests {
    // MARK: - P13.1 Sit out next big blind

    @MainActor @Test func sendsSitOutNextBBAndRestrictsToCashTables() async throws {
        let (table, socket) = await connectedTable()
        #expect(table.sitOutNextBB(true))
        #expect(table.sitOutNextBB(false))
        for _ in 0..<20 where socket.sent.count < 4 { await Task.yield() }
        let frames = socket.sent
        let onMsg = try #require(frames.first { $0["type"] as? String == "sit_out_next_bb" && $0["enabled"] as? Bool == true })
        let offMsg = try #require(frames.first { $0["type"] as? String == "sit_out_next_bb" && $0["enabled"] as? Bool == false })
        #expect(onMsg["table_id"] as? String == "tbl_42")
        #expect(offMsg["table_id"] as? String == "tbl_42")

        // Eligible on cash tables only; hidden in practice, tournaments, or when already sitting out.
        #expect(HomeGameWords.canSitOutNextBB(makeView()))
        #expect(!HomeGameWords.canSitOutNextBB(makeView(practice: true)))
        #expect(!HomeGameWords.canSitOutNextBB(makeView(sittingOut: true)))
        #expect(!HomeGameWords.canSitOutNextBB(makeView(sittingOutNext: true)))
        #expect(!HomeGameWords.canSitOutNextBB(makeView(seated: false)))
        let tourn = TournamentInfo(
            status: .running, buyIn: 500, startStack: 1500, levelSeconds: 180, level: 2,
            smallBlind: 50, bigBlind: 100, ante: 10, seats: 6, entrants: 6, left: 4,
            pool: 3000, payouts: [2000, 1000], places: [], host: false)
        #expect(!HomeGameWords.canSitOutNextBB(makeView(tournament: tourn)))
    }

    // MARK: - P13.3 Auto-top-up, 200 BB deep cash, antes & rat-holing

    @MainActor @Test func sendsAutoRebuyAndFormatsSummary() async throws {
        let (table, socket) = await connectedTable()
        #expect(table.setAutoRebuy(mode: .fullStack, target: 20_000))
        #expect(table.setAutoRebuy(mode: .belowThreshold, target: 10_000, threshold: 6_000))
        #expect(table.setAutoRebuy(mode: .off))
        for _ in 0..<20 where socket.sent.count < 5 { await Task.yield() }
        let frames = socket.sent
        let autoFrames = frames.filter { $0["type"] as? String == "set_auto_rebuy" }
        #expect(autoFrames.count == 3)
        #expect(autoFrames[0]["mode"] as? String == "full_stack" && autoFrames[0]["target"] as? Int == 20_000)
        #expect(autoFrames[1]["mode"] as? String == "below_threshold" && autoFrames[1]["threshold"] as? Int == 6_000)
        #expect(autoFrames[2]["mode"] as? String == "off")

        let cfg = AutoRebuyConfig(mode: .fullStack, target: 20_000)
        #expect(HomeGameWords.autoRebuySummary(cfg, maxBuyIn: 20_000, bigBlind: 100, inBB: false) == "Auto → 20,000")
        #expect(HomeGameWords.autoRebuySummary(cfg, maxBuyIn: 20_000, bigBlind: 100, inBB: true) == "Auto → 200 BB")
        #expect(HomeGameWords.autoRebuySummary(AutoRebuyConfig(mode: .off), maxBuyIn: 10_000, bigBlind: 100, inBB: false) == nil)
    }

    @Test func supportsDeepStacksAntesAndRatHoleNotice() throws {
        let config = try homeGameConfig()
        var form = NewTableForm()
        form.bigBlind = 100
        form.maxBuyInBB = 200
        form.buyInBlinds = 200
        form.ante = 25
        let normalized = form.normalized(config: config, balance: 25_000)
        #expect(normalized.buyInChoices == [40, 70, 100, 150, 200])
        #expect(normalized.buyInBlinds == 200)
        let req = normalized.request
        #expect(req.maxBuyInBB == 200)
        #expect(req.ante == 25)
        #expect(req.buyIn == 20_000)

        // Rat-holing notice only on public cash tables when minBuyInForYou > minBuyIn.
        let ratHoled = makeView(isPrivate: false, minBuyInForYou: 7_500)
        #expect(HomeGameWords.effectiveMinBuyIn(ratHoled) == 7_500)
        let notice = try #require(HomeGameWords.ratHoleNotice(ratHoled))
        #expect(notice.contains("7,500") && notice.contains("30-min"))
        #expect(HomeGameWords.ratHoleNotice(makeView(isPrivate: true, minBuyInForYou: 7_500)) == nil)
        #expect(HomeGameWords.ratHoleNotice(makeView(isPrivate: false, minBuyInForYou: 4_000)) == nil)

        // Deep stack & ante badges for lobby rows.
        let deepSummary = TableSummary(
            tableID: "t1", name: "Deep Cash", seatCount: 6, smallBlind: 50, bigBlind: 100,
            minBuyIn: 4000, maxBuyIn: 20000, isPrivate: false, people: 2, bots: 0,
            freeSeats: 4, botSeats: 0, holds: 0, waitlist: 0, handNo: 1, seated: false,
            blocked: false, ante: 10)
        #expect(HomeGameWords.depthBadge(deepSummary) == "200 BB")
        #expect(HomeGameWords.anteBadge(deepSummary) == "Ante 10")
    }

    @MainActor @Test func passesDepthAndAnteQueryParamsToTablesAPI() async throws {
        let server = FakeServer(["GET /api/tables": (200, #"{"tables":[]}"#)])
        let client = APIClient(server: local, transport: server.transport)
        let model = LobbyModel(client: client)
        model.filters = TableFilters(seats: 6, bigBlind: 100, openOnly: true, maxBuyInBB: 200, ante: true)
        await model.refreshTables()
        let req = try #require(server.requests.last)
        let items = URLComponents(url: req.url!, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let dict = Dictionary(uniqueKeysWithValues: items.compactMap { item in item.value.map { (item.name, $0) } })
        #expect(dict["max_buy_in_bb"] == "200")
        #expect(dict["ante"] == "true")
        #expect(dict["open"] == "true")
    }

    // MARK: - P14.1 Private custom setup, D-41 guard, host controls, RIT & Rabbit Hunt

    @Test func encodesPrivateSetupAndStripsPrivateRulesOnPublicTables() throws {
        let config = try homeGameConfig()
        var form = NewTableForm()
        form.seats = 4
        form.isPrivate = true
        form.customName = "Friday Home Game"
        form.useCustomBlinds = true
        form.customSmallBlind = 25
        form.customBigBlind = 50
        form.ante = 5
        form.maxBuyInBB = 150
        form.buyInBlinds = 150
        form.actionSeconds = 45
        form.timeBankSeconds = 60
        form.useSeatMix = true
        form.seatBots = [nil, "lifelike", "hard", nil]
        form.allowRunItTwice = true
        form.allowRabbitHunt = true

        let privReq = form.normalized(config: config, balance: 20_000).request
        #expect(privReq.isPrivate == true)
        #expect(privReq.name == "Friday Home Game")
        #expect(privReq.smallBlind == 25 && privReq.bigBlind == 50 && privReq.ante == 5)
        #expect(privReq.maxBuyInBB == 150 && privReq.buyIn == 7_500)
        #expect(privReq.actionSeconds == 45 && privReq.timeBankSeconds == 60)
        #expect(privReq.seatBots == [nil, "lifelike", "hard", nil])
        #expect(privReq.allowRunItTwice == true && privReq.allowRabbitHunt == true)

        // D-41: Switching to Public MUST strip all private-only options & house rules.
        form.isPrivate = false
        let pubReq = form.normalized(config: config, balance: 20_000).request
        #expect(pubReq.isPrivate == false)
        #expect(pubReq.name == nil)
        #expect(pubReq.smallBlind == nil)
        #expect(pubReq.actionSeconds == nil)
        #expect(pubReq.timeBankSeconds == nil)
        #expect(pubReq.seatBots == nil)
        #expect(pubReq.allowRunItTwice == nil)
        #expect(pubReq.allowRabbitHunt == nil)
    }

    @MainActor @Test func sendsHostControlsRunItTwiceVoteAndRabbitHunt() async throws {
        let (table, socket) = await connectedTable()
        #expect(table.hostPause(true))
        #expect(table.hostBot(seat: 2, bot: "lifelike"))
        #expect(table.hostBot(seat: 2, bot: nil))
        #expect(table.hostKick(seat: 3))
        #expect(table.runItTwiceVote(accept: true))
        #expect(table.rabbitHunt())
        for _ in 0..<25 where socket.sent.count < 8 { await Task.yield() }

        let frames = socket.sent
        #expect(frames.contains { $0["type"] as? String == "host_pause" && $0["paused"] as? Bool == true })
        #expect(frames.contains { $0["type"] as? String == "host_bot" && $0["seat"] as? Int == 2 && $0["bot"] as? String == "lifelike" })
        #expect(frames.contains { $0["type"] as? String == "host_bot" && $0["seat"] as? Int == 2 && $0["bot"] is NSNull })
        #expect(frames.contains { $0["type"] as? String == "host_kick" && $0["seat"] as? Int == 3 })
        #expect(frames.contains { $0["type"] as? String == "run_it_twice_vote" && $0["accept"] as? Bool == true })
        #expect(frames.contains { $0["type"] as? String == "rabbit_hunt" && $0["table_id"] as? String == "tbl_42" })

        let runs = [
            HandRunResult(
                board: [], pots: [PotResult(amount: 1000, eligible: [0, 1], winners: [0], shares: [1000])],
                winnings: [1000, 0]),
            HandRunResult(
                board: [], pots: [PotResult(amount: 1000, eligible: [0, 1], winners: [1], shares: [1000])],
                winnings: [0, 1000]),
        ]
        let lines = HomeGameWords.runItTwiceResultLines(runs, bigBlind: 100, inBB: false) { $0 == 0 ? "Hero" : "Alice" }
        #expect(lines == ["Run 1: Hero wins 1,000", "Run 2: Alice wins 1,000"])
        #expect(HomeGameWords.rabbitHuntLabel(RabbitHuntReveal(street: .turn, cards: [Card(rank: 12, suit: .clubs)])) == "Rabbit · Turn")
    }

    // MARK: - P16.3 Live Activities privacy, state & opt-in preference

    @MainActor @Test func liveActivitiesPreferenceIsOptInAndPersists() {
        let name = "LiveActivityPrefTest.\(UUID().uuidString)"
        let store = UserDefaults(suiteName: name)!
        store.removePersistentDomain(forName: name)

        let prefs = Preferences(defaults: store)
        #expect(!prefs.liveActivities)
        prefs.liveActivities = true
        #expect(Preferences(defaults: store).liveActivities)
    }

    @Test func liveActivitySnapshotNeverLeaksHoleCardsAndSurfacesTurnAndTournamentContext() throws {
        // Practice, unseated, and finished tournaments produce nil (ending any Live Activity).
        #expect(TableLiveActivityBuilder.snapshot(from: makeView(practice: true)) == nil)
        #expect(TableLiveActivityBuilder.snapshot(from: makeView(seated: false)) == nil)
        let finishedTourn = TournamentInfo(
            status: .finished, buyIn: 500, startStack: 1500, levelSeconds: 180, level: 5,
            smallBlind: 200, bigBlind: 400, ante: 50, seats: 6, entrants: 6, left: 1,
            pool: 3000, payouts: [2000, 1000], places: [], host: false)
        #expect(TableLiveActivityBuilder.snapshot(from: makeView(tournament: finishedTourn)) == nil)

        // Active cash table on hero's turn with secret hole cards As Kh.
        let cashView = makeView(myTurn: true, ante: 10, cards: [Card(rank: 14, suit: .spades), Card(rank: 13, suit: .hearts)])
        let cashSnap = try #require(TableLiveActivityBuilder.snapshot(from: cashView, clockOffset: 5.0, displayInBB: false))
        #expect(cashSnap.isMyTurn)
        #expect(cashSnap.statusText == "Your turn")
        #expect(cashSnap.blindsText == "50/100 (10)")
        #expect(cashSnap.potText == "Pot 450")
        #expect(cashSnap.turnDeadline == Date(timeIntervalSince1970: 1055.0))

        // Verify zero hole-card leakage in encoded Live Activity JSON payload.
        let encoded = String(decoding: try JSONEncoder().encode(cashSnap), as: UTF8.self)
        #expect(!encoded.contains("spades") && !encoded.contains("hearts"))
        #expect(!encoded.contains("A♠") && !encoded.contains("K♥") && !encoded.contains("cards"))

        // Active tournament includes rank, remaining players, level, and next-level timer.
        let runningTourn = TournamentInfo(
            status: .running, buyIn: 500, startStack: 1500, levelSeconds: 180, level: 3,
            smallBlind: 75, bigBlind: 150, ante: 15, nextLevelAt: 2000, seats: 6, entrants: 18, left: 7,
            pool: 9000, payouts: [5000, 2500, 1500], places: [], host: false)
        let tournView = makeView(tournament: runningTourn, myTurn: false, ante: 15)
        let detail = TournamentDetailResponse(
            id: "mtt_1", name: "Evening MTT", kind: .mtt, status: .running, isPrivate: false,
            clubID: nil, structure: .turbo, anteMode: .bba, startingStack: 1500, buyIn: 500,
            levelSeconds: 180, breakEveryLevels: 0, breakSeconds: 0, onBreak: false, breakEndsAt: nil,
            lateRegLevels: 0, lateRegOpen: false, reentryAllowed: false, maxReentries: 0,
            addonAllowed: false, addonChips: 0, addonCost: 0, pko: false, startingBounty: 0,
            handForHand: false, bubble: false, remainingCount: 7, paidPlaces: 3, averageStack: 3850,
            averageStackBB: 25.6, blindSchedule: [], payoutTiers: [], leaderboard: [], tableIDs: ["tbl_42"],
            tables: [], places: [],
            viewer: TournamentViewerState(registered: true, seated: true, eliminated: false, rank: 2),
            tournament: runningTourn)
        let tournSnap = try #require(
            TableLiveActivityBuilder.snapshot(from: tournView, clockOffset: 2.0, tournamentDetail: detail, displayInBB: true))
        #expect(tournSnap.isTournament)
        #expect(tournSnap.tournamentRank == 2)
        #expect(tournSnap.tournamentPlayersLeft == 7)
        #expect(tournSnap.tournamentLevel == 3)
        #expect(tournSnap.nextLevelAt == Date(timeIntervalSince1970: 2002.0))
        #expect(tournSnap.turnDeadline == nil)
        #expect(TableLiveActivityBuilder.tableURL(tableID: "tbl_42")?.absoluteString == "https://rivermindpoker.com/?table=tbl_42")
    }
}
