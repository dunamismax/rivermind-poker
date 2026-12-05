// The words for free play-chip reloads and the bankroll (P11.2): a port of
// web/src/lib/nl/reload.ts, held to the same sentences by ReloadWordsTests.swift and
// reload.spec.ts. A change to either side lands in both in the same commit.

import Foundation

public enum ReloadWords {
    /// The reloads' rules (`wallet.ts`), under the buttons. Play money only (D-1).
    public static let hint =
        "Free play chips: a daily bonus of 2,000, and a reload to 20,000 when you run out, three times a day. Nothing is ever bought."

    /// A reload's button.
    public static func button(_ offer: ReloadOffer) -> String {
        offer.kind == .daily
            ? "Claim your daily \(ConfigResponse.chips(offer.amount))"
            : "Reload \(ConfigResponse.chips(offer.amount)) chips"
    }

    /// "5 h 20 min", "12 min" or "under a minute": how long until `at`, from `now` (seconds).
    public static func waitFor(_ at: Double, now: Double) -> String {
        let minutes = Int(((at - now) / 60).rounded())
        if minutes <= 1 { return "under a minute" }
        let hours = minutes / 60
        let rest = minutes % 60
        if hours == 0 { return "\(rest) min" }
        return rest == 0 ? "\(hours) h" : "\(hours) h \(rest) min"
    }

    /// Why a reload cannot be claimed now, with how long to wait when that is a time; nil
    /// when it can. A bust reload that is not due because the player is not bust says nothing.
    public static func wait(_ offer: ReloadOffer, now: Double) -> String? {
        if offer.available { return nil }
        if offer.kind == .daily {
            guard let next = offer.nextAt else { return nil }
            return "Next daily bonus in \(waitFor(Double(next), now: now))."
        }
        if offer.left == 0, let next = offer.nextAt {
            return "No reloads left today; the next in \(waitFor(Double(next), now: now))."
        }
        return nil
    }

    /// What play has won or lost, apart from the free chips.
    public static func net(_ bankroll: Bankroll) -> String {
        if bankroll.net > 0 { return "Up \(ConfigResponse.chips(bankroll.net)) at the tables" }
        if bankroll.net < 0 { return "Down \(ConfigResponse.chips(-bankroll.net)) at the tables" }
        return "Even at the tables"
    }

    /// The free chips so far, kept apart from what play won or lost.
    public static func reloaded(_ bankroll: Bankroll) -> String {
        if bankroll.reloadCount == 0 { return "No free chips since your first 20,000." }
        let times = bankroll.reloadCount == 1 ? "once" : "\(bankroll.reloadCount) times"
        return "\(ConfigResponse.chips(bankroll.reloaded)) free chips since your first 20,000, reloaded \(times)."
    }
}
