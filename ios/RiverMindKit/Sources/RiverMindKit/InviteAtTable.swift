import Foundation

/// An invite opened while the app is at a table (P6A.3): what the card over the table says
/// and offers. An invite opened in the lobby is the lobby's (`InviteSection`), as the page
/// has it; the page has no card over a table, since opening a link reloads it into the lobby.
public enum InviteAtTable {
    /// What the card offers.
    public enum Offer: Sendable, Hashable {
        /// The invite is being read.
        case reading
        /// It could not be read: closed, expired or unknown, in the server's words.
        case unusable(String)
        /// It is for the table the guest is seated at already.
        case here
        /// The guest is in line at the invited table, at this place.
        case waiting(Int)
        /// A seat (or, when `full`, a place in line) at the invited table, which leaving takes.
        /// `short` says why the wallet cannot cover its buy-in, when it cannot.
        case join(full: Bool, short: String?)
    }

    public static func offer(_ invite: LobbyModel.InviteState, at view: TableView?, balance: Int?) -> Offer {
        if let error = invite.error { return .unusable(error) }
        guard let listed = invite.table else { return .reading }
        if let view, view.tableID == listed.tableID, view.you.seat != nil { return .here }
        if let position = listed.waitlistPosition { return .waiting(position) }
        let room = LobbyWords.hasRoom(listed) || listed.hold != nil
        return .join(full: !room, short: room ? LobbyWords.inviteShort(listed, balance: balance) : nil)
    }

    /// The invited table's size and room, under its stakes.
    public static func seatsLine(_ t: TableSummary) -> String {
        let room = t.freeSeats + t.botSeats
        let free = room == 0 ? "full" : "\(room) free"
        return "\(t.seatCount) seats, \(free)."
    }

    /// The chips the viewer has put into the hand under way (its posts and its actions),
    /// or nil when they are in no hand: not seated, not dealt in, folded or between hands.
    public static func inPot(_ view: TableView) -> Int? {
        guard TableWords.inHand(view), let seat = view.you.seat, let me = TableWords.me(view), let hand = view.hand,
              me.inHand, !me.folded
        else { return nil }
        let posted = hand.posts.filter { $0.seat == seat }.reduce(0) { $0 + $1.amount }
        let acted = hand.actions.filter { $0.seat == seat }.reduce(0) { $0 + $1.added }
        return posted + acted
    }

    /// What leaving the table now costs, said before the guest chooses: nil when they are in
    /// no hand. Leaving in a hand folds it at the guest's turn (`Table.leave`), so what they
    /// have put in stays in the pot; an all-in hand is played out to the end without them.
    public static func leaveCost(_ view: TableView?) -> String? {
        guard let view, let chips = inPot(view), let me = TableWords.me(view) else { return nil }
        let practice = view.practice == true
        if me.allIn {
            return practice
                ? "You are all in here: the hand is played out without you."
                : "You are all in here: the hand is played out without you, and what you win goes to your wallet."
        }
        if practice { return "You are in a hand here: leaving folds it." }
        let put = chips == 0 ? "" : ", and the \(ConfigResponse.chips(chips)) play chips you have put in stay in the pot"
        return "You are in a hand here: leaving folds it\(put). The rest of your stack goes back to your wallet."
    }
}
