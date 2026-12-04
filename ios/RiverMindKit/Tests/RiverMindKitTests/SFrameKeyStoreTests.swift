import CryptoKit
import Foundation
import Testing

@testable import RiverMindKit

/// The native voice's key store (P8.2) against the promises `KeyStore` in sframe.ts
/// keeps, as sframe.spec.ts checks them there: counters never repeat, a frame opens
/// once and only from its own stream, retired epochs stay shut, and nothing is sealed
/// while sending is held.
struct SFrameKeyStoreTests {
    static let baseKey = SymmetricKey(data: Data((0..<16).map(UInt8.init)))
    static let otherKey = SymmetricKey(data: Data((16..<32).map(UInt8.init)))

    /// Two members of one epoch: `a` sends as leaf 0, `b` as leaf 1.
    func pair(epoch: UInt64 = 1) throws -> (SFrameKeyStore, SFrameKeyStore) {
        let a = SFrameKeyStore()
        let b = SFrameKeyStore()
        try a.add(epoch: epoch, baseKey: Self.baseKey)
        try b.add(epoch: epoch, baseKey: Self.baseKey)
        try a.sendAs(sender: 0, epoch: epoch)
        try b.sendAs(sender: 1, epoch: epoch)
        return (a, b)
    }

    @Test func aFrameSealedByOneMemberOpensAtAnother() throws {
        let (a, b) = try pair()
        let frame = Data("an opus frame".utf8)
        let sealed = try #require(a.seal(frame))
        #expect(sealed != frame)
        #expect(b.open(sealed, from: 0) == .opened(frame, sender: 0, epoch: 1))
    }

    @Test func whatOnePageSealsTheAppOpensByTheSameKeyIDs() throws {
        // The key id a page seals under for leaf 3 at epoch 17 (LAYOUT: four bits of
        // epoch, then the sender): (3 << 4) | (17 & 15).
        let store = SFrameKeyStore()
        try store.add(epoch: 17, baseKey: Self.baseKey)
        let key = SFrame.frameKey(baseKey: Self.baseKey, kid: 0x31)
        let sealed = Data(try SFrame.seal(key, ctr: 9, Array("hello".utf8)))
        #expect(store.open(sealed, from: 3) == .opened(Data("hello".utf8), sender: 3, epoch: 17))
    }

    @Test func countersOnlyGoUp() throws {
        let (a, b) = try pair()
        var seen: Set<UInt64> = []
        for _ in 0..<50 {
            let sealed = try #require(a.seal(Data([1, 2, 3])))
            seen.insert(try #require(SFrame.decodeHeader(sealed)).ctr)
            #expect(b.open(sealed, from: 0) != .refused(.replayed))
        }
        #expect(seen == Set(0..<50))
    }

    @Test func aFrameOpensOnceAndOnlyFromWithinTheWindow() throws {
        let (a, b) = try pair()
        let frames = (0..<200).map { _ in a.seal(Data([7]))! }
        #expect(b.open(frames[0], from: 0) != .refused(.replayed))
        #expect(b.open(frames[0], from: 0) == .refused(.replayed))
        // Out of order within the window opens; again, it is a replay.
        #expect(b.open(frames[5], from: 0) != .refused(.replayed))
        #expect(b.open(frames[3], from: 0) != .refused(.replayed))
        #expect(b.open(frames[3], from: 0) == .refused(.replayed))
        // Past the window, the old one cannot be told from a replay.
        #expect(b.open(frames[199], from: 0) != .refused(.replayed))
        #expect(b.open(frames[50], from: 0) == .refused(.replayed))
        #expect(b.open(frames[100], from: 0) != .refused(.replayed))
    }

    @Test func aStreamOpensOnlyItsOwnSendersFrames() throws {
        let (a, b) = try pair()
        let sealed = try #require(a.seal(Data([1])))
        // The service routed leaf 0's frame into leaf 2's stream.
        #expect(b.open(sealed, from: 2) == .refused(.wrongSender))
        // A member never opens a frame under its own key id.
        let own = try #require(b.seal(Data([1])))
        #expect(b.open(own, from: nil) == .refused(.wrongSender))
    }

    @Test func tamperedMalformedAndUnknownFramesAreRefused() throws {
        let (a, b) = try pair()
        var sealed = try #require(a.seal(Data([1, 2, 3, 4])))
        sealed[sealed.count - 1] ^= 1
        #expect(b.open(sealed, from: 0) == .refused(.tampered))
        #expect(b.open(Data([0x00]), from: 0) == .refused(.malformed))
        let stranger = SFrameKeyStore()
        try stranger.add(epoch: 2, baseKey: Self.otherKey)
        try stranger.sendAs(sender: 0, epoch: 2)
        #expect(b.open(try #require(stranger.seal(Data([1]))), from: 0) == .refused(.unknownKey))
    }

    @Test func aRetiredEpochStaysShutAndANewOneTakesOver() throws {
        let (a, b) = try pair()
        let old = try #require(a.seal(Data([1])))
        try a.add(epoch: 2, baseKey: Self.otherKey)
        try b.add(epoch: 2, baseKey: Self.otherKey)
        try a.sendAs(sender: 0, epoch: 2)
        let new = try #require(a.seal(Data([2])))
        #expect(SFrame.decodeHeader(new)?.ctr == 0)
        #expect(b.open(new, from: 0) == .opened(Data([2]), sender: 0, epoch: 2))
        // The epoch before still opens until it is retired.
        #expect(b.epochs == [1, 2])
        b.retire(epoch: 1)
        #expect(b.open(old, from: 0) == .refused(.staleEpoch))
        #expect(b.epochs == [2])
    }

    @Test func epochsAndCountersNeverGoBack() throws {
        let (a, _) = try pair(epoch: 3)
        #expect(throws: SFrameKeyError.self) { try a.add(epoch: 3, baseKey: Self.baseKey) }
        #expect(throws: SFrameKeyError.self) { try a.add(epoch: 2, baseKey: Self.baseKey) }
        try a.add(epoch: 4, baseKey: Self.otherKey)
        try a.sendAs(sender: 0, epoch: 4)
        // Asking again for what is so changes nothing; going back is refused.
        try a.sendAs(sender: 0, epoch: 4)
        #expect(throws: SFrameKeyError.self) { try a.sendAs(sender: 0, epoch: 3) }
    }

    @Test func nothingIsSealedWhileHeldOrWithoutAnEpoch() throws {
        let store = SFrameKeyStore()
        #expect(store.seal(Data([1])) == nil)
        try store.add(epoch: 0, baseKey: Self.baseKey)
        #expect(store.seal(Data([1])) == nil)
        try store.sendAs(sender: 0, epoch: 0)
        store.hold(true)
        #expect(store.seal(Data([1])) == nil)
        store.hold(false)
        let sealed = try #require(store.seal(Data([1])))
        // The held frames took no counter.
        #expect(SFrame.decodeHeader(sealed)?.ctr == 0)
        store.retire(epoch: 0)
        #expect(store.seal(Data([1])) == nil)
    }
}

/// The voice code is the pages' word for word (voice-code.ts): the four words below
/// are what `voiceCode` gives for these authenticators in Node.
struct VoiceCodeTests {
    @Test func theCodeIsThePagesCode() {
        #expect(VoiceCode.code(authenticator: Data(repeating: 7, count: 32)) == ["media", "casino", "old", "equip"])
        #expect(VoiceCode.code(authenticator: Data((0..<32).map(UInt8.init))) == ["erode", "flavor", "push", "beef"])
    }

    @Test func theListIsTheTwoThousandFortyEightWords() {
        #expect(VoiceCode.list.count == 2048)
        #expect(Set(VoiceCode.list).count == 2048)
    }
}
