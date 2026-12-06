// What the app holds of a table's voice (P8.2): a port of `VoiceRoom` in
// web/src/lib/voice/room.ts. Each connection to the voice service is a session of its
// own; when the service restarts or the connection drops, the room asks for a new token
// and joins a new group, keeping the person's mutes, volumes and whether they send. A
// new group starts again at epoch 0, which a key store never goes back to, so each
// session has keys of its own. A room that cannot come back keeps trying for a while,
// less and less often, and then ends.

import Foundation
import RiverMindKit
import RiverMindMLS
import RiverMindMedia

/// Where a room gets the token for each connection: one token, after which a lost
/// connection ends the room, or a way to ask the table for another.
public enum NativeVoiceToken: Sendable {
    case once(String)
    case fetch(@Sendable () async throws -> String)
}

@MainActor
public final class NativeVoiceRoom {
    /// Codes after which a room comes back by itself: the service restarted, or the
    /// connection went. Not after it was refused, replaced by another device in the seat,
    /// taken out for leaving the seat, or closed on purpose.
    public static let comeBack: Set<Int> = [1001, 1005, 1006, 1011, 1012, 1013]
    /// How long a room waits before each try at coming back, the last for every try after.
    public static let retry: [Duration] = [.milliseconds(250), .milliseconds(500), .seconds(1), .seconds(2), .seconds(4), .seconds(8)]
    /// How many sessions in a row may end without their audio ever reaching the media
    /// server before the room ends: the network lets signalling through and not media.
    public static let unreachedLimit = 2
    /// What the service says when it will not have this member back, and the code the
    /// room then ends with.
    static let refusals: [VoiceError: Int] = [
        .full: VoiceSignalling.Close.full,
        .notSeated: VoiceSignalling.Close.unseated,
        .badToken: VoiceSignalling.Close.unauthorised,
        .unsupportedVersion: VoiceSignalling.Close.protocol,
    ]

    private var options: NativeVoiceOptions
    private let token: NativeVoiceToken
    private var session: NativeVoiceSession?
    private var closed = false
    private var tries = 0
    private var lostAt = ContinuousClock.now
    private var unreached = 0
    private var retrying: Task<Void, Never>?

    /// The epoch moved, or the seats check changed.
    public var onEpoch: ((NativeVoiceEpoch) -> Void)?
    /// Someone came, went, started or stopped sending, or said they muted or deafened.
    public var onChange: (() -> Void)?
    /// The room ended: closed here, refused, or lost for good (a code from Close).
    public var onClose: ((Int, String) -> Void)?
    /// The connection was lost and the room is coming back, or has.
    public var onReconnecting: ((Int) -> Void)?
    public var onReconnected: (() -> Void)?
    /// What happened to the phone's audio (NativeVoiceSession.onAudio).
    public var onAudio: ((String) -> Void)?
    public var log: (String) -> Void = { _ in }

    private init(options: NativeVoiceOptions, token: NativeVoiceToken) {
        self.options = options
        self.token = token
    }

    /// Join the table's voice room. A first connection that fails throws.
    public static func join(
        options: NativeVoiceOptions, token: NativeVoiceToken, prepare: ((NativeVoiceRoom) -> Void)? = nil
    ) async throws -> NativeVoiceRoom {
        let room = NativeVoiceRoom(options: options, token: token)
        prepare?(room)
        do {
            try await room.connect()
        } catch {
            room.close()
            throw error
        }
        return room
    }

    private func connect() async throws {
        let given: String
        switch token {
        case let .once(text): given = text
        case let .fetch(fetch): given = try await fetch()
        }
        let made = try await NativeVoiceSession.join(
            options: options, token: given, log: { [weak self] line in self?.log(line) },
            onClose: { [weak self] session, code, reason in self?.lost(session, code, reason) })
        if closed {
            made.close()
            return
        }
        made.onEpoch = { [weak self] epoch in self?.onEpoch?(epoch) }
        made.onChange = { [weak self] in self?.onChange?() }
        made.onAudio = { [weak self] event in self?.onAudio?(event) }
        session = made
        tries = 0
        if let epoch = made.epoch { onEpoch?(epoch) }
        onChange?()
    }

    private func lost(_ ended: NativeVoiceSession, _ code: Int, _ reason: String) {
        // A session that failed before it was taken on is its connect's to report.
        guard session === ended else { return }
        session = nil
        guard !closed else { return }
        if case .once = token {
            end(code, reason)
            return
        }
        if !Self.comeBack.contains(code) {
            end(code, reason)
            return
        }
        unreached = ended.gaveUp && !ended.reached ? unreached + 1 : 0
        if unreached >= Self.unreachedLimit {
            end(VoiceSignalling.Close.unreachable, "the media server could not be reached")
            return
        }
        onReconnecting?(code)
        lostAt = .now
        again()
    }

    private func again() {
        let wait = Self.retry[min(tries, Self.retry.count - 1)]
        tries += 1
        retrying = Task { @MainActor [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            self?.attempt()
        }
    }

    private func attempt() {
        retrying = nil
        guard !closed else { return }
        Task { @MainActor in
            do {
                try await connect()
                if session != nil { onReconnected?() }
            } catch {
                log("voice: coming back: \(error)")
                guard !closed else { return }
                // Refused for good, or gone for too long: the room ends, and says why.
                if let refusal = error as? VoiceRefusal, let code = Self.refusals[refusal.error] {
                    end(code, "refused")
                } else if ContinuousClock.now - lostAt >= options.giveUp {
                    end(1006, "the voice service did not come back")
                } else {
                    again()
                }
            }
        }
    }

    private func end(_ code: Int, _ reason: String) {
        closed = true
        onClose?(code, reason)
    }

    public var connected: Bool { session != nil }
    public var leaf: Int? { session?.leaf }
    public var epoch: NativeVoiceEpoch? { session?.epoch }
    public var people: [NativeVoicePerson] { session?.people ?? [] }
    public var heard: [NativeHeard] { session?.heardNow ?? [] }
    public var silencedUntil: Int? { session?.silencedUntil }
    public var iceRestarts: Int { session?.iceRestarts ?? 0 }

    /// Send the microphone, or give it up to listen only.
    public func setMicrophone(_ on: Bool) async throws {
        options.microphone = on
        try await session?.setMicrophone(on).value
    }

    /// Start or stop sending (a mute, or push-to-talk): kept across reconnections.
    public func setSending(_ sending: Bool) async throws {
        options.sending = sending
        try await session?.setSending(sending).value
    }

    /// What everyone else is told of this person: muted, deafened, listening only.
    public func setStatus(_ status: VoicePeerStatus) async throws {
        options.status = status
        try await session?.setStatus(status).value
    }

    public func deafen(_ deafened: Bool) async throws {
        options.deafened = deafened
        try await session?.deafen(deafened).value
    }

    /// Mute or unmute someone, by public reference: kept across reconnections.
    public func mute(player: String, _ muted: Bool) async throws {
        if muted { options.muted.insert(player) } else { options.muted.remove(player) }
        try await session?.mute(player: player, muted).value
    }

    /// Someone's volume, 0 to 2: kept across reconnections.
    public func setVolume(player: String, _ volume: Double) async throws {
        options.volumes[player] = volume
        try await session?.setVolume(player: player, volume).value
    }

    /// Someone's stereo pan, -1 (left) to +1 (right): kept across reconnections.
    public func setPan(player: String, _ pan: Double) async throws {
        options.pans[player] = pan
        try await session?.setPan(player: player, pan).value
    }

    /// Stereo seat panning on or off: kept across reconnections.
    public func setSpatial(_ spatial: Bool) async throws {
        options.spatial = spatial
        try await session?.setSpatial(spatial).value
    }

    /// WebRTC's noise suppression on top of the phone's voice processing: kept across
    /// reconnections.
    public func setNoiseSuppression(_ on: Bool) async throws {
        options.noiseSuppression = on
        try await session?.setNoiseSuppression(on).value
    }

    /// The most the microphone sends, in bits a second: kept across reconnections.
    public func setBitrate(_ bitrate: Int) async throws {
        options.bitrate = bitrate
        try await session?.setBitrate(bitrate).value
    }

    /// The microphone's level now, 0 to 1.
    public func inputLevel() async -> Double {
        await session?.inputLevel() ?? 0
    }

    /// Each person's audio energy so far, by peer.
    public func energies() async -> [String: NativeEnergy] {
        await session?.energies() ?? [:]
    }

    /// The connection's round trip and packets, for the quality mark.
    public func connection() async -> NativeConnection? {
        await session?.connection()
    }

    /// Try the phone's audio again (the app is back in front after an interruption).
    public func resumeAudio() {
        session?.resumeAudio()
    }

    /// The table's seats changed.
    public func seats(_ seated: [VoiceIdentity]) {
        options.seated = seated
        session?.seats(seated)
    }

    /// The phone is back on a network, perhaps another: a session starts ICE again, and a
    /// room waiting to come back tries now.
    public func networkChanged() {
        if let session {
            session.networkChanged()
        } else if let retrying {
            retrying.cancel()
            attempt()
        }
    }

    public func report() async -> NativeVoiceReport? {
        await session?.report()
    }

    public func close() {
        closed = true
        retrying?.cancel()
        session?.close()
        session = nil
    }
}
