import Testing
@testable import RiverMindKit

/// The reload and bankroll words (P11.2), the same sentences as web/src/lib/nl/reload.spec.ts.
@Suite struct ReloadWordsTests {
    private func bankroll(count: Int = 0, reloaded: Int = 0, net: Int = 0) -> Bankroll {
        Bankroll(chipsInPlay: 0, startingGrant: 20000, reloadCount: count, reloaded: reloaded, net: net)
    }

    @Test func namesEachButton() {
        #expect(ReloadWords.button(ReloadOffer(kind: .daily, available: true, amount: 2000))
            == "Claim your daily 2,000")
        #expect(ReloadWords.button(ReloadOffer(kind: .bust, available: true, amount: 19900, left: 3))
            == "Reload 19,900 chips")
    }

    @Test func saysHowLongToWait() {
        #expect(ReloadWords.waitFor(1000 + 5 * 3600 + 20 * 60, now: 1000) == "5 h 20 min")
        #expect(ReloadWords.waitFor(1000 + 2 * 3600, now: 1000) == "2 h")
        #expect(ReloadWords.waitFor(1000 + 12 * 60 - 30, now: 1000) == "12 min")
        #expect(ReloadWords.waitFor(1030, now: 1000) == "under a minute")
        #expect(ReloadWords.wait(ReloadOffer(kind: .daily, available: true, amount: 2000), now: 0) == nil)
        #expect(ReloadWords.wait(ReloadOffer(kind: .daily, available: false, amount: 0, nextAt: 7200), now: 0)
            == "Next daily bonus in 2 h.")
        #expect(ReloadWords.wait(ReloadOffer(kind: .bust, available: false, amount: 0, left: 3), now: 0) == nil)
        #expect(ReloadWords.wait(ReloadOffer(kind: .bust, available: false, amount: 0, nextAt: 600, left: 0), now: 0)
            == "No reloads left today; the next in 10 min.")
    }

    @Test func keepsWhatPlayWonApartFromTheFreeChips() {
        #expect(ReloadWords.net(bankroll(net: 1500)) == "Up 1,500 at the tables")
        #expect(ReloadWords.net(bankroll(net: -20000)) == "Down 20,000 at the tables")
        #expect(ReloadWords.net(bankroll()) == "Even at the tables")
        #expect(ReloadWords.reloaded(bankroll()) == "No free chips since your first 20,000.")
        #expect(ReloadWords.reloaded(bankroll(count: 1, reloaded: 2000))
            == "2,000 free chips since your first 20,000, reloaded once.")
        #expect(ReloadWords.reloaded(bankroll(count: 3, reloaded: 41800))
            == "41,800 free chips since your first 20,000, reloaded 3 times.")
    }

    @Test func hintMatchesTheSite() {
        #expect(ReloadWords.hint
            == "Free play chips: a daily bonus of 2,000, and a reload to 20,000 when you run out, three times a day. Nothing is ever bought.")
    }
}
