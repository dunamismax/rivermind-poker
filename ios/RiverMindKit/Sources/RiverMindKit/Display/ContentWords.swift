import Foundation

/// The words that the site's `/fairness` and `/bots` pages and the app both show (P5D.8),
/// ported from `web/src/lib/nl/content.ts` and held to it by the display fixture.
public enum ContentWords {
    public struct Rule: Sendable, Hashable, Decodable {
        public let term: String
        public let text: String
    }

    public struct SimpleBot: Sendable, Hashable, Decodable {
        public let label: String
        public let text: String
    }

    /// “Table rules”: each term, and what it means at RiverMind's tables.
    public static let tableRules: [Rule] = [
        Rule(
            term: "Blinds and the button",
            text: "The two players left of the button post the small and big blinds. Heads-up, the button posts the small blind and acts first before the flop. The button moves one seat after every hand."
        ),
        Rule(
            term: "Joining",
            text: "A player who sits down is dealt in from the next hand, with no missed-blind charges. A seat can be held for a player for 60 seconds while they buy in."
        ),
        Rule(
            term: "Betting",
            text: "No-limit: a bet or raise can be any amount from the minimum up to all your chips. A raise must be at least as large as the last full bet or raise. An all-in for less than a full raise does not reopen the betting for players who have already acted."
        ),
        Rule(
            term: "Pots",
            text: "An uncalled bet is returned. When players are all-in for different amounts, side pots are formed, and each pot goes to the best hand among the players in it. Split pots are shared equally; an odd chip goes to the first winner left of the button."
        ),
        Rule(
            term: "Showdown",
            text: "Hands are shown in order, and a hand that cannot win or tie is mucked unseen. When players are all-in with no more betting possible, their hands are shown at once."
        ),
        Rule(
            term: "The clock",
            text: "Each turn has 20 seconds, then a 30-second time bank that grows back by 2 seconds a hand. When both run out you check if you can, and fold otherwise. A player who is away for a full orbit is sat out."
        ),
    ]

    /// “Bots play by the same rules”.
    public static let botRules = [
        "Bots are always labelled. They decide from the same view a person in their seat would have: their own cards and what happened at the table. They never see other hole cards or the deck.",
        "Bots keep seats warm: when a person wants a seat at a table of bots, a bot finishes its hand and gives the seat up.",
    ]

    /// “Playing fair”.
    public static let conduct =
        "There is no chat: players can send a few preset reactions. Select a player’s name at the table to mute, block or report them. Reports, and signs of players working together such as two people at one table from the same network, are kept for review."

    /// The opening of the bots page.
    public static let botsLead =
        "Every bot at a RiverMind table is labelled as a bot and never poses as a person. Anything this site says about how well a bot plays comes from a published measurement, shown on this page."

    /// “The simple bots”: each one's label, then what follows it.
    public static let simpleBots: [SimpleBot] = [
        SimpleBot(
            label: "RiverMind Easy",
            text: "plays a coherent recreational game: it uses position- and limper-aware raises, defends strong hands against shoves, mixes in draw and scare-board bluffs, and keeps readable recreational leaks so beginners can learn and win. It follows hand-written stochastic rules calibrated from open human play."
        ),
        SimpleBot(label: "Calling bot", text: "checks or calls almost anything."),
        SimpleBot(label: "Random bot", text: "picks any legal action."),
    ]

    /// “What these numbers do not say”, under each trained bot.
    public static let botCaveats = [
        "They measure play against these bots, not against people. No claim is made about how it does against you: play it and see.",
        "It plays a simplified game: a few bet sizes on each street, and hands grouped into buckets of similar strength. Bets it has not seen are mapped to the nearest sizes it has.",
        "Like every bot here, it sees only its own cards and the table, never yours or the deck.",
        "Historical champion evaluations recorded before 3 December 2026 played the frozen legacy RiverMind Easy probe (heuristic_v1). Current Easy and Medium evaluations are published in docs/evaluations/easy-medium-v2.md.",
    ]

    /// How a trained bot was measured, for a model of `seats` seats.
    public static func measuredText(seats: Int) -> String {
        let how =
            seats == 2
            ? "Each deal is played twice with the seats swapped, so both sides hold the same cards once"
            : "Each deal is played \(seats) times, the bot once in every seat against \(seats - 1) copies of its opponent, so it holds every seat’s cards once"
        return "It was measured in duplicate matches. \(how) and luck largely cancels. Results are big blinds won per 100 hands at blinds of 50 and 100, with a 95% interval: if the interval’s lower end is above zero, the win is unlikely to be chance."
    }

    /// Honest explanation of `RiverMind Lifelike` (P10.3, P10.4, D-7, D-35) shown on /bots and in the app.
    public static let lifelikeAbout = [
        "RiverMind Lifelike combines RiverMind’s self-play blueprints with a human behavioral prior trained solely from openly licensed CC-BY-4.0 human hand histories (the University of Toronto PHH dataset — never hands played on this site), using KL-regularized optimization (piKL at τ = 0.50).",
        "At full tables and in practice, each Lifelike seat takes one of six cardroom personas (TAG Regular, LAG Action, Tricky/Trap, Gritty Hero-Caller, Tight-Passive or Loose-Splashy) with a short display name held for the session so you can build reads on individual seats. Every Lifelike seat always wears the Bot badge and never poses as a person.",
        "Within a single table session, Lifelike keeps strictly in-memory public table reads (such as repeated open-shoves, VPIP, PFR and shown showdowns — never hidden cards, never saved to the database and never shared across tables) to adjust like a sharp regular while staying safely bounded against traps.",
    ]

    /// Path in the repository to `RiverMind Lifelike`'s published Pareto, persona and session-read evaluation (D-7).
    public static let lifelikeReportPath = "docs/evaluations/pikl-lifelike-pareto.md"

    /// Path in the repository to coherent `RiverMind Easy` and `RiverMind Medium`'s published evaluation (P10.2, D-7).
    public static let easyMediumReportPath = "docs/evaluations/easy-medium-v2.md"

    /// Honest explanation of RiverMind Hard's exploitability-bounded in-memory session adaptation (P9.15, D-7).
    public static let hardAdaptationAbout =
        "In heads-up play, RiverMind Hard also runs exploitability-bounded online session adaptation strictly in memory for the current table (observing only public actions and shown showdowns — never hidden cards, never saved to the database and reset when a seat changes or the table closes). It stays strictly dormant against balanced play, widens cleanly against repeated open-shoves or extreme leaks, and is bounded against trap-switchers."

    /// Path in the repository to RiverMind Hard's published safe session-adaptation evaluation (P9.15, D-7).
    public static let hardAdaptationReportPath = "docs/evaluations/p9-15-safe-adaptation.md"

    /// The repository the published reports are read from.
    public static let repository = "https://github.com/dunamismax/rivermind-poker/blob/main"

    /// A published report's page, from the path the config gives (`docs/evaluations/….md`).
    public static func reportURL(_ path: String) -> URL? {
        guard path.hasPrefix("docs/"), !path.contains("..") else { return nil }
        return URL(string: "\(repository)/\(path)")
    }
}
