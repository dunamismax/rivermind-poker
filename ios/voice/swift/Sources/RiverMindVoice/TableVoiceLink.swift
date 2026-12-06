// The table's voice (RiverMindKit's NativeTableVoice) over the native room (P8.2 slice 3):
// how the app joins a table's voice room and what the table reads of it.

import AVFAudio
import Foundation
import RiverMindKit
import RiverMindMLS

@MainActor
public final class NativeRoomLink: TableVoiceRoomLink {
    let room: NativeVoiceRoom

    init(room: NativeVoiceRoom) {
        self.room = room
    }

    /// Joins a table's voice room for the table's voice: `NativeTableVoice`'s joiner.
    ///   - speakerToneHertz: a debug build's checks only, the phone's speaker with a tone for
    ///     its microphone. Never a release build's.
    public static func joiner(speakerToneHertz: Double? = nil, log: @escaping (String) -> Void = { _ in }) -> TableVoiceJoiner {
        { request, events in
            var options = NativeVoiceOptions(
                url: request.url, table: request.table, microphone: request.microphone,
                seated: request.seated.map { VoiceIdentity(player: $0.player, seat: $0.seat) })
            options.muted = request.muted
            options.volumes = request.volumes
            options.pans = request.pans
            options.spatial = request.spatial
            options.sending = request.sending
            options.status = request.status
            options.deafened = request.deafened
            options.bitrate = request.bitrate
            options.noiseSuppression = request.noiseSuppression
            options.speakerToneHertz = speakerToneHertz
            let room = try await NativeVoiceRoom.join(options: options, token: .fetch(request.token)) { room in
                room.log = log
                room.onEpoch = { epoch in events.epoch?(epoch.code, epoch.seats.ok) }
                room.onChange = { events.change?() }
                room.onClose = { code, _ in events.close?(code) }
                room.onReconnecting = { _ in events.reconnecting?() }
                room.onReconnected = { events.reconnected?() }
                room.onAudio = { event in events.audio?(event) }
            }
            return NativeRoomLink(room: room)
        }
    }

    /// Asks for the microphone, once: whether the app may use it.
    public static func microphone() async -> Bool {
        switch AVAudioApplication.shared.recordPermission {
        case .granted: return true
        case .denied: return false
        default: return await AVAudioApplication.requestRecordPermission()
        }
    }

    public var people: [TableVoicePerson] {
        room.people.map {
            TableVoicePerson(
                peer: $0.peer, player: $0.player, seat: $0.seat, sending: $0.sending, muted: $0.muted,
                deafened: $0.deafened)
        }
    }

    public var code: [String]? { room.epoch?.code }
    public var seatsOk: Bool { room.epoch?.seats.ok ?? true }
    public var silencedUntil: Int? { room.silencedUntil }

    public func setMicrophone(_ on: Bool) async throws { try await room.setMicrophone(on) }
    public func setSending(_ sending: Bool) async throws { try await room.setSending(sending) }
    public func setStatus(_ status: VoicePeerStatus) async throws { try await room.setStatus(status) }
    public func deafen(_ deafened: Bool) async throws { try await room.deafen(deafened) }
    public func mute(player: String, _ muted: Bool) async throws { try await room.mute(player: player, muted) }
    public func setVolume(player: String, _ volume: Double) async throws {
        try await room.setVolume(player: player, volume)
    }
    public func setPan(player: String, _ pan: Double) async throws {
        try await room.setPan(player: player, pan)
    }
    public func setSpatial(_ spatial: Bool) async throws {
        try await room.setSpatial(spatial)
    }
    public func setNoiseSuppression(_ on: Bool) async throws { try await room.setNoiseSuppression(on) }
    public func setBitrate(_ bitrate: Int) async throws { try await room.setBitrate(bitrate) }

    public func seats(_ seated: [TableVoiceSeat]) {
        room.seats(seated.map { VoiceIdentity(player: $0.player, seat: $0.seat) })
    }

    public func inputLevel() async -> Double { await room.inputLevel() }

    public func energies() async -> [String: TableVoiceEnergy] {
        await room.energies().mapValues { TableVoiceEnergy(energy: $0.energy, duration: $0.duration) }
    }

    public func connection() async -> TableVoiceConnection? {
        guard let reading = await room.connection() else { return nil }
        return TableVoiceConnection(rtt: reading.rtt, packets: reading.packets, lost: reading.lost)
    }

    public func resumeAudio() { room.resumeAudio() }
    public func networkChanged() { room.networkChanged() }
    public func close() { room.close() }

    /// What the room reports now, for a debug build's checks.
    public func report() async -> NativeVoiceReport? { await room.report() }

    public func describe() async -> String {
        guard let report = await room.report(), let data = try? JSONEncoder().encode(report) else { return "no session" }
        return String(decoding: data, as: UTF8.self)
    }
}
