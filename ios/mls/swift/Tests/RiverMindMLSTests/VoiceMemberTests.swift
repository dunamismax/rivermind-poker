import CryptoKit
import Foundation
import Testing
@testable import RiverMindMLS

// The C interface, through the Swift wrapper. That mls-rs and ts-mls agree is
// `pnpm voice:mls`'s to show; these check that the app's side carries every
// value across intact, on this Mac and in the iOS Simulator alike.
struct VoiceMemberTests {
    let service = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    let group = Data((0..<16).map { UInt8($0) })

    private func same(_ members: [VoiceMember]) throws {
        let first = members[0]
        for member in members {
            #expect(member.epoch == first.epoch)
            #expect(try member.authenticator() == first.authenticator())
            #expect(try member.baseKey() == first.baseKey())
            #expect(member.roster == first.roster)
            #expect(member.active)
        }
    }

    @Test func membersJoinAndAgree() throws {
        let alice = VoiceIdentity(player: "pub-alice", seat: 0)
        let (first, info) = try VoiceMember.create(identity: alice, groupID: group, service: service)
        #expect(first.epoch == 0)
        #expect(first.leaf == 0)
        #expect(first.roster == [VoiceLeaf(leaf: 0, identity: alice)])
        #expect(try first.baseKey().count == 16)

        let bob = VoiceIdentity(player: "pub-bob ♠", seat: 8)
        let joined = try VoiceMember.join(identity: bob, groupInfo: info, service: service)
        #expect(joined.member.epoch == 1)
        #expect(first.receive(joined.commit) == .commit(epoch: 1))
        try same([first, joined.member])

        let carol = VoiceIdentity(player: "pub-carol", seat: 3)
        let third = try VoiceMember.join(identity: carol, groupInfo: joined.groupInfo, service: service)
        #expect(first.receive(third.commit) == .commit(epoch: 2))
        #expect(joined.member.receive(third.commit) == .commit(epoch: 2))
        try same([first, joined.member, third.member])
        #expect(third.member.leaf == 2)
        #expect(first.roster.map(\.identity) == [alice, bob, carol])
        #expect(try first.baseKey() != first.authenticator().prefix(16))
    }

    @Test func aCandidateLeavesItsMemberAsItWas() throws {
        let (first, info) = try VoiceMember.create(identity: .init(player: "a", seat: 0), groupID: group, service: service)
        let one = try VoiceMember.join(identity: .init(player: "b", seat: 1), groupInfo: info, service: service)
        // Two newcomers from the same epoch: the service takes one, and the other
        // starts again from the GroupInfo after it.
        let two = try VoiceMember.join(identity: .init(player: "c", seat: 2), groupInfo: info, service: service)
        #expect(first.receive(one.commit) == .commit(epoch: 1))
        if case .rejected = first.receive(two.commit) {} else { Issue.record("a second commit of epoch 0 was applied") }
        let again = try VoiceMember.join(identity: .init(player: "c", seat: 2), groupInfo: one.groupInfo, service: service)
        #expect(first.receive(again.commit) == .commit(epoch: 2))
        #expect(one.member.receive(again.commit) == .commit(epoch: 2))
        try same([first, one.member, again.member])
    }

    @Test func refusesWhatTheDesignNeverSends() throws {
        let (first, info) = try VoiceMember.create(identity: .init(player: "a", seat: 0), groupID: group, service: service)
        guard case .rejected(let reason) = first.receive(Data([0, 1, 2, 3])) else {
            Issue.record("garbage was applied")
            return
        }
        #expect(!reason.isEmpty)
        #expect(first.commitRank == nil)
        #expect(first.pendingRemovals.isEmpty)
        #expect(throws: VoiceMLSError.self) { try first.commit() }
        let other = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
        #expect(throws: VoiceMLSError.self) {
            try VoiceMember.join(identity: .init(player: "b", seat: 1), groupInfo: info, service: other)
        }
        #expect(throws: VoiceMLSError.self) {
            try VoiceMember.create(identity: .init(player: "", seat: 0), groupID: group, service: service)
        }
        #expect(first.epoch == 0)
    }

    @Test func identitiesFollowGroupTs() {
        #expect(VoiceIdentity(encoded: Data("0:x".utf8)) == VoiceIdentity(player: "x", seat: 0))
        #expect(VoiceIdentity(encoded: Data("12:a:b".utf8)) == VoiceIdentity(player: "a:b", seat: 12))
        for bad in ["01:x", "1000:x", "x:y", ":y", "3:", "-1:x"] {
            #expect(VoiceIdentity(encoded: Data(bad.utf8)) == nil, "\(bad)")
        }
        #expect(VoiceIdentity(encoded: Data("1:\(String(repeating: "é", count: 128))".utf8)) != nil)
        #expect(VoiceIdentity(encoded: Data("1:\(String(repeating: "é", count: 129))".utf8)) == nil)
    }
}
