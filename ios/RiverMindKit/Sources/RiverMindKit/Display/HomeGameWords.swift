import Foundation

/// Pure-Swift formatting & eligibility helpers for P13.1 (`sit_out_next_bb`), P13.3 (auto-top-up,
/// 200 BB deep cash, cash antes, 30-min public rat-holing guard), and P14.1 (private host controls,
/// Run It Twice & Rabbit Hunting). Kept outside `TableWords`/`LobbyWords` so generated `display.json`
/// parity tests stay untouched.
public enum HomeGameWords {
    // MARK: - P13.1 Sit out next BB

    /// Cash tables only (hidden in practice and tournaments), when seated and not already sitting out.
    public static func canSitOutNextBB(_ view: TableView) -> Bool {
        guard view.practice != true, view.tournament == nil, TableWords.me(view) != nil else { return false }
        return !view.you.sittingOut && !view.you.sittingOutNext
    }

    // MARK: - P13.3 Auto-top-up, Deep Cash, Antes & Rat-holing

    /// Whether cash-table auto-top-up controls apply to this table.
    public static func isCashTable(_ view: TableView) -> Bool {
        view.practice != true && view.tournament == nil
    }

    /// Concise human-readable label for an `AutoRebuyMode`.
    public static func autoRebuyTitle(_ mode: AutoRebuyMode) -> String {
        switch mode {
        case .off: "Off"
        case .belowThreshold: "Below threshold"
        case .fullStack: "Full stack"
        default: mode.rawValue
        }
    }

    /// Short status pill summarizing an active auto-top-up configuration (nil when off).
    public static func autoRebuySummary(
        _ config: AutoRebuyConfig?, maxBuyIn: Int, bigBlind: Int, inBB: Bool
    ) -> String? {
        guard let config, config.mode != .off else { return nil }
        let target = config.target ?? maxBuyIn
        switch config.mode {
        case .fullStack:
            return "Auto → \(ChipFormat.amount(target, bigBlind: bigBlind, inBB: inBB))"
        case .belowThreshold:
            let thresh = config.threshold ?? min(maxBuyIn, bigBlind * 40)
            return "Auto < \(ChipFormat.amount(thresh, bigBlind: bigBlind, inBB: inBB)) → \(ChipFormat.amount(target, bigBlind: bigBlind, inBB: inBB))"
        default:
            return nil
        }
    }

    /// Effective minimum buy-in for this viewer, respecting the 30-minute public rat-holing guard.
    public static func effectiveMinBuyIn(_ view: TableView) -> Int {
        max(view.settings.minBuyIn, view.you.minBuyInForYou ?? 0)
    }

    /// Concise 30-minute public cash rat-holing notice when `minBuyInForYou` exceeds `minBuyIn`.
    public static func ratHoleNotice(_ view: TableView) -> String? {
        guard !view.isPrivate, view.practice != true, view.tournament == nil,
              let minForYou = view.you.minBuyInForYou, minForYou > view.settings.minBuyIn
        else { return nil }
        return "30-min return minimum: \(ConfigResponse.chips(minForYou)) play chips (your prior stack at this public table)."
    }

    /// Buy-in hint respecting the 30-minute public rat-holing floor when elevated.
    public static func effectiveBuyInHint(_ view: TableView) -> String {
        let floor = effectiveMinBuyIn(view)
        return "Buy in for \(ConfigResponse.chips(floor)) to \(ConfigResponse.chips(view.settings.maxBuyIn)) play chips."
    }

    /// Whether a listed cash table uses the 200 BB deep-stack tier.
    public static func isDeepStack(_ summary: TableSummary) -> Bool {
        summary.bigBlind > 0 && summary.maxBuyIn >= summary.bigBlind * 180
    }

    /// Stack-depth badge for a listed cash table (`"200 BB"` when deep, nil for standard).
    public static func depthBadge(_ summary: TableSummary) -> String? {
        isDeepStack(summary) ? "\(Int((Double(summary.maxBuyIn) / Double(max(1, summary.bigBlind))).rounded())) BB" : nil
    }

    /// Ante badge for a listed cash table (`"Ante 10"` when non-zero, nil otherwise).
    public static func anteBadge(_ summary: TableSummary) -> String? {
        guard let ante = summary.ante, ante > 0 else { return nil }
        return "Ante \(ConfigResponse.chips(ante))"
    }

    // MARK: - P14.1 Private Host Controls, Run It Twice & Rabbit Hunting

    /// True when the viewer is the active host of a private home-game table.
    public static func isPrivateHost(_ view: TableView) -> Bool {
        view.isPrivate && view.you.host == true
    }

    /// Active private house-rule badges (`Run It Twice`, `Rabbit Hunt`).
    public static func houseRuleBadges(_ settings: TableSettings) -> [String] {
        var badges: [String] = []
        if settings.allowRunItTwice == true { badges.append("Run It Twice") }
        if settings.allowRabbitHunt == true { badges.append("Rabbit Hunt") }
        return badges
    }

    /// Formatted pot winner lines per run when Run It Twice produced two boards (`result.runs`).
    public static func runItTwiceResultLines(
        _ runs: [HandRunResult], bigBlind: Int, inBB: Bool, nameOf: (Int) -> String
    ) -> [String] {
        runs.enumerated().map { index, run in
            let parts = run.pots.map { pot -> String in
                let names = pot.winners.map(nameOf).joined(separator: " & ")
                let verb = pot.winners.count > 1 ? "split" : "wins"
                let amount = ChipFormat.amount(pot.amount, bigBlind: bigBlind, inBB: inBB)
                return "\(names) \(verb) \(amount)"
            }
            let detail = parts.isEmpty ? "settled" : parts.joined(separator: ", ")
            return "Run \(index + 1): \(detail)"
        }
    }

    /// Human-readable street label for a Rabbit Hunt reveal.
    public static func rabbitHuntLabel(_ reveal: RabbitHuntReveal) -> String {
        let streetName: String
        switch reveal.street {
        case .flop: streetName = "Flop"
        case .turn: streetName = "Turn"
        case .river: streetName = "River"
        default: streetName = reveal.street.rawValue.capitalized
        }
        return "Rabbit · \(streetName)"
    }
}
