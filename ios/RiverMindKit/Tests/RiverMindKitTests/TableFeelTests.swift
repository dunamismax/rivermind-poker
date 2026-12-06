import Foundation
import Testing
@testable import RiverMindKit

@MainActor @Suite struct TableFeelTests {
    private func card(_ rank: Int, _ suit: Suit) -> Card { Card(rank: rank, suit: suit) }

    @Test func madeHandFormatsBestFiveCardHandFromFlopOnward() {
        let hole = [card(13, .spades), card(7, .hearts)]
        #expect(TableFeelDisplay.madeHand(hole: hole, board: [], folded: false) == nil)
        #expect(TableFeelDisplay.madeHand(hole: hole, board: [card(13, .clubs), card(7, .diamonds), card(2, .spades)], folded: true) == nil)
        #expect(
            TableFeelDisplay.madeHand(
                hole: hole,
                board: [card(13, .clubs), card(7, .diamonds), card(2, .spades)],
                folded: false) == "Two pair, kings and sevens")
        #expect(
            TableFeelDisplay.madeHand(
                hole: [card(14, .spades), card(13, .spades)],
                board: [card(12, .spades), card(11, .spades), card(10, .spades)],
                folded: false) == "Royal flush")
        #expect(
            TableFeelDisplay.madeHand(
                hole: [card(14, .clubs), card(9, .clubs)],
                board: [card(7, .clubs), card(4, .clubs), card(2, .clubs), card(13, .hearts), card(13, .diamonds)],
                folded: false) == "Ace-high flush")
    }

    @Test func bestFiveCardsSelectsWinningFiveOfSeven() {
        let hole = [card(14, .hearts), card(13, .hearts)]
        let board = [card(12, .hearts), card(11, .hearts), card(10, .hearts), card(2, .clubs), card(3, .diamonds)]
        let best = TableFeelDisplay.bestFiveCards(hole + board)
        #expect(best.count == 5)
        #expect(best == Set([card(14, .hearts), card(13, .hearts), card(12, .hearts), card(11, .hearts), card(10, .hearts)]))
    }

    @Test func actionBadgeAndTimeBankFormatCleanly() {
        #expect(TableFeelDisplay.actionBadgeText(action: .check, allIn: false) == "Check")
        #expect(TableFeelDisplay.actionBadgeText(action: .call, allIn: false) == "Call")
        #expect(TableFeelDisplay.actionBadgeText(action: .bet, allIn: false) == "Bet")
        #expect(TableFeelDisplay.actionBadgeText(action: .raise, allIn: false) == "Raise")
        #expect(TableFeelDisplay.actionBadgeText(action: .fold, allIn: false) == "Fold")
        #expect(TableFeelDisplay.actionBadgeText(action: .raise, allIn: true) == "All-in")

        #expect(TableFeelDisplay.timeBankText(nil) == nil)
        #expect(TableFeelDisplay.timeBankText(0.4) == nil)
        #expect(TableFeelDisplay.timeBankText(29.8) == "29s")
        #expect(TableFeelDisplay.timeBankText(30.0) == "30s")
    }

    @Test func richLogIncludesDealtBoardCardsAndPotWinners() {
        let view = AppVoiceTests.view
        let flop = TableEvent(
            seq: 10, kind: .board, street: .flop,
            cards: [card(14, .spades), card(13, .diamonds), card(7, .clubs)])
        let ended = TableEvent(seq: 11, kind: .handEnded, handNo: 1)
        let log = [
            LoggedEvent(event: flop, who: nil),
            LoggedEvent(event: ended, who: nil, resultSummary: "Ann wins 450"),
        ]
        let lines = TableFeelDisplay.richLogLines(log, view)
        #expect(lines.count == 2)
        #expect(lines[0].text == "Ann wins 450")
        #expect(lines[1].text == "Flop: A♠ K♦ 7♣")
    }

    @Test func twoColorDeckRecolorsClubsAndDiamonds() throws {
        let aceClubs = try #require(ArtLibrary.pieces["14-clubs"])
        let aceDiamonds = try #require(ArtLibrary.pieces["14-diamonds"])
        let twoClubs = aceClubs.recolored(for: .twoColor)
        let twoDiamonds = aceDiamonds.recolored(for: .twoColor)
        #expect(twoClubs.shapes.allSatisfy { $0.fill?.rgb != Palette.suitClubs && $0.stroke?.paint.rgb != Palette.suitClubs })
        #expect(twoClubs.shapes.contains { $0.fill?.rgb == Palette.suitSpades })
        #expect(twoDiamonds.shapes.allSatisfy { $0.fill?.rgb != Palette.suitDiamonds && $0.stroke?.paint.rgb != Palette.suitDiamonds })
        #expect(twoDiamonds.shapes.contains { $0.fill?.rgb == Palette.suitHearts })
    }
}
