// From the table's MLS group to the keys its audio is sealed under (P8.2), as
// web/src/lib/voice/group-keys.ts does it on a page: each epoch's SFrame base key goes
// to the key store at once and is sent under at once, so nothing said after someone
// left is sealed under a key they hold; the epoch before stays open for a grace window
// for frames still on their way; and nothing is sent while the group holds someone the
// table does not seat (or someone who left a seat and whose grace has run out).

import CryptoKit
import Foundation
import RiverMindKit
import RiverMindMLS

/// The group's members against the people seated at the table, as the table reports
/// them. A leaf is a stranger when it does not say who it is, or says it is someone
/// who holds no seat and has not just left one (`checkSeats` in group-keys.ts).
public struct VoiceSeats: Equatable, Sendable {
    public var ok: Bool
    public var strangers: [VoiceLeaf]

    public static func check(
        roster: [VoiceLeaf], seated: [VoiceIdentity], leaving: [VoiceIdentity] = []
    ) -> VoiceSeats {
        let strangers = roster.filter { leaf in
            guard let identity = leaf.identity else { return true }
            return !(seated.contains(identity) || leaving.contains(identity))
        }
        return VoiceSeats(ok: strangers.isEmpty, strangers: strangers)
    }
}

/// An epoch as the table shows it.
public struct NativeVoiceEpoch: Equatable, Sendable {
    public var epoch: UInt64
    /// This member's leaf: the sender in its frames' key ids.
    public var leaf: Int
    /// The table voice code, the same on every screen in this epoch.
    public var code: [String]
    public var seats: VoiceSeats
}

@MainActor
public final class VoiceEpochKeys {
    /// How long the epoch before stays open for frames sealed under it (GRACE_MS).
    public static let grace: Duration = .seconds(2)
    /// How long someone who just left their seat may stay in the group before they
    /// count as a stranger (DEPARTURE_GRACE_MS).
    public static let departureGrace: Duration = .seconds(3)

    private let frames: SFrameKeyStore
    private let grace: Duration
    private let departureGrace: Duration
    private var seated: [VoiceIdentity] = []
    private var leaving: [(identity: VoiceIdentity, until: ContinuousClock.Instant, timer: Task<Void, Never>)] = []
    private var roster: [VoiceLeaf] = []
    private var current: UInt64?
    private var latest: NativeVoiceEpoch?
    private var retiring: [UInt64: Task<Void, Never>] = [:]
    /// Told when the check of members against seats changes by itself: the grace of
    /// someone who left their seat ran out and they are in the group still.
    public var onSeats: ((VoiceSeats) -> Void)?

    public init(frames: SFrameKeyStore, grace: Duration = grace, departureGrace: Duration = departureGrace) {
        self.frames = frames
        self.grace = grace
        self.departureGrace = departureGrace
        // Nothing is sent before the first epoch's members have been checked.
        frames.hold(true)
    }

    /// The group reached a new epoch, or this member has just joined: take its key, check
    /// who is in it, and send under it.
    public func advance(_ member: VoiceMember) async throws -> NativeVoiceEpoch {
        let epoch = member.epoch
        // Asked twice for one epoch: the second asking changes nothing.
        if let latest, latest.epoch == epoch { return latest }
        let key = SymmetricKey(data: try member.baseKey())
        try frames.add(epoch: epoch, baseKey: key)
        roster = member.roster
        let seats = check()
        // Held before sending under the new epoch, never after.
        frames.hold(!seats.ok)
        try frames.sendAs(sender: member.leaf, epoch: epoch)
        if let before = current, before != epoch {
            let grace = grace
            let frames = frames
            retiring[before] = Task { @MainActor [weak self] in
                try? await Task.sleep(for: grace)
                guard !Task.isCancelled else { return }
                self?.retiring[before] = nil
                frames.retire(epoch: before)
            }
        }
        current = epoch
        let authenticator = try member.authenticator()
        let code = await Task.detached(priority: .userInitiated) { VoiceCode.code(authenticator: authenticator) }.value
        // The seats may have changed while the code was made.
        let made = NativeVoiceEpoch(epoch: epoch, leaf: member.leaf, code: code, seats: check())
        if latest == nil || latest!.epoch < epoch { latest = made }
        return latest!
    }

    private func check() -> VoiceSeats {
        let now = ContinuousClock.now
        return VoiceSeats.check(
            roster: roster, seated: seated, leaving: leaving.filter { $0.until > now }.map(\.identity))
    }

    /// Look again, and hold or release sending by what is found.
    @discardableResult
    private func recheck() -> VoiceSeats {
        let seats = check()
        if current != nil { frames.hold(!seats.ok) }
        latest?.seats = seats
        return seats
    }

    /// The table's seats changed. Sending stops the moment the group holds someone who
    /// was never seated, and, once their grace has run out, someone who left their seat
    /// and is in the group still. It starts again when the group matches the seats.
    @discardableResult
    public func seats(_ now: [VoiceIdentity]) -> VoiceSeats {
        let at = ContinuousClock.now
        for identity in seated where !now.contains(identity) && !leaving.contains(where: { $0.identity == identity }) {
            let grace = departureGrace
            let timer = Task { @MainActor [weak self] in
                try? await Task.sleep(for: grace)
                guard !Task.isCancelled, let self else { return }
                self.leaving.removeAll { $0.identity == identity }
                let before = self.latest?.seats.ok
                let seats = self.recheck()
                if seats.ok != before { self.onSeats?(seats) }
            }
            leaving.append((identity, at + departureGrace, timer))
        }
        seated = now
        return recheck()
    }

    public var epoch: NativeVoiceEpoch? { latest }

    /// This member left voice, or was removed from the group: send nothing more.
    public func close() {
        frames.hold(true)
        for timer in retiring.values { timer.cancel() }
        retiring = [:]
        for one in leaving { one.timer.cancel() }
        leaving = []
    }
}
