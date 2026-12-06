// One connection of the app to a table's voice room (P8.2), over voice signalling v2:
// a port of `VoiceSession` in web/src/lib/voice/room.ts. It joins the table's MLS group
// through mls-rs (RiverMindMLS), keys its frames from each epoch (VoiceEpochKeys and
// RiverMindKit's SFrameKeyStore) and carries the audio through libmediasoupclient
// (RiverMindMedia), every frame sealed or opened in Swift on its way, and none sent or
// played without (D-15).
//
// The group's rules are the page's (docs/voice.md):
//
//   - with no group yet it makes one; otherwise it joins by external commit, and starts
//     again from the GroupInfo the service hands back when another commit took the epoch;
//   - it applies what the service passes on, in order, and takes each epoch's key at once;
//   - when the service proposes a removal, the member at rank 0 commits it at once, and
//     the one at rank n after n turns if nobody has.
//
// It sends audio only once it is in the group, and opens each stream only as the leaf
// the service says it is from. It also looks after its own path to the media server, as
// a page's does (P4C.7): ICE starts again when a transport loses its path, and one that
// does not connect again in time ends the session, for the room to make another.

import Foundation
import RiverMindKit
import RiverMindMLS
import RiverMindMedia
import Synchronization

/// What a room's sessions are given, as `VoiceRoomOptions` in room.ts.
public struct NativeVoiceOptions: Sendable {
    /// The service's WebSocket, such as wss://rivermindpoker.com/voice.
    public var url: URL
    public var table: String
    /// Whether this person sends: false to listen only from the start.
    public var microphone: Bool
    /// Who the table shows seated, for the check of the group's members.
    public var seated: [VoiceIdentity]
    /// The public references of the people this person has muted (P4.5).
    public var muted: Set<String> = []
    /// Each person's volume, by public reference: 0 to 2, 1 as sent (P4C.6).
    public var volumes: [String: Double] = [:]
    /// Each person's stereo pan, by public reference: -1 (left) to +1 (right) (P16.3).
    public var pans: [String: Double] = [:]
    /// Whether per-seat stereo spatial panning is active (P16.3).
    public var spatial = true
    /// Whether the microphone sends now: false while muted or with push-to-talk let go.
    public var sending = true
    /// What the person says of themself to everyone else (`status`).
    public var status = VoicePeerStatus(muted: false, deafened: false)
    /// Deafened: every stream paused at the service.
    public var deafened = false
    public var bitrate = 64000
    public var commitTurn: Duration = .seconds(1)
    public var iceGiveUp: Duration = .seconds(3)
    public var connect: Duration = .seconds(10)
    /// How long a room that lost the service keeps trying to come back.
    public var giveUp: Duration = .seconds(120)
    /// A debug build's checks only: the microphone is a steady tone at this pitch and
    /// the speaker plays into nothing (RMMediaDevice's test tone). Never a release build's.
    public var toneHertz: Double?
    /// A debug build's checks only: the phone's own speaker and audio session, with a
    /// steady tone at this pitch for its microphone. Never a release build's.
    public var speakerToneHertz: Double?
    /// WebRTC's noise suppression on top of the phone's voice processing (the setting
    /// the site calls “Reduce background noise”).
    public var noiseSuppression = true

    public init(url: URL, table: String, microphone: Bool, seated: [VoiceIdentity]) {
        self.url = url
        self.table = table
        self.microphone = microphone
        self.seated = seated
    }
}

/// One person this member hears, or would but for a mute.
public struct NativeHeard: Sendable {
    public var peer: String
    public var leaf: Int
    /// Who the leaf is, by this member's own copy of the group.
    public var player: String?
    /// Paused at the voice service, so none of their audio reaches this member.
    public var muted: Bool
    public var consumerID: String
    public var producerID: String
    let consumer: MediaHandle<RMMediaConsumer>
    let tally: FrameTally
}

/// Someone else in the room, as this member knows them (`VoicePerson` in room.ts).
public struct NativeVoicePerson: Equatable, Sendable, Codable {
    public var peer: String
    public var leaf: Int?
    public var player: String?
    public var seat: Int?
    public var sending: Bool
    public var muted: Bool
    public var deafened: Bool
}

/// Frames sealed or opened on one stream, and why any were not.
public final class FrameTally: Sendable {
    public struct Counts: Equatable, Sendable, Codable {
        public var frames = 0
        public var unsent = 0
        public var refused: [String: Int] = [:]
    }

    private let counts = Mutex(Counts())

    func passed() { counts.withLock { $0.frames += 1 } }
    func unsent() { counts.withLock { $0.unsent += 1 } }
    func refused(_ why: SFrameRefusal) { counts.withLock { $0.refused[why.rawValue, default: 0] += 1 } }

    public var value: Counts { counts.withLock { $0 } }
}

/// Work done one piece at a time, in the order it was asked for (`#later` in room.ts).
@MainActor
final class SerialWork {
    private var tail: Task<Void, Never> = Task {}

    @discardableResult
    func run(_ work: @escaping @MainActor () async throws -> Void) -> Task<Void, any Error> {
        let previous = tail
        let task = Task { @MainActor in
            await previous.value
            try await work()
        }
        tail = Task { _ = try? await task.value }
        return task
    }
}

/// JSON text for libmediasoupclient, from the service's JSON, and back.
func jsonText(_ value: JSONValue) throws -> String {
    String(decoding: try JSONEncoder().encode(value), as: UTF8.self)
}

func jsonValue(_ text: String) throws -> JSONValue {
    try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8))
}

struct VoiceFailure: Error, CustomStringConvertible {
    var description: String
}

/// What a transport asks of the voice service, answered off the main thread: a produce
/// holds the media queue until its answer comes.
final class TransportSignalling: NSObject, RMMediaTransportDelegate, @unchecked Sendable {
    let socket: VoiceSocket
    let changed: @Sendable (String, String) -> Void

    init(socket: VoiceSocket, changed: @escaping @Sendable (String, String) -> Void) {
        self.socket = socket
        self.changed = changed
    }

    func mediaTransport(
        _ transport: RMMediaTransport, connectWithDTLSParameters dtlsParameters: String,
        reply: @escaping (Error?) -> Void
    ) {
        let id = transport.transportId
        let reply = Reply(reply)
        let socket = socket
        Task.detached {
            do {
                _ = try await socket.request(
                    VoiceTransportConnectRequest(transport: id, dtlsParameters: try jsonValue(dtlsParameters)))
                reply.value(nil)
            } catch {
                reply.value(error)
            }
        }
    }

    func mediaTransport(
        _ transport: RMMediaTransport, produceWithRTPParameters rtpParameters: String,
        reply: @escaping (String?, Error?) -> Void
    ) {
        let id = transport.transportId
        let reply = Reply(reply)
        let socket = socket
        Task.detached {
            do {
                let made = try await socket.request(
                    VoiceProduceRequest(transport: id, rtpParameters: try jsonValue(rtpParameters)))
                reply.value(made.producer, nil)
            } catch {
                reply.value(nil, error)
            }
        }
    }

    func mediaTransport(_ transport: RMMediaTransport, connectionStateChanged state: String) {
        changed(transport.transportId, state)
    }

    struct Reply<Value>: @unchecked Sendable {
        let value: Value
        init(_ value: Value) { self.value = value }
    }
}

struct MediaTransport {
    let id: String
    let handle: MediaHandle<RMMediaTransport>
    let signalling: TransportSignalling
}

@MainActor
public final class NativeVoiceSession {
    /// Every call on a device, transport, producer or consumer, one at a time.
    public static let media = MediaQueue()

    private var options: NativeVoiceOptions
    private let socket: VoiceSocket
    private let welcome: VoiceHelloResponse
    private let identity: VoiceIdentity
    let frames = SFrameKeyStore()
    private let keys: VoiceEpochKeys
    private var device: MediaHandle<RMMediaDevice>?
    private(set) var member: VoiceMember?
    private var send: MediaTransport?
    private var recv: MediaTransport?
    private var states: [String: String] = [:]
    private var producer: MediaHandle<RMMediaProducer>?
    private var producerPaused = false
    private var heard: [String: NativeHeard] = [:]
    private var peers: [String: VoicePeerInfo] = [:]
    private let work = SerialWork()
    private var commitTimer: Task<Void, Never>?
    private var recovering: [String: Task<Void, Never>] = [:]
    private var connecting: [String: Task<Void, Never>] = [:]
    private(set) var closed = false
    let sealed = FrameTally()
    /// How many times ICE was started again, for the checks.
    public private(set) var iceRestarts = 0
    /// Whether any transport ever reached the media server, and whether the session ended
    /// itself because one did not come back.
    public private(set) var reached = false
    public private(set) var gaveUp = false
    /// Until when this person may not speak (P4C.8), in milliseconds since 1970.
    public private(set) var silencedUntil: Int?
    public private(set) var epoch: NativeVoiceEpoch?

    var onEpoch: ((NativeVoiceEpoch) -> Void)?
    var onChange: (() -> Void)?
    var onClose: ((Int, String) -> Void)?
    /// What happened to the phone's audio: "interrupted", "resumed", "route", "stopped" or
    /// "failed: <why>" (RMMediaDevice's audio events).
    var onAudio: ((String) -> Void)?
    var log: (String) -> Void = { _ in }

    private init(options: NativeVoiceOptions, socket: VoiceSocket, welcome: VoiceHelloResponse) {
        self.options = options
        self.socket = socket
        self.welcome = welcome
        identity = VoiceIdentity(player: welcome.player, seat: welcome.seat)
        silencedUntil = welcome.silenced
        keys = VoiceEpochKeys(frames: frames)
        keys.seats(options.seated)
        for peer in welcome.peers { peers[peer.peer] = peer }
        keys.onSeats = { [weak self] seats in
            guard let self, !self.closed, var epoch = self.epoch else { return }
            epoch.seats = seats
            self.epoch = epoch
            self.onEpoch?(epoch)
            self.changed()
        }
    }

    /// Connect, say hello, join the group and start the audio. A failure throws, with the
    /// service's refusal (`VoiceRefusal`) where it refused.
    static func join(
        options: NativeVoiceOptions, token: String, log: @escaping @MainActor @Sendable (String) -> Void,
        onClose: @escaping @MainActor @Sendable (NativeVoiceSession, Int, String) -> Void
    ) async throws -> NativeVoiceSession {
        let socket = try await VoiceSocket.open(url: options.url)
        let welcome: VoiceHelloResponse
        do {
            welcome = try await socket.request(
                VoiceHelloRequest(v: VoiceSignalling.protocolVersion, table: options.table, token: token))
        } catch {
            socket.close()
            throw error
        }
        let session = NativeVoiceSession(options: options, socket: socket, welcome: welcome)
        session.log = log
        let (notices, arriving) = AsyncStream.makeStream(of: VoiceNotice.self)
        socket.listen(
            notice: { arriving.yield($0) },
            close: { [weak session] code, reason in
                arriving.finish()
                Task { @MainActor in
                    guard let session else { return }
                    session.log("voice: the service closed the connection (\(code))")
                    session.shut()
                    onClose(session, code, reason)
                }
            })
        Task { @MainActor [weak session] in
            for await notice in notices {
                guard let session else { return }
                session.later { try await session.notice(notice) }
            }
        }
        do {
            try await session.later { try await session.start() }.value
        } catch {
            session.close()
            throw error
        }
        return session
    }

    @discardableResult
    private func later(_ body: @escaping @MainActor () async throws -> Void) -> Task<Void, any Error> {
        let task = work.run { [weak self] in
            guard let self, !self.closed else { return }
            try await body()
        }
        Task { @MainActor [weak self] in
            if case let .failure(error) = await task.result { self?.log("voice: \(error)") }
        }
        return task
    }

    private func changed() {
        onChange?()
    }

    public var leaf: Int? { member?.leaf }

    public var heardNow: [NativeHeard] { Array(heard.values).sorted { $0.leaf < $1.leaf } }

    /// Everyone else in this member's group, by its own copy of the tree, with what the
    /// service says of their socket. A reloaded page's old leaf is left out.
    public var people: [NativeVoicePerson] {
        let mine = member?.leaf
        var people: [NativeVoicePerson] = []
        for leaf in member?.roster ?? [] {
            guard leaf.leaf != mine, let identity = leaf.identity else { continue }
            let peer = peers.values.first { $0.leaf == leaf.leaf }
            if peer == nil && people.contains(where: { $0.seat == identity.seat }) { continue }
            people.append(
                NativeVoicePerson(
                    peer: peer?.peer ?? "", leaf: leaf.leaf, player: identity.player, seat: identity.seat,
                    sending: peer?.producer != nil && peer?.listening != true, muted: peer?.muted ?? false,
                    deafened: peer?.deafened ?? false))
        }
        // The same seat twice: keep the leaf whose socket is still here.
        return people.filter { one in
            one.peer != "" || !people.contains { $0.leaf != one.leaf && $0.seat == one.seat }
        }
    }

    public var transportStates: (send: String?, recv: String?) {
        (send.flatMap { states[$0.id] }, recv.flatMap { states[$0.id] })
    }

    public var producerID: String? {
        get async {
            guard let producer else { return nil }
            return try? await Self.media.run { producer.value.producerId }
        }
    }

    // MARK: What the person does

    /// Send the microphone, or stop to listen only. A member that joined to listen makes
    /// its send transport the first time it is asked to send.
    func setMicrophone(_ on: Bool) -> Task<Void, any Error> {
        options.microphone = on
        let device = device
        return later { [self] in
            // The microphone opens only while the person sends at all: listening only, it
            // stays closed whatever WebRTC asks of the device.
            if let device { try await Self.media.run { device.value.setMicrophoneAllowed(on) } }
            if let producer {
                // No microphone track: WebRTC stops recording, and the phone's microphone
                // closes (listening only), as the page's replaceTrack(null) does.
                let noise = options.noiseSuppression
                try await Self.media.run { try producer.value.setInputOn(on, noiseSuppression: noise) }
                try await pause(!on || !options.sending)
                return
            }
            guard on else { return }
            if send == nil { send = try await transport(.send) }
            try await produce()
        }
    }

    /// Start or stop sending: a mute, or push-to-talk held or let go.
    func setSending(_ sending: Bool) -> Task<Void, any Error> {
        options.sending = sending
        return later { [self] in try await pause(!sending || !options.microphone) }
    }

    /// Tell everyone else this person muted themself, deafened or listens only.
    func setStatus(_ status: VoicePeerStatus) -> Task<Void, any Error> {
        options.status = status
        return later { [self] in try await sendStatus() }
    }

    /// WebRTC's noise suppression on or off: the microphone's track is made again.
    func setNoiseSuppression(_ on: Bool) -> Task<Void, any Error> {
        options.noiseSuppression = on
        return later { [self] in
            guard let producer, options.microphone else { return }
            try await Self.media.run { try producer.value.setInputOn(true, noiseSuppression: on) }
        }
    }

    /// Send no more than this many bits a second from now on.
    func setBitrate(_ bitrate: Int) -> Task<Void, any Error> {
        options.bitrate = bitrate
        return later { [self] in
            guard let producer else { return }
            try await Self.media.run { try producer.value.setMaxBitrate(bitrate) }
        }
    }

    /// Hear nobody, or everyone again but those this person muted.
    func deafen(_ deafened: Bool) -> Task<Void, any Error> {
        options.deafened = deafened
        return later { [self] in
            for one in heard.values {
                try await pauseConsumer(one, deafened || one.muted)
            }
        }
    }

    /// Mute or unmute someone, by public reference: their audio is paused at the service.
    func mute(player: String, _ muted: Bool) -> Task<Void, any Error> {
        later { [self] in
            if muted { options.muted.insert(player) } else { options.muted.remove(player) }
            for (peer, one) in heard where one.player == player && one.muted != muted {
                heard[peer]?.muted = muted
                if !options.deafened { try await pauseConsumer(one, muted) }
            }
            changed()
        }
    }

    /// Someone's volume, by public reference: 0 silent to 2, 1 as they sent it.
    func setVolume(player: String, _ volume: Double) -> Task<Void, any Error> {
        options.volumes[player] = volume
        return later { [self] in
            for one in heard.values where one.player == player {
                let consumer = one.consumer
                try await Self.media.run { consumer.value.setGain(volume) }
            }
        }
    }

    /// Someone's stereo pan, by public reference: -1 (left) to +1 (right), 0 centred.
    func setPan(player: String, _ pan: Double) -> Task<Void, any Error> {
        options.pans[player] = pan
        return later { [self] in
            let applied = options.spatial ? pan : 0
            for one in heard.values where one.player == player {
                let consumer = one.consumer
                try await Self.media.run { consumer.value.setPan(applied) }
            }
        }
    }

    /// Turn stereo seat panning on or off across every heard stream.
    func setSpatial(_ spatial: Bool) -> Task<Void, any Error> {
        options.spatial = spatial
        return later { [self] in
            for one in heard.values {
                let pan = spatial ? (one.player.flatMap { options.pans[$0] } ?? 0) : 0
                let consumer = one.consumer
                try await Self.media.run { consumer.value.setPan(pan) }
            }
        }
    }

    /// The table's seats changed.
    func seats(_ seated: [VoiceIdentity]) {
        options.seated = seated
        let seats = keys.seats(seated)
        epoch?.seats = seats
    }

    /// The phone's network came back or changed: both transports start ICE again.
    func networkChanged() {
        for transport in [send, recv].compactMap({ $0 }) where states[transport.id] != "new" {
            recover(transport)
        }
    }

    func close() {
        shut()
        socket.close()
    }

    /// Try the phone's audio again after an interruption whose end never came.
    func resumeAudio() {
        guard let device else { return }
        Task { try? await Self.media.run { device.value.resumeAudio() } }
    }

    /// The microphone's level now, 0 to 1.
    func inputLevel() async -> Double {
        guard let device else { return 0 }
        return (try? await Self.media.run { device.value.inputLevel }) ?? 0
    }

    /// Each person's audio energy so far, by peer (inbound-rtp's totalAudioEnergy and
    /// totalSamplesDuration), from which the table tells who is speaking.
    func energies() async -> [String: NativeEnergy] {
        var found: [String: NativeEnergy] = [:]
        for one in heard.values {
            let consumer = one.consumer
            guard let text = try? await Self.media.run({ consumer.value.stats }) else { continue }
            for stat in NativeStats.parse(text) where stat["type"] as? String == "inbound-rtp" {
                if let energy = stat["totalAudioEnergy"] as? Double, let duration = stat["totalSamplesDuration"] as? Double {
                    found[one.peer] = NativeEnergy(energy: energy, duration: duration)
                }
            }
        }
        return found
    }

    /// The connection's round trip and the audio packets received and lost so far, for
    /// the table's quality mark.
    func connection() async -> NativeConnection {
        var reading = NativeConnection()
        for transport in [recv, send].compactMap({ $0 }) {
            let handle = transport.handle
            guard let text = try? await Self.media.run({ handle.value.stats }) else { continue }
            for stat in NativeStats.parse(text) {
                let type = stat["type"] as? String
                if type == "candidate-pair", stat["nominated"] as? Bool == true || stat["selected"] as? Bool == true,
                   let rtt = stat["currentRoundTripTime"] as? Double
                {
                    reading.rtt = max(reading.rtt ?? 0, rtt)
                }
                if type == "inbound-rtp", stat["kind"] as? String == "audio" {
                    reading.packets += (stat["packetsReceived"] as? Int) ?? 0
                    reading.lost += (stat["packetsLost"] as? Int) ?? 0
                }
            }
        }
        return reading
    }

    // MARK: Inside

    private func pause(_ paused: Bool) async throws {
        guard let producer, producerPaused != paused else { return }
        try await Self.media.run {
            if paused { producer.value.pause() } else { producer.value.resume() }
        }
        producerPaused = paused
        if paused {
            _ = try await socket.request(VoiceProducerPauseRequest())
        } else {
            _ = try await socket.request(VoiceProducerResumeRequest())
        }
    }

    private func pauseConsumer(_ one: NativeHeard, _ paused: Bool) async throws {
        if paused {
            _ = try await socket.request(VoiceConsumerPauseRequest(consumer: one.consumerID))
        } else {
            _ = try await socket.request(VoiceConsumerResumeRequest(consumer: one.consumerID))
        }
    }

    private func sendStatus() async throws {
        guard welcome.statuses == true else { return }
        _ = try await socket.request(options.status)
    }

    private func shut() {
        guard !closed else { return }
        closed = true
        commitTimer?.cancel()
        forgetTimers()
        keys.close()
        let consumers = heard.values.map(\.consumer)
        heard = [:]
        let (send, recv, producer, device) = (send?.handle, recv?.handle, producer, device)
        Task {
            try? await Self.media.run {
                // The microphone and the speaker stop now, not when WebRTC lets them go.
                device?.value.stopAudio()
                for consumer in consumers { consumer.value.close() }
                producer?.value.close()
                send?.value.close()
                recv?.value.close()
            }
        }
    }

    private func start() async throws {
        let tone = options.toneHertz
        let speakerTone = options.speakerToneHertz
        let device = try await Self.media.run {
            if let tone { return MediaHandle(RMMediaDevice(testToneHertz: tone)) }
            if let speakerTone { return MediaHandle(RMMediaDevice(phoneSpeakerAndToneHertz: speakerTone)) }
            return MediaHandle(RMMediaDevice())
        }
        self.device = device
        let handler: @Sendable (String) -> Void = { [weak self] event in
            Task { @MainActor in self?.audio(event) }
        }
        let microphone = options.microphone
        try await Self.media.run {
            device.value.setAudioEventHandler(handler)
            device.value.setMicrophoneAllowed(microphone)
        }
        let capabilities = try jsonText(welcome.routerRtpCapabilities)
        try await Self.media.run { try device.value.loadRouterRTPCapabilities(capabilities) }
        log("voice: in the room as \(welcome.peer) with \(welcome.peers.count) others")
        recv = try await transport(.recv)
        if options.microphone { send = try await transport(.send) }
        try await joinGroup(welcome.groupInfo)
        log("voice: in the group at epoch \(member?.epoch ?? 0) as leaf \(member?.leaf ?? -1)")
        try await produce()
        if producer != nil { log("voice: sending") }
        let status = options.status
        if status.muted || status.deafened || status.listening == true { try await sendStatus() }
        for peer in peers.values { try await consume(peer) }
        changed()
    }

    private func transport(_ direction: VoiceTransportCreateRequestDirection) async throws -> MediaTransport {
        guard let device else { throw VoiceFailure(description: "no device") }
        let info = try await socket.request(VoiceTransportCreateRequest(direction: direction))
        let ice = try jsonText(info.iceParameters)
        let candidates = try jsonText(.array(info.iceCandidates))
        let dtls = try jsonText(info.dtlsParameters)
        let signalling = TransportSignalling(socket: socket) { [weak self] id, state in
            Task { @MainActor in self?.transportChanged(id, state) }
        }
        let side: RMMediaDirection = direction == .send ? .send : .receive
        let handle = try await Self.media.run {
            MediaHandle(
                try device.value.transport(
                    with: side, transportId: info.transport, iceParameters: ice, iceCandidates: candidates,
                    dtlsParameters: dtls, delegate: signalling))
        }
        states[info.transport] = "new"
        return MediaTransport(id: info.transport, handle: handle, signalling: signalling)
    }

    private func transportChanged(_ id: String, _ given: String) {
        guard !closed, [send?.id, recv?.id].contains(id) else { return }
        // ICE's `completed` is connected as far as voice is concerned.
        let state = given == "completed" ? "connected" : given
        states[id] = state
        if state != "connecting" {
            connecting.removeValue(forKey: id)?.cancel()
        }
        let transport = [send, recv].compactMap { $0 }.first { $0.id == id }
        if state == "connected" {
            reached = true
            recovered(id)
        } else if state == "disconnected" || state == "failed", let transport {
            recover(transport)
        } else if state == "connecting", connecting[id] == nil, !reached, let transport {
            // It should not take long: a network that lets no audio through is found out
            // here, sooner than WebRTC says so.
            let wait = options.connect
            connecting[id] = Task { @MainActor [weak self] in
                try? await Task.sleep(for: wait)
                guard !Task.isCancelled, let self else { return }
                self.connecting[id] = nil
                if self.states[id] != "connected" { self.recover(transport) }
            }
        }
    }

    /// A transport lost its path. ICE starts again under new credentials; if it is not
    /// connected again in time, the session ends and the room makes another.
    private func recover(_ transport: MediaTransport) {
        guard !closed, recovering[transport.id] == nil, states[transport.id] != "closed" else { return }
        let wait = options.iceGiveUp
        recovering[transport.id] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled, let self else { return }
            self.recovering[transport.id] = nil
            if self.closed || self.states[transport.id] == "connected" { return }
            self.log("voice: the path to the media server did not come back")
            self.gaveUp = true
            self.socket.close()
        }
        guard welcome.restarts == true else { return }
        later { [self] in
            guard recovering[transport.id] != nil else { return }
            let answer = try await socket.request(VoiceTransportRestartRequest(transport: transport.id))
            let ice = try jsonText(answer.iceParameters)
            try await Self.media.run { try transport.handle.value.restartICE(withParameters: ice) }
            iceRestarts += 1
            log("voice: started ICE again")
            if states[transport.id] == "connected" { recovered(transport.id) }
        }
    }

    private func recovered(_ id: String) {
        recovering.removeValue(forKey: id)?.cancel()
    }

    private func forgetTimers() {
        for timer in Array(recovering.values) + Array(connecting.values) { timer.cancel() }
        recovering = [:]
        connecting = [:]
    }

    /// Make the group, or join it, starting again from whatever GroupInfo a refusal names.
    private func joinGroup(_ start: Base64?) async throws {
        guard let service = Data(base64Encoded: welcome.service), let group = Data(base64Encoded: welcome.group) else {
            throw VoiceFailure(description: "the welcome's keys are not base64")
        }
        var groupInfo = start
        for _ in 0..<10 {
            do {
                if let info = groupInfo {
                    guard let bytes = Data(base64Encoded: info) else { throw VoiceFailure(description: "bad GroupInfo") }
                    let candidate = try VoiceMember.join(identity: identity, groupInfo: bytes, service: service)
                    _ = try await socket.request(
                        VoiceGroupCommitRequest(
                            commit: candidate.commit.base64EncodedString(),
                            groupInfo: candidate.groupInfo.base64EncodedString()))
                    try await enter(candidate.member)
                } else {
                    let made = try VoiceMember.create(identity: identity, groupID: group, service: service)
                    _ = try await socket.request(VoiceGroupCreateRequest(groupInfo: made.groupInfo.base64EncodedString()))
                    try await enter(made.member)
                }
                return
            } catch let refusal as VoiceRefusal {
                guard case let .some(next) = refusal.groupInfo else { throw refusal }
                groupInfo = next
            }
        }
        throw VoiceFailure(description: "could not join the voice group")
    }

    private func enter(_ member: VoiceMember) async throws {
        self.member = member
        let epoch = try await keys.advance(member)
        self.epoch = epoch
        onEpoch?(epoch)
        changed()
    }

    private func audio(_ event: String) {
        guard !closed else { return }
        log("voice: audio \(event)")
        onAudio?(event)
    }

    private func produce() async throws {
        guard let send, options.microphone, producer == nil, silencedUntil == nil else { return }
        let frames = frames
        let tally = sealed
        let sealer = FrameSealer { frame in
            guard let sealed = frames.seal(frame) else {
                tally.unsent()
                return nil
            }
            tally.passed()
            return sealed
        }
        let bitrate = options.bitrate
        let noise = options.noiseSuppression
        // docs/voice.md: mono, in-band FEC, DTX, 64 kbps on average, 20 ms frames.
        let codec = try jsonText(
            .object([
                "opusStereo": .bool(false), "opusFec": .bool(true), "opusDtx": .bool(true),
                "opusMaxAverageBitrate": .number(Double(bitrate)), "opusPtime": .number(20),
            ]))
        let transport = send.handle
        producer = try await Self.media.run {
            MediaHandle(try transport.value.produceMicrophone(
                withCodecOptions: codec, maxBitrate: bitrate, noiseSuppression: noise, sealer: sealer))
        }
        producerPaused = false
        if !options.sending { try await pause(true) }
    }

    private func consume(_ peer: VoicePeerInfo) async throws {
        guard let recv, let device, let producerID = peer.producer, let leaf = peer.leaf else { return }
        if let existing = heard[peer.peer] {
            if existing.leaf == leaf && existing.producerID == producerID { return }
            // Someone who joined the group again seals as a new leaf: hear them anew.
            drop(existing)
        }
        guard let capabilities = try await Self.media.run({ device.value.recvRTPCapabilities }) else { return }
        let answer = try await socket.request(
            VoiceConsumeRequest(transport: recv.id, producer: producerID, rtpCapabilities: try jsonValue(capabilities)))
        let tally = FrameTally()
        let frames = frames
        let opener = FrameOpener { wire in
            switch frames.open(wire, from: leaf) {
            case let .opened(frame, _, _):
                tally.passed()
                return frame
            case let .refused(why):
                tally.refused(why)
                return nil
            }
        }
        let rtp = try jsonText(answer.rtpParameters)
        let transport = recv.handle
        let player = member?.roster.first { $0.leaf == leaf }?.identity?.player
        let volume = player.flatMap { options.volumes[$0] }
        let pan = options.spatial ? (player.flatMap { options.pans[$0] } ?? 0) : 0
        let consumer = try await Self.media.run {
            let made = try transport.value.consume(
                withId: answer.consumer, producerId: answer.producer, rtpParameters: rtp, opener: opener)
            if let volume { made.setGain(volume) }
            made.setPan(pan)
            return MediaHandle(made)
        }
        let muted = player.map { options.muted.contains($0) } ?? false
        let one = NativeHeard(
            peer: peer.peer, leaf: leaf, player: player, muted: muted, consumerID: answer.consumer,
            producerID: answer.producer, consumer: consumer, tally: tally)
        heard[peer.peer] = one
        // Consumers start paused at the service; a muted person's stays so, and everyone's
        // while this person is deafened.
        if !muted && !options.deafened { try await pauseConsumer(one, false) }
        changed()
    }

    private func drop(_ one: NativeHeard) {
        heard[one.peer] = nil
        let consumer = one.consumer
        Task { try? await Self.media.run { consumer.value.close() } }
        changed()
    }

    private func notice(_ notice: VoiceNotice) async throws {
        switch notice {
        case let .mls(message):
            guard let bytes = Data(base64Encoded: message.message) else { return }
            try await mls(bytes)
        case let .producer(message):
            peers[message.peer.peer] = message.peer
            try await consume(message.peer)
            changed()
        case let .consumerClosed(message):
            for one in heard.values where one.consumerID == message.consumer { drop(one) }
        case let .left(message):
            peers[message.peer] = nil
            if let one = heard[message.peer] { drop(one) }
            changed()
        case let .peer(message):
            // The service's whole view of that socket now, a listener's included.
            peers[message.peer.peer] = message.peer
            changed()
        case let .silenced(message):
            // Suspended from speaking: the service has closed this member's producer, and
            // says when it may send again (`until: null`).
            silencedUntil = message.until
            if message.until != nil, let producer {
                self.producer = nil
                try await Self.media.run { producer.value.close() }
            }
            if message.until == nil { try await produce() }
            changed()
        case .mediaReset:
            // Every transport is gone at the service: make them again and send again.
            forgetTimers()
            for one in heard.values { drop(one) }
            let (send, recv, producer) = (send?.handle, recv?.handle, producer)
            self.send = nil
            self.recv = nil
            self.producer = nil
            try await Self.media.run {
                producer?.value.close()
                send?.value.close()
                recv?.value.close()
            }
            self.recv = try await transport(.recv)
            if options.microphone { self.send = try await transport(.send) }
            try await produce()
            for peer in peers.values { try await consume(peer) }
            changed()
        case .unknown:
            return
        }
    }

    private func mls(_ message: Data) async throws {
        guard let member else { return }
        switch member.receive(message) {
        case let .rejected(reason):
            log("voice: the group refused a message: \(reason)")
            return
        case .removed:
            close()
            return
        case .commit:
            try await enter(member)
        case .proposal:
            break
        }
        plan()
    }

    /// Whose turn it is to commit the removals waiting: now at rank 0, else after the
    /// members ahead have each had their turn.
    private func plan() {
        commitTimer?.cancel()
        commitTimer = nil
        guard let rank = member?.commitRank else { return }
        if rank == 0 {
            later { [self] in try await commit() }
            return
        }
        let wait = options.commitTurn * rank
        commitTimer = Task { @MainActor [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled, let self else { return }
            self.later { [self] in try await self.commit() }
        }
    }

    private func commit() async throws {
        guard let member, member.commitRank != nil else { return }
        let candidate = try member.commit()
        do {
            _ = try await socket.request(
                VoiceGroupCommitRequest(
                    commit: candidate.commit.base64EncodedString(), groupInfo: candidate.groupInfo.base64EncodedString()))
        } catch let refusal as VoiceRefusal where refusal.error == .epochTaken {
            // Another commit took the epoch: the service is passing it on.
            return
        }
        try await enter(candidate.member)
        plan()
    }

    // MARK: For the checks

    /// What this member sees of the room now, for the checks and a debug build's tools.
    public func report() async -> NativeVoiceReport {
        var level = (0.0, 0.0)
        if let device {
            level = (try? await Self.media.run { (device.value.playoutLevel, device.value.playoutToneLevel) }) ?? level
        }
        var streams: [NativeVoiceReport.Stream] = []
        for one in heardNow {
            let consumer = one.consumer
            let counts = (try? await Self.media.run { (consumer.value.openedFrames, consumer.value.refusedFrames) }) ?? (0, 0)
            streams.append(
                NativeVoiceReport.Stream(
                    peer: one.peer, leaf: one.leaf, player: one.player, muted: one.muted, opened: Int(counts.0),
                    refusedAtBridge: Int(counts.1), tally: one.tally.value))
        }
        let states = transportStates
        return NativeVoiceReport(
            epoch: epoch?.epoch, leaf: leaf, code: epoch?.code ?? [], seatsOk: epoch?.seats.ok ?? false,
            send: states.send, recv: states.recv, sealed: sealed.value, heard: streams, people: people,
            playoutLevel: level.0, playoutToneLevel: level.1, iceRestarts: iceRestarts, silencedUntil: silencedUntil)
    }
}

/// What a member reports of the room, for the checks.
public struct NativeVoiceReport: Codable, Sendable, Equatable {
    public struct Stream: Codable, Sendable, Equatable {
        public var peer: String
        public var leaf: Int
        public var player: String?
        public var muted: Bool
        public var opened: Int
        public var refusedAtBridge: Int
        public var tally: FrameTally.Counts
    }

    public var epoch: UInt64?
    public var leaf: Int?
    public var code: [String]
    public var seatsOk: Bool
    public var send: String?
    public var recv: String?
    public var sealed: FrameTally.Counts
    public var heard: [Stream]
    public var people: [NativeVoicePerson]
    public var playoutLevel: Double
    public var playoutToneLevel: Double
    public var iceRestarts: Int
    public var silencedUntil: Int?
}

/// One person's audio energy so far (inbound-rtp), as the page's Playback reads it.
public struct NativeEnergy: Sendable, Equatable {
    public var energy: Double
    public var duration: Double
}

/// The connection's round trip in seconds, and the audio packets received and lost so far.
public struct NativeConnection: Sendable, Equatable {
    public var rtt: Double?
    public var packets = 0
    public var lost = 0
}

/// WebRTC's statistics as the bridge gives them: a JSON list of RTCStats objects.
enum NativeStats {
    static func parse(_ text: String) -> [[String: Any]] {
        guard let data = text.data(using: .utf8),
              let value = try? JSONSerialization.jsonObject(with: data)
        else { return [] }
        if let list = value as? [[String: Any]] { return list }
        if let map = value as? [String: [String: Any]] { return Array(map.values) }
        return []
    }
}
