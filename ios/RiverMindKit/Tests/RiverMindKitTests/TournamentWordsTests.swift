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
}
