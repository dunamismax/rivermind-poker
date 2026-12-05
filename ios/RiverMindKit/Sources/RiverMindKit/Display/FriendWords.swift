import Foundation

/// The words of friends, profiles and invites to tables (P11.4), ported from
/// `web/src/lib/nl/friends.ts` and held to it by the display fixture.
public enum FriendWords {
    public struct Action: Sendable, Hashable, Decodable {
        public enum Kind: String, Sendable, Hashable, Decodable { case add, accept, remove }
        public let label: String
        public let kind: Kind
    }

    public static let title = "Friends"
    public static let note =
        "Add friends by their username. Friends see whether you are on the site or at a table, and can invite you to theirs. Blocking someone ends a friendship."
    public static let none = "No friends yet. Add one by their username."
    public static let invitesTitle = "Invites to tables"
    public static let hidden = "This player keeps their profile to their friends."

    public static func presenceLabel(_ presence: Presence) -> String {
        switch presence {
        case .online: "On the site"
        case .playing: "At a table"
        default: "Away"
        }
    }

    /// What a row of the friend list says under the name.
    public static func friendLine(_ friend: Friend) -> String {
        if friend.status == .incoming { return "Asks to be your friend" }
        if friend.status == .outgoing { return "Waiting for them to accept" }
        let presence = friend.presence ?? .offline
        let where_ = presenceLabel(presence)
        guard presence == .playing else { return where_ }
        return friend.tableName.map { "\(where_): \($0)" } ?? "\(where_) (private)"
    }

    /// An invite to a friend's table, in words.
    public static func inviteText(_ invite: FriendInvite) -> String {
        let t = invite.table
        let blinds = "\(StatsWords.count(Double(t.smallBlind)))/\(StatsWords.count(Double(t.bigBlind)))"
        return "\(invite.from) invites you to \(t.name): \(t.seatCount) seats, blinds \(blinds)."
    }

    /// What two players have played together.
    public static func mutualLine(_ profile: PublicProfile) -> String? {
        if profile.you { return nil }
        if profile.mutualHands == 0 { return "You have not played a hand together yet." }
        let hands = "\(StatsWords.count(Double(profile.mutualHands))) hand\(profile.mutualHands == 1 ? "" : "s")"
        let tables = "\(StatsWords.count(Double(profile.mutualTables))) table\(profile.mutualTables == 1 ? "" : "s")"
        return "You have played \(hands) together, at \(tables)."
    }

    /// The button a profile offers, by how the two stand, or nil for none.
    public static func relationAction(_ profile: PublicProfile) -> Action? {
        if profile.you { return nil }
        switch profile.relation {
        case .some(.friends): return Action(label: "Remove friend", kind: .remove)
        case .some(.incoming): return Action(label: "Accept friend request", kind: .accept)
        case .some(.outgoing): return Action(label: "Cancel friend request", kind: .remove)
        default: return Action(label: "Add friend", kind: .add)
        }
    }
}
