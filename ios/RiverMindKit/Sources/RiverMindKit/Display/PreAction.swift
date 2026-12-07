// Acting ahead of the turn (P6.5): while another seat acts, a guest still in the hand may
// choose “Check/fold” or “Call any”, and the app takes that action for them as soon as
// their turn comes, once, for this hand alone. A port of web/src/lib/nl/preaction.ts,
// held to it by `pnpm ios:fixtures` (DisplayParityTests.swift). A change to either side
// lands in both in the same commit.

import Foundation

public enum PreAction: String, CaseIterable, Sendable, Hashable, Codable {
    case checkFold = "check-fold"
    case callAny = "call-any"

    public var text: String {
        switch self {
        case .checkFold: "Check/fold"
        case .callAny: "Call any"
        }
    }

    public var hint: String {
        switch self {
        case .checkFold: "Check if you can, or else fold, when your turn comes"
        case .callAny: "Check if you can, or else call whatever has been bet, when your turn comes"
        }
    }

    /// The action this choice takes once the turn has come, with these legal actions.
    public func move(_ legal: Legal) -> ActionKind {
        if legal.canCheck { return .check }
        return self == .checkFold ? .fold : .call
    }

    /// Whether the guest may choose an action ahead of their turn: the hand is under way,
    /// they hold cards in it with chips behind, and the table waits on someone else.
    public static func offered(_ view: TableView) -> Bool {
        guard let seat = view.you.seat, let hand = view.hand, hand.result == nil,
              let me = TableWords.me(view), me.inHand, !me.folded, !me.allIn, me.hasCards,
              let turn = view.turn
        else { return false }
        return turn.seat != seat
    }
}

/// The table's keys (P6.5) and voice's (P4C.6), as the settings list them: a port of
/// web/src/lib/nl/shortcuts.ts. With a hardware keyboard (P5D.12) F folds, C checks or
/// calls, R bets or raises the amount shown and 1 to 5 pick a size, on the guest's turn.
public enum TableKeys {
    public struct Shortcut: Codable, Sendable, Hashable {
        public let keys: String
        public let text: String
    }

    public static let shortcuts: [Shortcut] = [
        Shortcut(keys: "F", text: "Fold"),
        Shortcut(keys: "C", text: "Check or call"),
        Shortcut(keys: "R", text: "Bet or raise the amount shown"),
        Shortcut(keys: "1 to 5", text: "Choose a bet size: the minimum, ½ pot, ¾ pot, pot or all-in"),
        Shortcut(keys: "M", text: "Mute or unmute yourself in voice"),
        Shortcut(keys: "D", text: "Deafen or undeafen yourself in voice"),
        Shortcut(keys: "V", text: "Hold to talk, with push to talk on"),
    ]
}

/// The box ticked ahead of the turn, as NlTable.svelte keeps it: one at a time, for the
/// hand it was ticked in, and used once, on the guest's next turn.
public struct AheadOfTurn: Sendable, Hashable {
    public private(set) var choice: PreAction?
    private var hand: Int?
    private var taken: Int?

    public init() {}

    /// A box ticked or cleared; ticking one clears the other.
    public mutating func choose(_ choice: PreAction, _ on: Bool, in view: TableView?) {
        self.choice = on ? choice : self.choice == choice ? nil : self.choice
        hand = view?.hand?.handNo
    }

    /// Forget a choice whose hand has ended.
    public mutating func follow(_ view: TableView?) {
        if choice != nil && view?.hand?.handNo != hand { choice = nil }
    }

    /// The action the ticked box takes now that the guest's turn has come, used once: nil
    /// when nothing is ticked for this hand, it is not the guest's turn, or this turn was
    /// already taken.
    public mutating func due(_ view: TableView) -> ActionKind? {
        follow(view)
        guard TableWords.myTurn(view), let legal = view.you.legal, let turn = view.turn, turn.seq != taken,
              let choice
        else { return nil }
        taken = turn.seq
        self.choice = nil
        return choice.move(legal)
    }
}

// MARK: - P13.1 Safer pre-actions

/// Expanded pre-actions (P13.1): `Check/fold`, `Check` (auto-cancels if bet into), `Fold`,
/// `Call <exact amount>` (auto-cancels if a raise increases the price), and explicit `Call any`.
public enum TablePreAction: Sendable, Hashable {
    case checkFold
    case check
    case fold
    case callExact(Int)
    case callAny

    public var id: String {
        switch self {
        case .checkFold: "check-fold"
        case .check: "check"
        case .fold: "fold"
        case .callExact: "call-exact"
        case .callAny: "call-any"
        }
    }

    public func label(bigBlind: Int, inBB: Bool) -> String {
        switch self {
        case .checkFold: "Check/fold"
        case .check: "Check"
        case .fold: "Fold"
        case let .callExact(amount): "Call \(ChipFormat.amount(amount, bigBlind: bigBlind, inBB: inBB))"
        case .callAny: "Call any"
        }
    }

    public var hint: String {
        switch self {
        case .checkFold: "Check if you can, or else fold, when your turn comes"
        case .check: "Check when your turn comes; cancels automatically if someone bets"
        case .fold: "Fold when your turn comes"
        case .callExact: "Call this exact amount when your turn comes; cancels automatically if raised"
        case .callAny: "Check if you can, or else call whatever has been bet, when your turn comes"
        }
    }

    /// Resolves the action to send on the viewer's turn, or `nil` if safety rules auto-cancel it.
    public func move(_ legal: Legal) -> ActionKind? {
        switch self {
        case .checkFold:
            return legal.canCheck ? .check : .fold
        case .check:
            return legal.canCheck ? .check : nil
        case .fold:
            return legal.canCheck ? .check : .fold
        case let .callExact(locked):
            if legal.canCheck { return .check }
            return legal.call <= locked ? .call : nil
        case .callAny:
            return legal.canCheck ? .check : .call
        }
    }
}

/// Safer pre-action state that auto-cancels `Check` when bet into and `Call <exact>` when raised.
public struct SmartAheadOfTurn: Sendable, Hashable {
    public private(set) var choice: TablePreAction?
    private var hand: Int?
    private var street: Street?
    private var taken: Int?

    public init() {}

    /// Amount the viewer currently faces to call (capped by their remaining stack).
    public static func currentCallPrice(in view: TableView) -> Int {
        guard let hand = view.hand, let me = TableWords.me(view) else { return 0 }
        let owed = max(0, hand.currentBet - me.bet)
        return min(owed, max(0, me.stack))
    }

    /// Context-appropriate pre-action buttons for the current table state.
    /// Always keeps `check-fold` and `call-any` accessible while exposing `check` when facing
    /// no bet and `fold` + `call <exact>` when facing a bet.
    public static func options(for view: TableView) -> [TablePreAction] {
        let price = currentCallPrice(in: view)
        if price == 0 {
            return [.checkFold, .check, .callAny]
        }
        return [.checkFold, .fold, .callExact(price), .callAny]
    }

    /// Toggle a pre-action choice; selecting one clears any other.
    public mutating func choose(_ next: TablePreAction, _ on: Bool, in view: TableView?) {
        if on {
            choice = next
            hand = view?.hand?.handNo
            street = view?.hand?.street
        } else if choice?.id == next.id {
            choice = nil
        }
    }

    /// Clears the pending choice when the hand/street changes or safety guards invalidate it.
    public mutating func follow(_ view: TableView?) {
        guard let choice else { return }
        guard let view, let currentHand = view.hand, currentHand.result == nil,
              currentHand.handNo == hand, currentHand.street == street
        else {
            self.choice = nil
            return
        }
        let price = Self.currentCallPrice(in: view)
        switch choice {
        case .check where price > 0:
            self.choice = nil
        case let .callExact(locked) where price > locked:
            self.choice = nil
        default:
            break
        }
    }

    /// Returns the action to send once the viewer's turn arrives, or `nil` if auto-cancelled.
    public mutating func due(_ view: TableView) -> ActionKind? {
        follow(view)
        guard TableWords.myTurn(view), let legal = view.you.legal, let turn = view.turn, turn.seq != taken,
              let choice
        else { return nil }
        taken = turn.seq
        self.choice = nil
        return choice.move(legal)
    }
}
