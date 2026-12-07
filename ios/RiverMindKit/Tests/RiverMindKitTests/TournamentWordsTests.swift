import Foundation
import Testing

@testable import RiverMindKit

/// The tournament words (P11.6), the same sentences as web/src/lib/nl/tournament.spec.ts.
@Suite struct TournamentWordsTests {
    private func info(
        status: TournamentStatus = .running, buyIn: Int = 1000, smallBlind: Int = 25, bigBlind: Int = 50,
        ante: Int = 0, next: TournamentLevel? = TournamentLevel(smallBlind: 50, bigBlind: 100, ante: 0),
        entrants: Int = 6, pool: Int = 6000, payouts: [Int] = [3900, 2100], places: [TournamentPlace] = [],
        host: Bool = false, fill: String? = "heuristic"
    ) -> TournamentInfo {
        TournamentInfo(
            status: status, buyIn: buyIn, startStack: 1500, levelSeconds: 180, level: 3,
            smallBlind: smallBlind, bigBlind: bigBlind, ante: ante, next: next, nextLevelAt: 1000 + 151,
            startedAt: 500, finishedAt: nil, seats: 6, entrants: entrants, left: 4, pool: pool,
            payouts: payouts, places: places, host: host, fill: fill)
    }

    @Test func saysWhereItStandsAndWhenTheBlindsGoUp() {
        #expect(TournamentWords.ordinal(1) == "1st")
        #expect(TournamentWords.ordinal(2) == "2nd")
        #expect(TournamentWords.ordinal(3) == "3rd")
        #expect(TournamentWords.ordinal(11) == "11th")
        #expect(TournamentWords.ordinal(22) == "22nd")
        #expect(TournamentWords.clock(1000 + 151, now: 1000) == "2:31")
        #expect(TournamentWords.clock(999, now: 1000) == "0:00")
        #expect(TournamentWords.status(info()) == "Level 3 · 25/50 · 4 of 6 left")
        #expect(
            TournamentWords.status(info(smallBlind: 75, bigBlind: 150, ante: 10))
                == "Level 3 · 75/150 ante 10 · 4 of 6 left")
        #expect(
            TournamentWords.status(info(status: .registering, entrants: 2)) == "Registering · 2 of 6 seats taken")
        #expect(TournamentWords.nextLevel(info(), now: 1000) == "Next 50/100 in 2:31")
        #expect(TournamentWords.nextLevel(info(next: nil), now: 1000) == nil)
        #expect(TournamentWords.prize(info()) == "Buy-in 1,000 · pool 6,000 · pays 1st 3,900, 2nd 2,100")
        #expect(
            TournamentWords.prize(info(buyIn: 0, pool: 0, payouts: [])) == "Free entry · plays for places, not chips")
        #expect(TournamentWords.speed(180) == "Turbo · 3-minute levels")
        #expect(TournamentWords.speed(300) == "Regular · 5-minute levels")
        #expect(TournamentWords.tag(info()) == "Level 3")
        #expect(TournamentWords.tag(info(status: .registering, entrants: 2)) == "Sit & Go · 2/6")
    }

    @Test func listsThePlacesAndTheViewersResult() {
        let won = TournamentPlace(place: 1, name: "Ann", bot: false, prize: 3900, you: true)
        let bot = TournamentPlace(place: 2, name: "RiverMind Easy 2", bot: true, prize: 0, you: false)
        #expect(TournamentWords.place(won) == "1st Ann (you) · 3,900 chips")
        #expect(TournamentWords.place(bot) == "2nd RiverMind Easy 2")
        #expect(TournamentWords.yourResult(info(status: .finished, places: [won, bot])) == "You won 3,900 chips!")
        let third = TournamentPlace(place: 3, name: "Ann", bot: false, prize: 0, you: true)
        #expect(TournamentWords.yourResult(info(places: [third])) == "You finished 3rd of 6.")
        #expect(TournamentWords.yourResult(info()) == nil)
    }

    @Test func saysWhereAMultiTableTournamentStands() {
        func mtt(_ status: TournamentStatus = .running, entrants: Int = 18, tables: Int = 2,
                 host: Bool = false, fill: String? = "heuristic", yourTable: String? = nil) -> TournamentInfo {
            var info = info(status: status, entrants: entrants, host: host, fill: fill)
            info.kind = .mtt
            info.field = 18
            info.tables = tables
            info.seats = 9
            info.left = 11
            info.yourTable = yourTable
            return info
        }
        #expect(TournamentWords.status(mtt()) == "Level 3 · 25/50 · 11 of 18 left at 2 tables")
        #expect(TournamentWords.status(mtt(tables: 1)) == "Level 3 · 25/50 · 11 of 18 left at 1 table")
        #expect(TournamentWords.status(mtt(.registering, entrants: 4)) == "Registering · 4 of 18 players")
        #expect(TournamentWords.tag(mtt()) == "Level 3 · 2 tables")
        #expect(TournamentWords.field(18, seats: 9) == "18 players · 2 tables of 9")
        #expect(TournamentWords.tableToFollow(mtt(yourTable: "b"), shown: "a") == "b")
        #expect(TournamentWords.tableToFollow(mtt(yourTable: "a"), shown: "a") == nil)
        #expect(TournamentWords.tableToFollow(mtt(), shown: "a") == nil)
        #expect(TournamentWords.canStart(mtt(.registering, entrants: 1, host: true)))
        #expect(!TournamentWords.canStart(mtt(.registering, entrants: 1, host: true, fill: nil)))
    }

    @Test func offersTheHostAnEarlyStart() {
        #expect(TournamentWords.canStart(info(status: .registering, entrants: 1, host: true)))
        #expect(!TournamentWords.canStart(info(status: .registering, entrants: 1, host: true, fill: nil)))
        #expect(!TournamentWords.canStart(info(status: .registering, host: false)))
    }

    @Test func formatsTrophiesAndSignedBoardChips() {
        #expect(TournamentWords.signed(1250) == "+1,250")
        #expect(TournamentWords.signed(0) == "0")
        #expect(TournamentWords.signed(-500) == "-500")
        #expect(TournamentWords.boardRecord(wins: 2, played: 5) == "2 of 5 won")
        #expect(TournamentWords.trophies(nil) == nil)
        #expect(TournamentWords.trophies(TournamentTrophies(played: 0, wins: 0, cashes: 0, prizes: 0, net: 0)) == nil)
        #expect(
            TournamentWords.trophies(TournamentTrophies(played: 1, wins: 1, cashes: 1, prizes: 3900, net: 2900))
                == "Tournaments: 1 played, 1 win, 1 in the money, prizes less entries +2,900")
        #expect(
            TournamentWords.trophies(TournamentTrophies(played: 4, wins: 2, cashes: 3, prizes: 7000, net: -1000))
                == "Tournaments: 4 played, 2 wins, 3 in the money, prizes less entries -1,000")
        #expect(
            TournamentWords.trophies(TournamentTrophies(played: 2, wins: 0, cashes: 0, prizes: 0, net: 0))
                == "Tournaments: 2 played, 0 wins, 0 in the money, prizes less entries 0")
    }
}

@MainActor
@Suite struct TournamentSocialModelTests {
    private static let cashBoardJSON = #"""
        {"period":"week","rank":"net","page":1,"pages":2,"total":2,"min_hands":10,
         "entries":[{"place":1,"name":"Alice","hands":25,"net":1500,"bb_per_100":12.5,"you":false}],
         "you":{"listed":true,"place":2,"hands":20,"net":500,"bb_per_100":4.0,"reason":null}}
        """#

    private static let tournamentBoardJSON = #"""
        {"period":"week","listed":true,
         "entries":[
           {"rank":1,"name":"Alice","played":5,"wins":2,"cashes":3,"net":4200,"you":false},
           {"rank":2,"name":"Bob","played":3,"wins":0,"cashes":1,"net":-500,"you":true}
         ]}
        """#

    private static let profileWithTrophiesJSON = #"""
        {"name":"Alice","ref":"ref-alice","since":1800000000,"listed":true,
         "stats":{"hands":25,"vpip":0.24,"pfr":0.18,"bb_per_100":12.5},
         "badges":[{"key":"first_win","title":"First win","about":"Won a hand.","earned":true}],
         "relation":null,"you":false,"mutual_hands":4,"mutual_tables":1,
         "trophies":{"played":5,"wins":2,"cashes":3,"prizes":9200,"net":4200}}
        """#

    @Test func leaderboardLoadsCashAndTournamentBoardsTogether() async throws {
        let server = FakeServer([
            "GET /api/leaderboard": [.init(body: Data(Self.cashBoardJSON.utf8))],
            "GET /api/tournaments/leaderboard": [.init(body: Data(Self.tournamentBoardJSON.utf8))],
        ])
        let model = LeaderboardModel(client: APIClient(server: local, transport: server.transport))
        model.period = .all
        await model.load()

        #expect(model.board.error == nil)
        #expect(model.board.value?.entries.count == 1)
        #expect(model.tournaments.error == nil)
        let tourneys = try #require(model.tournaments.value)
        #expect(tourneys.listed)
        #expect(tourneys.entries.count == 2)
        #expect(tourneys.entries[0].name == "Alice")
        #expect(tourneys.entries[1].you)
        let query = try #require(
            server.requests.first { $0.url?.path() == "/api/tournaments/leaderboard" }?.url?.query())
        #expect(query == "period=all")

        // Paginating the cash board preserves the tournament board.
        await model.loadBoard(page: 2)
        #expect(model.tournaments.value?.entries.count == 2)
    }

    @Test func playerProfileDecodesTournamentTrophies() async throws {
        let server = FakeServer([
            "GET /api/players/Alice": [.init(body: Data(Self.profileWithTrophiesJSON.utf8))],
        ])
        let model = PlayerProfileModel(client: APIClient(server: local, transport: server.transport), name: "Alice")
        await model.load()
        let profile = try #require(model.profile.value)
        #expect(profile.trophies == TournamentTrophies(played: 5, wins: 2, cashes: 3, prizes: 9200, net: 4200))
        #expect(
            TournamentWords.trophies(profile.trophies)
                == "Tournaments: 5 played, 2 wins, 3 in the money, prizes less entries +4,200")
    }

    @Test func tournamentFormChecksAffordabilityAndAllowsLifelikeOnMTT() {
        #expect(TournamentsModel.canAfford(buyIn: 0, balance: 0))
        #expect(TournamentsModel.canAfford(buyIn: 1000, balance: nil))
        #expect(TournamentsModel.canAfford(buyIn: 1000, balance: 1000))
        #expect(!TournamentsModel.canAfford(buyIn: 5000, balance: 1000))

        let config = ConfigResponse(
            protocolVersion: 2,
            bots: [
                BotOption(kind: "heuristic", label: "RiverMind Easy"),
                BotOption(kind: "lifelike", label: "RiverMind Lifelike", seats: [2, 6, 9]),
                BotOption(kind: "hard", label: "RiverMind Hard", seats: [2, 6, 9]),
            ],
            seatCounts: [2, 6, 9],
            stakes: [],
            reactions: [],
            practiceStack: 10000,
            oldestAppBuild: 12)
        let model = TournamentsModel(client: APIClient(server: local))
        model.kind = .sng
        model.seats = 2
        model.bots = "lifelike"
        model.syncSelections(from: config)
        #expect(model.bots == "lifelike")

        // Wave 6 (P16.1) enabled RiverMind Lifelike personas across MTT tables too.
        model.kind = .mtt
        model.syncSelections(from: config)
        #expect(model.seats == 9)
        #expect(model.bots == "lifelike")

        // Nil ("Wait for people") stays nil across switches.
        model.bots = nil
        model.syncSelections(from: config)
        #expect(model.bots == nil)
    }
}
