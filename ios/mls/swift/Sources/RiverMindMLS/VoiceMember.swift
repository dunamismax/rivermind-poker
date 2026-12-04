import Foundation
import RiverMindMLSCore

// One member's side of a table's voice MLS group, as the site's group.ts has
// it (docs/voice.md): the first person creates the group naming the voice
// service as its one external sender, everyone after joins by external commit,
// and the member whose turn it is commits the removals the service proposes.
// The MLS itself is mls-rs (../../src/lib.rs), held to ts-mls by
// `pnpm voice:mls`; this file only carries bytes across the C interface.

/// Who a leaf says it is: a player's public reference and the seat they hold.
public struct VoiceIdentity: Equatable, Hashable, Sendable {
    public var player: String
    public var seat: Int

    public init(player: String, seat: Int) {
        self.player = player
        self.seat = seat
    }

    var encoded: Data { Data("\(seat):\(player)".utf8) }

    /// group.ts's rule: `^(0|[1-9]\d{0,2}):(.{1,128})$`.
    init?(encoded: Data) {
        guard let text = String(data: encoded, encoding: .utf8),
              let colon = text.firstIndex(of: ":") else { return nil }
        let digits = text[..<colon]
        let player = String(text[text.index(after: colon)...])
        guard (1...3).contains(digits.count), digits.allSatisfy(\.isASCII), digits.allSatisfy(\.isNumber),
              digits.count == 1 || digits.first != "0", let seat = Int(digits),
              (1...128).contains(player.unicodeScalars.count) else { return nil }
        self.init(player: player, seat: seat)
    }
}

/// A leaf of the group, and who it says it is where it says so in this design's form.
public struct VoiceLeaf: Equatable, Sendable {
    public var leaf: Int
    public var identity: VoiceIdentity?

    public init(leaf: Int, identity: VoiceIdentity?) {
        self.leaf = leaf
        self.identity = identity
    }
}

/// What a received message did.
public enum VoiceReceived: Equatable, Sendable {
    /// The service proposed removals; every leaf now waiting to go.
    case proposal(removes: [Int])
    /// The group moved to a new epoch.
    case commit(epoch: UInt64)
    /// The commit removed this member, which stays at the old epoch for good.
    case removed
    /// Not something this design sends; nothing changed.
    case rejected(reason: String)
}

public struct VoiceMLSError: Error, Equatable, CustomStringConvertible {
    public var description: String
}

/// A candidate for the next epoch: the commit to send, the GroupInfo after it,
/// and the member as it will be once the service accepts the commit. Until it
/// does, the member it was made from stands.
public struct VoiceCandidate {
    public var commit: Data
    public var groupInfo: Data
    public var member: VoiceMember
}

public final class VoiceMember {
    private let handle: OpaquePointer

    private init(_ handle: OpaquePointer) {
        self.handle = handle
    }

    deinit {
        rm_member_free(handle)
    }

    /// The first person in voice makes the group and the GroupInfo the next will join from.
    public static func create(identity: VoiceIdentity, groupID: Data, service: Data) throws -> (member: VoiceMember, groupInfo: Data) {
        var member: OpaquePointer?
        var info = RmBytes()
        var error = RmBytes()
        let status = identity.encoded.withUnsafeBytes { who in
            groupID.withUnsafeBytes { group in
                service.withUnsafeBytes { key in
                    rm_member_create(who.typed, who.count, group.typed, group.count, key.typed, key.count, &member, &info, &error)
                }
            }
        }
        try check(status, error)
        return (VoiceMember(member!), take(info))
    }

    /// Join by external commit from the GroupInfo the service holds, which must
    /// name `service` as the group's only external sender.
    public static func join(identity: VoiceIdentity, groupInfo: Data, service: Data) throws -> VoiceCandidate {
        var candidate: OpaquePointer?
        var commit = RmBytes()
        var info = RmBytes()
        var error = RmBytes()
        let status = identity.encoded.withUnsafeBytes { who in
            groupInfo.withUnsafeBytes { group in
                service.withUnsafeBytes { key in
                    rm_member_join(who.typed, who.count, group.typed, group.count, key.typed, key.count,
                                   &candidate, &commit, &info, &error)
                }
            }
        }
        try check(status, error)
        return VoiceCandidate(commit: take(commit), groupInfo: take(info), member: VoiceMember(candidate!))
    }

    /// Commit the removals the service proposed. This member is unchanged.
    public func commit() throws -> VoiceCandidate {
        var candidate: OpaquePointer?
        var commit = RmBytes()
        var info = RmBytes()
        var error = RmBytes()
        try Self.check(rm_member_commit(handle, &candidate, &commit, &info, &error), error)
        return VoiceCandidate(commit: Self.take(commit), groupInfo: Self.take(info), member: VoiceMember(candidate!))
    }

    /// Apply a message the service passed on.
    public func receive(_ message: Data) -> VoiceReceived {
        var epoch: UInt64 = 0
        var removes = RmBytes()
        var reason = RmBytes()
        let kind = message.withUnsafeBytes { bytes in
            rm_member_receive(handle, bytes.typed, bytes.count, &epoch, &removes, &reason)
        }
        switch kind {
        case 1: return .proposal(removes: Self.leaves(Self.take(removes)))
        case 2: return .commit(epoch: epoch)
        case 3: return .removed
        default: return .rejected(reason: String(decoding: Self.take(reason), as: UTF8.self))
        }
    }

    public var epoch: UInt64 { rm_member_epoch(handle) }

    /// This member's leaf: the sender in its SFrame key ids.
    public var leaf: Int { Int(rm_member_leaf(handle)) }

    public var active: Bool { rm_member_active(handle) }

    /// How many members stand ahead of this one to commit the pending removals:
    /// 0 commits now; nil when there is nothing for this member to commit.
    public var commitRank: Int? {
        let rank = rm_member_commit_rank(handle)
        return rank < 0 ? nil : Int(rank)
    }

    /// The leaves the service proposed to remove that no commit has removed yet.
    public var pendingRemovals: [Int] { Self.leaves(Self.take(rm_member_pending(handle))) }

    /// Everyone in the group, from this member's own copy of the tree.
    public var roster: [VoiceLeaf] {
        let bytes = Self.take(rm_member_roster(handle))
        var leaves: [VoiceLeaf] = []
        var at = bytes.startIndex
        while at + 8 <= bytes.endIndex {
            let leaf = Self.u32(bytes, at)
            let length = Int(Self.u32(bytes, at + 4))
            let who = bytes[(at + 8)..<(at + 8 + length)]
            leaves.append(VoiceLeaf(leaf: Int(leaf), identity: length == 0 ? nil : VoiceIdentity(encoded: Data(who))))
            at += 8 + length
        }
        return leaves
    }

    /// This epoch's SFrame base key (RFC 9605 section 5.2), 16 bytes.
    public func baseKey() throws -> Data {
        var key = RmBytes()
        var error = RmBytes()
        try Self.check(rm_member_base_key(handle, &key, &error), error)
        return Self.take(key)
    }

    /// What every member of this epoch holds: the voice code is made from it.
    public func authenticator() throws -> Data {
        var value = RmBytes()
        var error = RmBytes()
        try Self.check(rm_member_authenticator(handle, &value, &error), error)
        return Self.take(value)
    }

    // MARK: Bytes across the interface

    private static func take(_ bytes: RmBytes) -> Data {
        defer { rm_bytes_free(bytes) }
        guard let pointer = bytes.ptr, bytes.len > 0 else { return Data() }
        return Data(bytes: pointer, count: bytes.len)
    }

    private static func check(_ status: Int32, _ error: RmBytes) throws {
        if status != 0 {
            throw VoiceMLSError(description: String(decoding: take(error), as: UTF8.self))
        }
    }

    private static func u32(_ bytes: Data, _ at: Data.Index) -> UInt32 {
        (0..<4).reduce(UInt32(0)) { value, byte in value | UInt32(bytes[at + byte]) << (8 * UInt32(byte)) }
    }

    private static func leaves(_ bytes: Data) -> [Int] {
        stride(from: bytes.startIndex, to: bytes.endIndex - 3, by: 4).map { Int(u32(bytes, $0)) }
    }
}

private extension UnsafeRawBufferPointer {
    var typed: UnsafePointer<UInt8>? { baseAddress?.assumingMemoryBound(to: UInt8.self) }
}
