// The words for Sit & Go tournaments (P11.6): a port of web/src/lib/nl/tournament.ts,
// held to the same sentences by TournamentWordsTests.swift and tournament.spec.ts. A
// change to either side lands in both in the same commit. Play money only (D-1).

import Foundation

public enum TournamentWords {
    public static let note =
        "A Sit & Go: everyone starts with the same tournament chips and the blinds go up every few minutes until one player has them all. The buy-in and prizes are play chips."
    public static let fillNote =
        "Starting early fills the empty seats with these bots; they are labelled, and a place a bot takes pays nothing."
    public static let leaveNote =
        "Leaving a tournament under way forfeits your seat; sitting out keeps it, folding for you."
    public static let boardTitle = "Tournaments"
    public static let boardNote =
        "Prizes less entries in play chips, then wins. Free tournaments count their places alone."
    public static let boardEmpty = "No accounts have played a tournament in this period."
    public static let boardUnlisted =
        "Only accounts with a username are listed; guests and hidden accounts never are."

    static func commas(_ n: Int) -> String { ConfigResponse.chips(n) }

    /// Signed comma-formatted play chips (`+1,200`, `0`, `-500`).
    public static func signed(_ n: Int) -> String { n > 0 ? "+\(commas(n))" : commas(n) }

    /// A player's tournament leaderboard summary line (`2 of 5 won`).
    public static func boardRecord(wins: Int, played: Int) -> String { "\(wins) of \(played) won" }

    /// 1st, 2nd, 3rd, 4th…
    public static func ordinal(_ n: Int) -> String {
        let tens = n % 100
        if tens >= 11 && tens <= 13 { return "\(n)th" }
        switch n % 10 {
        case 1: return "\(n)st"
        case 2: return "\(n)nd"
        case 3: return "\(n)rd"
        default: return "\(n)th"
        }
    }

    public static func blinds(_ small: Int, _ big: Int, _ ante: Int) -> String {
        ante > 0
            ? "\(commas(small))/\(commas(big)) ante \(commas(ante))" : "\(commas(small))/\(commas(big))"
    }

    /// Minutes and seconds left until `at`, as m:ss.
    public static func clock(_ at: Double, now: Double) -> String {
        let left = max(0, Int((at - now).rounded(.up)))
        let seconds = left % 60
        return "\(left / 60):\(seconds < 10 ? "0" : "")\(seconds)"
    }

    /// The first line about a tournament: where it stands.
    public static func status(_ info: TournamentInfo) -> String {
        let mtt = info.kind == .mtt
        switch info.status {
        case .registering:
            return mtt
                ? "Registering · \(info.entrants) of \(info.field ?? info.entrants) players"
                : "Registering · \(info.entrants) of \(info.seats) seats taken"
        case .running:
            let count = info.tables ?? 0
            let tables = mtt && count > 0 ? " at \(count) \(count == 1 ? "table" : "tables")" : ""
            return "Level \(info.level) · \(blinds(info.smallBlind, info.bigBlind, info.ante)) · \(info.left) of \(info.entrants) left\(tables)"
        case .finished:
            return "Finished"
        default:
            return "Cancelled: every entry was given back"
        }
    }

    /// When the blinds next go up, or nil.
    public static func nextLevel(_ info: TournamentInfo, now: Double) -> String? {
        guard info.status == .running, let next = info.next, let at = info.nextLevelAt else { return nil }
        return "Next \(blinds(next.smallBlind, next.bigBlind, next.ante)) in \(clock(at, now: now))"
    }

    /// The buy-in and what it pays.
    public static func prize(_ info: TournamentInfo) -> String {
        if info.buyIn == 0 { return "Free entry · plays for places, not chips" }
        let paid =
            info.payouts.isEmpty
            ? "set at the start"
            : info.payouts.enumerated().map { "\(ordinal($0.offset + 1)) \(commas($0.element))" }
                .joined(separator: ", ")
        return "Buy-in \(commas(info.buyIn)) · pool \(commas(info.pool)) · pays \(paid)"
    }

    /// A place, as the results list it.
    public static func place(_ place: TournamentPlace) -> String {
        let who = place.you ? "\(place.name) (you)" : place.name
        let prize = place.prize > 0 ? " · \(commas(place.prize)) chips" : ""
        return "\(ordinal(place.place)) \(who)\(prize)"
    }

    /// What the viewer finished, once they have a place.
    public static func yourResult(_ info: TournamentInfo) -> String? {
        guard let mine = info.places.first(where: \.you) else { return nil }
        if mine.place == 1 { return mine.prize > 0 ? "You won \(commas(mine.prize)) chips!" : "You won!" }
        let prize = mine.prize > 0 ? ", winning \(commas(mine.prize)) chips" : ""
        return "You finished \(ordinal(mine.place)) of \(info.entrants)\(prize)."
    }

    public enum LobbyAction: String, Sendable { case register, open, watch, registered }

    /// The lobby's button for a tournament, by where it stands and the viewer's place in it.
    public static func lobbyAction(_ table: TableSummary) -> LobbyAction {
        if let info = table.tournament, info.kind == .mtt {
            if info.status == .registering {
                return table.seated ? .registered : table.freeSeats > 0 ? .register : .watch
            }
            return table.seated && info.yourTable != nil ? .open : .watch
        }
        if table.seated { return .open }
        return table.tournament?.status == .registering && table.freeSeats > 0 ? .register : .watch
    }

    /// A buy-in choice's label.
    public static func buyIn(_ chips: Int) -> String { chips == 0 ? "Free" : "\(commas(chips)) chips" }

    /// A level length's label.
    public static func speed(_ seconds: Int) -> String {
        seconds <= 180 ? "Turbo · \(seconds / 60)-minute levels" : "Regular · \(seconds / 60)-minute levels"
    }

    /// Whether the host may start now: two players, counting the bots that would fill the seats.
    public static func canStart(_ info: TournamentInfo) -> Bool {
        guard info.status == .registering, info.host else { return false }
        if info.kind == .mtt { return info.fill != nil || info.entrants >= 2 }
        return info.entrants + (info.fill != nil ? info.seats - info.entrants : 0) >= 2
    }

    /// The table a player following a tournament should be at, if not the one shown (MTT moves).
    public static func tableToFollow(_ info: TournamentInfo?, shown: String) -> String? {
        guard let yours = info?.yourTable, yours != shown else { return nil }
        return yours
    }

    /// A field size's label for an MTT.
    public static func field(_ players: Int, seats: Int) -> String {
        let tables = (players + seats - 1) / seats
        return "\(players) players · \(tables) tables of \(seats)"
    }

    /// The table's button for its tournament.
    public static func tag(_ info: TournamentInfo) -> String {
        switch info.status {
        case .registering: return "Sit & Go · \(info.entrants)/\(info.seats)"
        case .running where info.kind == .mtt:
            let count = info.tables ?? 1
            return "Level \(info.level) · \(count) \(count == 1 ? "table" : "tables")"
        case .running: return "Level \(info.level)"
        default: return "Results"
        }
    }

    /// A player's tournament record in one line, or nil before their first (`trophiesLine` in tournament.ts).
    public static func trophies(_ t: TournamentTrophies?) -> String? {
        guard let t, t.played > 0 else { return nil }
        return "Tournaments: \(t.played) played, \(t.wins) \(t.wins == 1 ? "win" : "wins"), \(t.cashes) in the money, prizes less entries \(signed(t.net))"
    }
}
