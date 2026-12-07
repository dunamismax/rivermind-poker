import Foundation
import Testing
@testable import RiverMindKit

@Suite struct TableErgonomicsTests {
    // MARK: - P13.1 Display-in-BB & Street-Aware Bet Presets

    @Test func formatsChipsAndBigBlindsCleanly() {
        #expect(ChipFormat.bb(4250, bigBlind: 100) == "42.5 BB")
        #expect(ChipFormat.bb(10000, bigBlind: 100) == "100 BB")
        #expect(ChipFormat.bb(0, bigBlind: 100) == "0 BB")
        #expect(ChipFormat.amount(4250, bigBlind: 100, inBB: false) == "4,250")
        #expect(ChipFormat.amount(4250, bigBlind: 100, inBB: true) == "42.5 BB")
        #expect(ChipFormat.signed(1250, bigBlind: 100, inBB: true) == "+12.5 BB")
        #expect(ChipFormat.signed(-300, bigBlind: 100, inBB: true) == "-3 BB")
        #expect(ChipFormat.signed(0, bigBlind: 100, inBB: true) == "0 BB")
        #expect(ChipFormat.blinds(small: 50, big: 100, inBB: false) == "50/100")
        #expect(ChipFormat.blinds(small: 50, big: 100, inBB: true) == "0.5/1 BB")
        #expect(ChipFormat.blinds(small: 50, big: 100, ante: 10, inBB: true) == "0.5/1 BB (0.1 BB)")

        let legal = Legal(canFold: true, canCheck: false, call: 250, raiseKind: .raise, minTo: 500, maxTo: 10000)
        #expect(Bet.callLabel(legal, bigBlind: 100, inBB: false) == "Call 250")
        #expect(Bet.callLabel(legal, bigBlind: 100, inBB: true) == "Call 2.5 BB")
        #expect(Bet.raiseLabel(legal, 750, bigBlind: 100, inBB: true) == "Raise to 7.5 BB")
        #expect(Bet.raiseLabel(legal, 10000, bigBlind: 100, inBB: true) == "Raise to 100 BB (all-in)")
    }

    @Test func streetPresetsDistinguishPreflopPostflopAndDeduplicateClampedSizes() {
        let legal = Legal(canFold: true, canCheck: false, call: 100, raiseKind: .raise, minTo: 200, maxTo: 10000)
        let preUnopened = HandInfo(
            handNo: 1, button: 0, smallBlindSeat: 0, bigBlindSeat: 1, street: .preFlop,
            board: [], pot: 150, currentBet: 100, posts: [], actions: [], result: nil)
        let prePresets = Bet.streetPresets(legal, hand: preUnopened, bigBlind: 100)
        #expect(prePresets.map(\.label) == ["2×", "2.5×", "3×", "4×", "All-in"])
        #expect(prePresets.map(\.amount) == [200, 250, 300, 400, 10000])
        #expect(Set(prePresets.map(\.amount)).count == prePresets.count)

        // Preflop facing a 300 raise offers 3-bet sizing rather than 2x/2.5x BB opens.
        let facingOpen = Legal(canFold: true, canCheck: false, call: 300, raiseKind: .raise, minTo: 500, maxTo: 10000)
        let preFacing = HandInfo(
            handNo: 2, button: 0, smallBlindSeat: 0, bigBlindSeat: 1, street: .preFlop,
            board: [], pot: 450, currentBet: 300, posts: [], actions: [], result: nil)
        let threeBetPresets = Bet.streetPresets(facingOpen, hand: preFacing, bigBlind: 100)
        #expect(threeBetPresets.map(\.label).contains("3×"))
        #expect(threeBetPresets.first(where: { $0.label == "3×" })?.amount == 900)
        #expect(threeBetPresets.last?.label == "All-in")

        // Postflop offers pot fractions without duplicate clamped buttons.
        let flopLegal = Legal(canFold: false, canCheck: true, call: 0, raiseKind: .bet, minTo: 100, maxTo: 5000)
        let flop = HandInfo(
            handNo: 3, button: 0, smallBlindSeat: 0, bigBlindSeat: 1, street: .flop,
            board: [], pot: 600, currentBet: 0, posts: [], actions: [], result: nil)
        let flopPresets = Bet.streetPresets(flopLegal, hand: flop, bigBlind: 100)
        #expect(flopPresets.map(\.label) == ["⅓", "½", "¾", "Pot", "1.25×", "All-in"])
        #expect(Set(flopPresets.map(\.amount)).count == flopPresets.count)

        // Short stack clamps multiple pot fractions to maxTo -> zero duplicate buttons!
        let shortLegal = Legal(canFold: true, canCheck: false, call: 100, raiseKind: .raise, minTo: 200, maxTo: 320)
        let shortPresets = Bet.streetPresets(shortLegal, hand: preUnopened, bigBlind: 100)
        #expect(Set(shortPresets.map(\.amount)).count == shortPresets.count)
        #expect(shortPresets.last == BetPreset(label: "All-in", amount: 320))
    }

    @Test func smartSliderSnapsToBigBlindIncrementsAndPreservesBounds() {
        let legal = Legal(canFold: false, canCheck: true, call: 0, raiseKind: .bet, minTo: 100, maxTo: 5000)
        #expect(Bet.snapToBigBlind(110, legal: legal, bigBlind: 100) == 100)
        #expect(Bet.snapToBigBlind(4985, legal: legal, bigBlind: 100) == 5000)
        #expect(Bet.snapToBigBlind(742, legal: legal, bigBlind: 100) == 700)
        #expect(Bet.snapToBigBlind(765, legal: legal, bigBlind: 100) == 800)
    }

    // MARK: - P13.1 Safer Pre-Actions

    @Test func saferPreActionsAutoCancelWhenBetIntoOrRaised() throws {
        let views = DisplayFixture.shared.table.cases.map(\.view)
        let waiting = try #require(views.first { PreAction.offered($0) })
        let myTurnCall = try #require(views.first { TableWords.myTurn($0) && $0.you.legal?.canCheck == false })

        // `Check` auto-cancels when facing a bet on our turn.
        var smart = SmartAheadOfTurn()
        smart.choose(.check, true, in: myTurnCall)
        #expect(smart.due(myTurnCall) == nil)
        #expect(smart.choice == nil)

        // `Call <exact>` executes when price <= locked, and cancels if raised higher.
        let price = myTurnCall.you.legal?.call ?? 100
        smart.choose(.callExact(price), true, in: myTurnCall)
        #expect(smart.due(myTurnCall) == .call)

        var raised = myTurnCall
        raised.turn?.seq += 1
        smart.choose(.callExact(max(0, price - 1)), true, in: raised)
        #expect(smart.due(raised) == nil)

        // `follow` immediately cancels `Check` if someone bets before our turn arrives.
        var betArrived = waiting
        betArrived.hand?.currentBet = (waiting.hand?.currentBet ?? 0) + 500
        var checkWatch = SmartAheadOfTurn()
        checkWatch.choose(.check, true, in: waiting)
        checkWatch.follow(betArrived)
        #expect(checkWatch.choice == nil)

        // `follow` immediately cancels `Call <exact>` if a raise increases the price.
        var callWatch = SmartAheadOfTurn()
        callWatch.choose(.callExact(100), true, in: waiting)
        callWatch.follow(betArrived)
        #expect(callWatch.choice == nil)
    }

    // MARK: - P13.1 Preferences Persistence

    @MainActor @Test func newPreferencesDefaultSafelyAndPersist() {
        let name = "TableErgonomicsTests.\(UUID().uuidString)"
        let store = UserDefaults(suiteName: name)!
        store.removePersistentDomain(forName: name)

        let prefs = Preferences(defaults: store)
        #expect(!prefs.displayInBB)
        #expect(!prefs.confirmAllIn)
        #expect(!prefs.autoJumpTurn)
        #expect(prefs.preflopPresets == Preferences.defaultPreflopPresets)
        #expect(prefs.postflopPresets == Preferences.defaultPostflopPresets)

        prefs.displayInBB = true
        prefs.confirmAllIn = true
        prefs.autoJumpTurn = true
        prefs.preflopPresets = [2.2, 3.0, 4.5]
        prefs.postflopPresets = [0.25, 0.67, 1.5]

        let reloaded = Preferences(defaults: store)
        #expect(reloaded.displayInBB)
        #expect(reloaded.confirmAllIn)
        #expect(reloaded.autoJumpTurn)
        #expect(reloaded.preflopPresets == [2.2, 3.0, 4.5])
        #expect(reloaded.postflopPresets == [0.25, 0.67, 1.5])
    }

    // MARK: - P13.4 Push Deep-Link Routing & Multi-Table Manager

    @Test func parsesPushAndUniversalLinkRoutes() {
        #expect(AppRoute.parse("/?table=tbl_42") == .table("tbl_42"))
        #expect(AppRoute.parse("https://rivermindpoker.com/?table=t99") == .table("t99"))
        #expect(AppRoute.parse("/friends") == .friends)
        #expect(AppRoute.parse("https://rivermindpoker.com/friends/") == .friends)
        #expect(AppRoute.parse("/?invite=ABC123") == .invite("ABC123"))
        #expect(AppRoute.parse("/") == nil)
        #expect(AppRoute.parse("") == nil)
    }

    @MainActor @Test func multiTableManagerSupportsUpToFourTablesSwitchingAndDeepLinks() {
        final class IdleSocket: TableSocket, @unchecked Sendable {
            func open() async throws { try await Task.sleep(for: .seconds(60)) }
            func send(_ text: String) async throws {}
            func receive() async throws -> String { try await Task.sleep(for: .seconds(60)); return "" }
            func close() {}
        }

        let client = APIClient(server: .live)
        let memory = MemoryTableMemory()
        let session = MultiTableSession(
            client: client,
            makeSocket: { _ in IdleSocket() },
            memory: memory
        )

        #expect(session.order.isEmpty && session.activeTableID == nil && session.canAddTable)

        // Open 4 simultaneous tables via standby adoption.
        for i in 1...4 {
            session.standby.follow("t\(i)")
        }
        #expect(session.order == ["t1", "t2", "t3", "t4"])
        #expect(session.activeTableID == "t4")
        #expect(!session.canAddTable)

        // Opening an already-open table focuses it without adding a duplicate.
        session.standby.follow("t2")
        #expect(session.order == ["t1", "t2", "t3", "t4"])
        #expect(session.activeTableID == "t2")

        // Attempting to adopt a 5th table from the lobby enforces the 4-table cap.
        session.standby.follow("t5")
        #expect(session.order.count == 4)
        #expect(session.limitMessage != nil)

        // Switching to the Lobby keeps all 4 tables open.
        session.showLobby()
        #expect(session.activeTableID == nil)
        #expect(session.order.count == 4)

        // Deep-link `openOrFocus` jumps straight to an existing table or makes room for a new one.
        session.openOrFocus("t3")
        #expect(session.activeTableID == "t3")
        session.openOrFocus("t9")
        #expect(session.activeTableID == "t9")
        #expect(session.order.contains("t9"))
        #expect(session.order.count == 4)

        // Leaving the active table removes it and focuses the next open table.
        session.leave("t9")
        #expect(!session.order.contains("t9"))
        #expect(session.order.count == 3)
        #expect(session.activeTableID == session.order.first)

        session.forgetAll()
        #expect(session.order.isEmpty && session.activeTableID == nil)
    }
}
