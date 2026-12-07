// Bet sizing and the hand log's wording for the no-limit table: a port of
// web/src/lib/nl/bet.ts, held to it by `pnpm ios:fixtures`
// (DisplayParityTests.swift). Amounts are street totals, as the protocol's
// `min_to` and `max_to` are: "raise to 600" means the seat's bet on this street
// becomes 600.
//
// On anything the page renders as `undefined` (a field a newer server leaves
// out, an action this build does not know), the app says something plain
// instead; on everything else it says exactly what the page says.

import Foundation

public struct BetPreset: Sendable, Hashable, Decodable {
    public var label: String
    public var amount: Int
}

public enum Bet {
    /// Keeps an amount inside the legal range, as a whole number of chips.
    public static func clamp(_ amount: Double, _ legal: Legal) -> Int {
        guard amount.isFinite else { return legal.minTo }
        return Int(min(Double(legal.maxTo), max(Double(legal.minTo), amount.rounded(.down))))
    }

    /// The street total for a bet or raise of `fraction` of the pot. The pot counts the
    /// call first, as card rooms do: facing 100 into a pot of 250, a pot-sized raise is
    /// to 100 + (250 + 100) = 450.
    public static func potFraction(_ fraction: Double, _ legal: Legal, currentBet: Int, pot: Int) -> Double {
        Double(currentBet) + fraction * Double(pot + legal.call)
    }

    public static func potFraction(_ fraction: Double, _ legal: Legal, _ hand: HandInfo) -> Double {
        potFraction(fraction, legal, currentBet: hand.currentBet, pot: hand.pot)
    }

    /// Minimum, ½ pot, ¾ pot, pot and all-in, clamped to the legal range.
    public static func presets(_ legal: Legal, currentBet: Int, pot: Int) -> [BetPreset] {
        guard legal.raiseKind != nil else { return [] }
        func sized(_ label: String, _ fraction: Double) -> BetPreset {
            BetPreset(label: label, amount: clamp(potFraction(fraction, legal, currentBet: currentBet, pot: pot), legal))
        }
        return [
            BetPreset(label: "Min", amount: legal.minTo),
            sized("½ pot", 0.5),
            sized("¾ pot", 0.75),
            sized("Pot", 1),
            BetPreset(label: "All-in", amount: legal.maxTo),
        ]
    }

    public static func presets(_ legal: Legal, _ hand: HandInfo) -> [BetPreset] {
        presets(legal, currentBet: hand.currentBet, pot: hand.pot)
    }

    /// The text of the button that bets or raises to `amount`.
    public static func raiseLabel(_ legal: Legal, _ amount: Int) -> String {
        let allIn = amount >= legal.maxTo ? " (all-in)" : ""
        return legal.raiseKind == .bet ? "Bet \(amount)\(allIn)" : "Raise to \(amount)\(allIn)"
    }

    /// The text of the check or call button.
    public static func callLabel(_ legal: Legal) -> String {
        legal.canCheck ? "Check" : "Call \(legal.call)"
    }

    static func verb(_ action: ActionKind) -> String {
        switch action {
        case .fold: "folds"
        case .check: "checks"
        case .call: "calls"
        case .bet: "bets"
        case .raise: "raises to"
        default: action.rawValue.replacingOccurrences(of: "_", with: " ")
        }
    }

    /// One line for the hand log, or nil for events that need no line.
    public static func describe(_ event: TableEvent, nameOf: (Int) -> String) -> String? {
        let who = event.seat.map(nameOf) ?? ""
        let seatNumber = (event.seat ?? 0) + 1
        switch event.kind {
        case .handStarted:
            return "Hand #\(event.handNo ?? 0) · \(who) has the button"
        case .action:
            let action = event.action ?? .check
            let amount = action == .call ? (event.added ?? 0) : (event.amount ?? 0)
            let tail = action == .fold || action == .check ? "" : " \(amount)"
            return "\(who) \(verb(action))\(tail)\(event.allIn == true ? " and is all-in" : "")"
        case .board:
            return "\(event.street == .flop ? "Flop" : event.street == .turn ? "Turn" : "River") dealt"
        case .timedOut:
            return "\(who) ran out of time"
        case .seated:
            return "\(event.name ?? who) sits down with \(event.amount ?? 0)"
        case .left:
            return "\(who) leaves"
        case .satOut:
            return event.reason == "away" ? "\(who) is away and sits out" : "\(who) sits out"
        case .satIn:
            return "\(who) is back"
        case .rebought:
            return "\(who) adds \(event.amount ?? 0)"
        case .rebuyDropped:
            return "\(who)’s rebuy of \(event.amount ?? 0) no longer fits and goes back to the wallet"
        case .disconnected:
            return "\(who) disconnected"
        case .connected:
            return "\(who) reconnected"
        case .reserved:
            return "Seat \(seatNumber) is held for \(event.name ?? "a player")"
        case .reservationEnded:
            return event.reason == "expired" ? "The hold on seat \(seatNumber) ran out" : nil
        case .cardsShown:
            if let cards = event.cards, !cards.isEmpty {
                return "\(who) shows \(cards.map(Wording.shortCard).joined(separator: " "))"
            }
            return "\(who) shows their cards"
        case .cardsMucked:
            return "\(who) mucks"
        case .eliminated:
            let name = event.name ?? who
            return event.reason == "left"
                ? "\(name) leaves the tournament" : "\(name) is out of the tournament"
        case .level:
            let ante = (event.count ?? 0) > 0 ? " ante \(event.count ?? 0)" : ""
            return "Blinds go up to \(event.added ?? 0)/\(event.amount ?? 0)\(ante)"
        default:
            return nil
        }
    }

    /// One line for each pot of a settled hand, under the table: "Ann wins 300",
    /// "Ann and Bob split 600 (main pot)", "Cy wins 200 (side pot)".
    public static func potLines(_ result: HandResult, nameOf: (Int) -> String) -> [String] {
        result.pots.enumerated().map { i, pot in
            let names = pot.winners.map(nameOf).joined(separator: " and ")
            let verb = pot.winners.count > 1 ? "split" : "wins"
            let which = result.pots.count > 1 ? (i == 0 ? " (main pot)" : " (side pot)") : ""
            return "\(names) \(verb) \(pot.amount)\(which)"
        }
    }

    /// Pot lines formatted in either chips (exact parity) or Big Blinds (P13.1).
    public static func potLines(
        _ result: HandResult, bigBlind: Int, inBB: Bool, nameOf: (Int) -> String
    ) -> [String] {
        guard inBB else { return potLines(result, nameOf: nameOf) }
        return result.pots.enumerated().map { i, pot in
            let names = pot.winners.map(nameOf).joined(separator: " and ")
            let verb = pot.winners.count > 1 ? "split" : "wins"
            let which = result.pots.count > 1 ? (i == 0 ? " (main pot)" : " (side pot)") : ""
            return "\(names) \(verb) \(ChipFormat.bb(pot.amount, bigBlind: bigBlind))\(which)"
        }
    }

    // MARK: - P13.1 Display-in-BB labels, street-aware presets & smart BB slider

    /// Call/check button label in chips or Big Blinds (P13.1).
    public static func callLabel(_ legal: Legal, bigBlind: Int, inBB: Bool) -> String {
        guard inBB, !legal.canCheck else { return callLabel(legal) }
        return "Call \(ChipFormat.bb(legal.call, bigBlind: bigBlind))"
    }

    /// Bet/raise button label in chips or Big Blinds (P13.1).
    public static func raiseLabel(_ legal: Legal, _ amount: Int, bigBlind: Int, inBB: Bool) -> String {
        guard inBB else { return raiseLabel(legal, amount) }
        let allIn = amount >= legal.maxTo ? " (all-in)" : ""
        let formatted = ChipFormat.bb(amount, bigBlind: bigBlind)
        return legal.raiseKind == .bet ? "Bet \(formatted)\(allIn)" : "Raise to \(formatted)\(allIn)"
    }

    /// Street-aware customizable bet presets with zero duplicate clamped buttons (P13.1).
    /// Preflop unopened pots offer BB open multipliers (`2×`, `2.5×`, `3×`, `4× BB`); facing a
    /// preflop raise offers 3-bet sizing (`2.5×`, `3×`, `Pot`); postflop offers pot fractions
    /// (`⅓`, `½`, `¾`, `Pot`, `1.25×`) plus `All-in`.
    public static func streetPresets(
        _ legal: Legal,
        hand: HandInfo,
        bigBlind: Int,
        preflopBBs: [Double] = Preferences.defaultPreflopPresets,
        postflopFractions: [Double] = Preferences.defaultPostflopPresets
    ) -> [BetPreset] {
        guard legal.raiseKind != nil, legal.maxTo >= legal.minTo else { return [] }
        let bb = max(1, bigBlind)
        var candidates: [BetPreset] = []

        if hand.street == .preFlop {
            if hand.currentBet <= bb {
                // Unopened preflop pot: BB multipliers (e.g. 2×, 2.5×, 3×, 4× BB).
                for mult in preflopBBs {
                    let raw = (mult * Double(bb)).rounded()
                    candidates.append(
                        BetPreset(label: preflopMultiplierLabel(mult), amount: clamp(raw, legal)))
                }
            } else {
                // Facing a raise preflop (3-bet / 4-bet): raise-multiple & pot sizes.
                let threeBetCandidates: [(String, Double)] = [
                    ("2.5×", Double(hand.currentBet) * 2.5),
                    ("3×", Double(hand.currentBet) * 3.0),
                    ("Pot", potFraction(1.0, legal, currentBet: hand.currentBet, pot: hand.pot)),
                ]
                for (label, raw) in threeBetCandidates {
                    candidates.append(BetPreset(label: label, amount: clamp(raw, legal)))
                }
            }
        } else {
            // Postflop: pot fractions (default ⅓, ½, ¾, Pot, 1.25×).
            for fraction in postflopFractions {
                let raw = potFraction(fraction, legal, currentBet: hand.currentBet, pot: hand.pot)
                candidates.append(
                    BetPreset(label: postflopFractionLabel(fraction), amount: clamp(raw, legal)))
            }
        }

        // Deduplicate clamped amounts, reserving `legal.maxTo` for the explicit "All-in" pill.
        var result: [BetPreset] = []
        var seen = Set<Int>()
        for preset in candidates {
            guard preset.amount >= legal.minTo, preset.amount < legal.maxTo else { continue }
            if seen.insert(preset.amount).inserted {
                result.append(preset)
            }
        }
        // Keep at most 5 sized presets before All-in so the row fits comfortably on 375 pt phones.
        if result.count > 5 { result = Array(result.prefix(5)) }
        if result.isEmpty && legal.minTo < legal.maxTo {
            result.append(BetPreset(label: "Min", amount: legal.minTo))
            seen.insert(legal.minTo)
        }
        if !seen.contains(legal.maxTo) {
            result.append(BetPreset(label: "All-in", amount: legal.maxTo))
        }
        return result
    }

    /// Snaps a slider value to clean big-blind increments while preserving exact `minTo` / `maxTo`.
    public static func snapToBigBlind(_ value: Double, legal: Legal, bigBlind: Int) -> Int {
        guard value.isFinite else { return legal.minTo }
        let span = legal.maxTo - legal.minTo
        guard span > 0 else { return legal.minTo }
        let bb = max(1, bigBlind)
        let edgeSnap = Double(bb) * 0.25
        if value <= Double(legal.minTo) + edgeSnap { return legal.minTo }
        if value >= Double(legal.maxTo) - edgeSnap { return legal.maxTo }
        guard bb > 1, span >= bb * 2 else {
            return clamp(value.rounded(), legal)
        }
        let step = span <= bb * 10 ? max(1, bb / 2) : bb
        let snapped = (value / Double(step)).rounded() * Double(step)
        return clamp(snapped, legal)
    }

    public static func preflopMultiplierLabel(_ mult: Double) -> String {
        let rounded = (mult * 10).rounded() / 10
        if abs(rounded - rounded.rounded()) < 1e-9 {
            return "\(Int(rounded.rounded()))×"
        }
        return "\(Faces.toFixed(rounded, 1))×"
    }

    public static func postflopFractionLabel(_ fraction: Double) -> String {
        let rounded = (fraction * 100).rounded() / 100
        if abs(rounded - 0.33) < 0.015 { return "⅓" }
        if abs(rounded - 0.5) < 0.015 { return "½" }
        if abs(rounded - 0.67) < 0.015 { return "⅔" }
        if abs(rounded - 0.75) < 0.015 { return "¾" }
        if abs(rounded - 1.0) < 0.015 { return "Pot" }
        if abs(rounded - 1.25) < 0.015 { return "1.25×" }
        if abs(rounded - 1.5) < 0.015 { return "1.5×" }
        if abs(rounded - 2.0) < 0.015 { return "2×" }
        if rounded > 1.0 {
            return "\(Faces.toFixed(rounded, 2).replacingOccurrences(of: #"0+$"#, with: "", options: .regularExpression))×"
        }
        return "\(Int((rounded * 100).rounded()))%"
    }
}

/// Formatting chips as either raw chip counts or Big Blinds (e.g. `42.5 BB`, P13.1).
public enum ChipFormat {
    /// Formats `chips` as a Big Blind quantity (e.g., `"42.5 BB"`, `"100 BB"`, `"0 BB"`).
    public static func bb(_ chips: Int, bigBlind: Int) -> String {
        guard bigBlind > 0 else { return ConfigResponse.chips(chips) }
        return "\(bbNumber(chips, bigBlind: bigBlind)) BB"
    }

    /// Formats the numeric part of a BB amount without the `" BB"` suffix.
    public static func bbNumber(_ chips: Int, bigBlind: Int) -> String {
        guard bigBlind > 0 else { return ConfigResponse.chips(chips) }
        let value = Double(chips) / Double(bigBlind)
        let rounded = (value * 10).rounded() / 10
        if abs(rounded - rounded.rounded()) < 1e-9 {
            return ConfigResponse.chips(Int(rounded.rounded()))
        }
        return Faces.toFixed(rounded, 1)
    }

    /// Formats `chips` in BB when `inBB` is true, or as grouped chips otherwise.
    public static func amount(_ chips: Int, bigBlind: Int, inBB: Bool) -> String {
        inBB ? bb(chips, bigBlind: bigBlind) : ConfigResponse.chips(chips)
    }

    /// Formats a signed net amount (`+1,200` / `-300` or `+12 BB` / `-3 BB`).
    public static func signed(_ chips: Int, bigBlind: Int, inBB: Bool) -> String {
        guard inBB else { return HandWords.signed(chips) }
        if chips > 0 { return "+\(bb(chips, bigBlind: bigBlind))" }
        if chips < 0 { return "-\(bb(-chips, bigBlind: bigBlind))" }
        return "0 BB"
    }

    /// Formats blinds (and optional ante) in chips (`"50/100"`) or BB (`"0.5/1 BB"`).
    public static func blinds(small: Int, big: Int, ante: Int = 0, inBB: Bool) -> String {
        if inBB && big > 0 {
            let base = "\(bbNumber(small, bigBlind: big))/1 BB"
            return ante > 0 ? "\(base) (\(bb(ante, bigBlind: big)))" : base
        }
        let base = "\(small)/\(big)"
        return ante > 0 ? "\(base) (\(ante))" : base
    }
}
