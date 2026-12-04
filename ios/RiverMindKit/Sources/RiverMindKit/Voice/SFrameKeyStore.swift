import CryptoKit
import Foundation
import Synchronization

/// Why a frame was not opened (`Refusal` in sframe.ts). None of these is ever passed on
/// to the decoder.
public enum SFrameRefusal: String, Sendable, CaseIterable, Codable {
    /// No SFrame header, or too short to hold a tag.
    case malformed
    /// A key id this store has no key for: an epoch it has not been given, or a context.
    case unknownKey = "unknown-key"
    /// An epoch this store has retired.
    case staleEpoch = "stale-epoch"
    /// Not the sender this stream belongs to, or this store's own key id.
    case wrongSender = "wrong-sender"
    /// The key, the header, the frame or the tag is not what a member sealed.
    case tampered
    /// A counter already opened under this key, or too far behind to tell.
    case replayed
}

public enum SFrameOpened: Sendable, Equatable {
    case opened(Data, sender: Int, epoch: UInt64)
    case refused(SFrameRefusal)
}

public struct SFrameKeyError: Error, Equatable, CustomStringConvertible {
    public var description: String
}

/// The keys one member of a table's voice holds (P8.2): the epochs it can open frames
/// from and the one it sends under. A port of `KeyStore` in `web/src/lib/voice/sframe.ts`,
/// the part of RFC 9605 the RFC leaves to the application (section 9), and held to the
/// same promises:
///
///   - a (key, key id, counter) seals once: counters only go up, an epoch is added once
///     and never an older one after a newer, and a key id is for sealing or for opening,
///     never both (4.4.1, 9.1);
///   - an epoch is forgotten when a new one takes its low bits (5.2), or when retired;
///   - a frame is opened once, and only from a counter the window can vouch for (9.3).
///
/// It is called from WebRTC's media threads for every frame, so each call takes a lock
/// and never waits: unlike a page's worker, a frame under an epoch not yet given is
/// refused at once rather than held for its key (the decoder conceals it as a loss).
public final class SFrameKeyStore: Sendable {
    /// How far behind the newest counter a frame may arrive and still be opened: two
    /// and a half seconds of 20 ms frames, as the page's `REPLAY_WINDOW`.
    public static let replayWindow: UInt64 = 128

    struct Receiving {
        let key: SFrame.FrameKey
        var newest: UInt64?
        var seen: UInt128 = 0
    }

    struct Epoch {
        let epoch: UInt64
        let baseKey: SymmetricKey
        /// The leaf this store sends as under this epoch, once it has: that key id
        /// seals here and so never opens.
        var sender: Int?
        var receiving: [Int: Receiving] = [:]
    }

    enum Slot {
        case held(Epoch)
        case retired(UInt64)
    }

    struct Sending {
        let epoch: UInt64
        let sender: Int
        let key: SFrame.FrameKey
        var next: UInt64 = 0
    }

    struct State {
        var slots: [Int: Slot] = [:]
        var newest: UInt64?
        /// The newest epoch this store has ever sent under, whether or not it still does.
        var lastSent: UInt64?
        var sending: Sending?
        var held = false
    }

    private let state = Mutex(State())

    public init() {}

    static func slot(_ epoch: UInt64) -> Int {
        Int(epoch & ((1 << UInt64(SFrame.epochBits)) - 1))
    }

    /// A new epoch's base key, from which every member's keys are derived on demand.
    /// Frames sealed under it open at once; this store goes on sending under the epoch
    /// it was until `sendAs` moves it.
    public func add(epoch: UInt64, baseKey: SymmetricKey) throws {
        try state.withLock { state in
            if let newest = state.newest, epoch <= newest {
                throw SFrameKeyError(description: "epoch \(epoch) is not newer than the last")
            }
            state.newest = epoch
            let slot = Self.slot(epoch)
            if let sending = state.sending, Self.slot(sending.epoch) == slot { state.sending = nil }
            state.slots[slot] = .held(Epoch(epoch: epoch, baseKey: baseKey))
        }
    }

    /// Stop sending, or start again, without touching a key or a counter. While it is
    /// held nothing is sealed, so nothing leaves: the group holds someone who is not at
    /// the table.
    public func hold(_ held: Bool) {
        state.withLock { $0.held = held }
    }

    public var held: Bool { state.withLock { $0.held } }

    /// Forget an epoch: its frames are refused from now on, and if this store was
    /// sending under it, it sends nothing until `sendAs` names another.
    public func retire(epoch: UInt64) {
        state.withLock { state in
            let slot = Self.slot(epoch)
            guard case let .held(held) = state.slots[slot], held.epoch == epoch else { return }
            state.slots[slot] = .retired(epoch)
            if state.sending?.epoch == epoch { state.sending = nil }
        }
    }

    /// Send as this leaf of the group under this epoch, from counter 0. Asking again for
    /// what is already so changes nothing; an epoch sent under before, or an older one,
    /// is refused: a counter never restarts.
    public func sendAs(sender: Int, epoch: UInt64) throws {
        try state.withLock { state in
            if let sending = state.sending, sending.epoch == epoch, sending.sender == sender { return }
            let slot = Self.slot(epoch)
            guard case var .held(held) = state.slots[slot], held.epoch == epoch else {
                throw SFrameKeyError(description: "no key for epoch \(epoch)")
            }
            if let last = state.lastSent, epoch <= last {
                throw SFrameKeyError(description: "already sent under epoch \(last)")
            }
            if held.receiving[sender] != nil {
                throw SFrameKeyError(description: "sender \(sender) is someone this store has opened frames from")
            }
            let kid = SFrame.kid(sender: sender, epoch: epoch)
            held.sender = sender
            state.slots[slot] = .held(held)
            state.lastSent = epoch
            state.sending = Sending(epoch: epoch, sender: sender, key: SFrame.frameKey(baseKey: held.baseKey, kid: kid))
        }
    }

    public var sending: (sender: Int, epoch: UInt64)? {
        state.withLock { state in state.sending.map { ($0.sender, $0.epoch) } }
    }

    /// The epochs this store can open frames from, oldest first.
    public var epochs: [UInt64] {
        state.withLock { state in
            state.slots.values.compactMap { slot in
                if case let .held(held) = slot { held.epoch } else { nil }
            }.sorted()
        }
    }

    /// The next frame, sealed, or nil when there is nothing to send under or sending is
    /// held. A frame that cannot be sealed is never sent as it is.
    public func seal(_ frame: Data) -> Data? {
        let taken: (SFrame.FrameKey, UInt64)? = state.withLock { state in
            guard !state.held, var sending = state.sending, sending.next < UInt64(Int64.max) else { return nil }
            // Taken under the lock: two frames in flight never share a counter.
            let ctr = sending.next
            sending.next += 1
            state.sending = sending
            return (sending.key, ctr)
        }
        guard let (key, ctr) = taken else { return nil }
        return (try? SFrame.seal(key, ctr: ctr, [UInt8](frame))).map { Data($0) }
    }

    /// Open a frame. `from` is the leaf whose stream it arrived on: the service can route
    /// one person's frames into another's stream, and this stops them being played as
    /// that person's.
    public func open(_ frame: Data, from: Int?) -> SFrameOpened {
        let bytes = [UInt8](frame)
        guard let header = SFrame.decodeHeader(bytes), bytes.count >= header.length + SFrame.tagBytes else {
            return .refused(.malformed)
        }
        let sender = header.kid >> UInt64(SFrame.epochBits)
        guard sender >> UInt64(SFrame.senderBits) == 0 else { return .refused(.unknownKey) }
        let leaf = Int(sender)
        let slot = Int(header.kid & ((1 << UInt64(SFrame.epochBits)) - 1))
        return state.withLock { state in
            switch state.slots[slot] {
            case nil: return .refused(.unknownKey)
            case .retired: return .refused(.staleEpoch)
            case .held(var held):
                if held.sender == leaf || (from != nil && from != leaf) { return .refused(.wrongSender) }
                var receiving =
                    held.receiving[leaf] ?? Receiving(key: SFrame.frameKey(baseKey: held.baseKey, kid: header.kid))
                guard let plain = try? SFrame.open(receiving.key, header: header, bytes) else {
                    held.receiving[leaf] = receiving
                    state.slots[slot] = .held(held)
                    return .refused(.tampered)
                }
                // Only now, with the frame known to be a member's, does its counter count.
                if let newest = receiving.newest, header.ctr <= newest {
                    let behind = newest - header.ctr
                    if behind >= Self.replayWindow || receiving.seen & (1 << UInt128(behind)) != 0 {
                        return .refused(.replayed)
                    }
                    receiving.seen |= 1 << UInt128(behind)
                } else {
                    let ahead = receiving.newest.map { header.ctr - $0 } ?? Self.replayWindow
                    receiving.seen = ahead >= Self.replayWindow ? 1 : (receiving.seen << UInt128(ahead)) | 1
                    receiving.newest = header.ctr
                }
                held.receiving[leaf] = receiving
                state.slots[slot] = .held(held)
                return .opened(Data(plain), sender: leaf, epoch: held.epoch)
            }
        }
    }
}
