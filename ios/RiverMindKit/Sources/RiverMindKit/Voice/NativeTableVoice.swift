// Table voice at the table, in the app's own code (P8.2): a port of TableVoice in
// web/src/lib/nl/voice.svelte.ts over the native voice room (RiverMindVoice's
// NativeVoiceRoom, through `TableVoiceRoomLink`), in place of the site's page in a web
// view. What the table shows of voice and what its controls do are the page's: who is
// offered voice, the card and its remembered choice, mute, deafen, push-to-talk,
// listening only, each person's mute and volume, the code, the seats check and the
// voice service's suspension. A change to TableVoice lands here in the same commit.
//
// What differs is the phone's. Voice goes on in the background and with the screen
// locked (the `audio` background mode); a call or another app's audio pauses it, and the
// table says so until the sound is back. The microphone opens only while the person
// sends, never to listen, and closes the moment they leave voice. Playout runs in stereo
// with per-seat equal-power panning controlled by `VoiceSettings.spatial` (P16.3).

import Foundation
import Observation
import Synchronization

/// One person in the voice room, as the room reports them.
public struct TableVoicePerson: Equatable, Sendable {
    public var peer: String
    public var player: String?
    public var seat: Int?
    public var sending: Bool
    public var muted: Bool
    public var deafened: Bool

    public init(peer: String, player: String?, seat: Int?, sending: Bool, muted: Bool, deafened: Bool) {
        self.peer = peer
        self.player = player
        self.seat = seat
        self.sending = sending
        self.muted = muted
        self.deafened = deafened
    }
}

/// A seated person, for the room's check of the group's members.
public struct TableVoiceSeat: Equatable, Hashable, Sendable {
    public var player: String
    public var seat: Int
}

/// One person's audio energy so far, as inbound-rtp counts it.
public struct TableVoiceEnergy: Equatable, Sendable {
    public var energy: Double
    public var duration: Double

    public init(energy: Double, duration: Double) {
        self.energy = energy
        self.duration = duration
    }
}

/// The connection's round trip in seconds, and the audio packets received and lost so far.
public struct TableVoiceConnection: Equatable, Sendable {
    public var rtt: Double?
    public var packets: Int
    public var lost: Int

    public init(rtt: Double?, packets: Int, lost: Int) {
        self.rtt = rtt
        self.packets = packets
        self.lost = lost
    }
}

/// What a room is joined with, as the page's `VoiceRoom.join` options.
public struct TableVoiceJoin: Sendable {
    public var url: URL
    public var table: String
    /// The first token, then a fresh one for each reconnection.
    public var token: @Sendable () async throws -> String
    public var microphone: Bool
    public var seated: [TableVoiceSeat]
    public var muted: Set<String>
    public var volumes: [String: Double]
    public var pans: [String: Double] = [:]
    public var spatial = true
    public var sending: Bool
    public var status: VoicePeerStatus
    public var deafened: Bool
    public var bitrate: Int
    public var noiseSuppression: Bool
}

/// What a room tells the table, set before it connects.
@MainActor public final class TableVoiceEvents {
    public var epoch: ((_ code: [String], _ seatsOk: Bool) -> Void)?
    public var change: (() -> Void)?
    public var close: ((Int) -> Void)?
    public var reconnecting: (() -> Void)?
    public var reconnected: (() -> Void)?
    /// What happened to the phone's audio: "interrupted", "resumed", "route", "stopped" or
    /// "failed: <why>".
    public var audio: ((String) -> Void)?

    public init() {}
}

/// The voice room, as the table drives it: RiverMindVoice's NativeVoiceRoom in the app,
/// a stand-in in the tests.
@MainActor public protocol TableVoiceRoomLink: AnyObject {
    var people: [TableVoicePerson] { get }
    var code: [String]? { get }
    var seatsOk: Bool { get }
    /// Until when the voice service refuses this person's audio, in milliseconds.
    var silencedUntil: Int? { get }
    func setMicrophone(_ on: Bool) async throws
    func setSending(_ sending: Bool) async throws
    func setStatus(_ status: VoicePeerStatus) async throws
    func deafen(_ deafened: Bool) async throws
    func mute(player: String, _ muted: Bool) async throws
    func setVolume(player: String, _ volume: Double) async throws
    func setPan(player: String, _ pan: Double) async throws
    func setSpatial(_ spatial: Bool) async throws
    func setNoiseSuppression(_ on: Bool) async throws
    func setBitrate(_ bitrate: Int) async throws
    func seats(_ seated: [TableVoiceSeat])
    func inputLevel() async -> Double
    func energies() async -> [String: TableVoiceEnergy]
    func connection() async -> TableVoiceConnection?
    func resumeAudio()
    func networkChanged()
    func close()
    /// What the room reports of itself, for a debug build's log: never a key.
    func describe() async -> String
}

public typealias TableVoiceJoiner = @MainActor (TableVoiceJoin, TableVoiceEvents) async throws -> any TableVoiceRoomLink

/// Someone speaking: a level above the threshold, held a little after it drops
/// (`SpeakingGate` in playback.ts).
struct SpeakingGate {
    var threshold = 0.012
    var hold: Duration = .milliseconds(400)
    private var last: ContinuousClock.Instant?

    mutating func update(_ level: Double, _ now: ContinuousClock.Instant) -> Bool {
        if level >= threshold { last = now }
        guard let last else { return false }
        return now - last < hold
    }
}

@MainActor @Observable public final class NativeTableVoice {
    public enum Phase: String, Sendable {
        /// Not offered here: not seated, alone, at a practice table, or no voice on this site.
        case idle
        /// The voice card is up.
        case offer
        case joining
        case `in`
        /// The connection went and the room is coming back by itself.
        case reconnecting
        /// Offered, and the person is out of it: “Not now”, or they left voice.
        case out
        case failed
    }

    /// What the table says when the voice service has no room left (P4C.7).
    public static let fullText =
        "Table voice is full right now: as many people are talking across the site as it can carry. Try again in a few minutes. The table plays as before."
    /// The microphone was refused: the app's own words for where to allow it.
    public static let deniedText =
        "RiverMind may not use the microphone. To talk, allow it in Settings › RiverMind › Microphone, then press Join voice again. You can listen meanwhile."
    /// A call or another app has the sound.
    public static let pausedText = "Voice is paused while a call or another app has the sound. It comes back by itself."

    static let levelEvery: Duration = .milliseconds(100)
    static let speakingEvery: Duration = .milliseconds(200)
    static let qualityEvery: Duration = .seconds(2)

    public private(set) var phase = Phase.idle
    /// The site offers voice at all (`GET /api/voice`).
    public private(set) var offered = false
    /// `talk` with the microphone, or `listen` only.
    public private(set) var mode = "listen"
    public private(set) var selfMuted = false
    public private(set) var deafened = false
    /// Push-to-talk held.
    public private(set) var talking = false
    public private(set) var micProblem: String?
    public private(set) var failure: String?
    public private(set) var code: [String]?
    /// The group holds someone who is not seated here, so this phone sends nothing.
    public private(set) var strangers = false
    /// Until when the voice service refuses this person's audio (P4C.8), in milliseconds.
    public private(set) var silencedUntil: Double?
    public private(set) var quality: String?
    /// The microphone's level, 0 to 1, while it is open.
    public private(set) var level = 0.0
    public private(set) var settings: VoiceSettings
    /// The last change to this person's own voice, for VoiceOver.
    public private(set) var announcement = ""
    public private(set) var notice: String?
    /// A call or another app has the phone's sound.
    public private(set) var interrupted = false
    /// The table, for the seats' voice.
    public private(set) var view: TableView?

    private var people: [TableVoicePerson] = []
    private var speaking: [String: Bool] = [:]
    private var mySpeaking = false

    @ObservationIgnored private var relations: [RelationItem] = []
    @ObservationIgnored private var tableID: String?
    /// A choice was made at this table, so the card does not come up again by itself.
    @ObservationIgnored private var decided = false
    @ObservationIgnored private var eligible = false
    @ObservationIgnored private var room: (any TableVoiceRoomLink)?
    @ObservationIgnored private var events: TableVoiceEvents?
    @ObservationIgnored private var seated: [TableVoiceSeat]?
    @ObservationIgnored private var gate = SpeakingGate()
    @ObservationIgnored private var gates: [String: SpeakingGate] = [:]
    @ObservationIgnored private var heardEnergy: [String: TableVoiceEnergy] = [:]
    @ObservationIgnored private var lost: (packets: Int, lost: Int)?
    @ObservationIgnored private var watching: [Task<Void, Never>] = []
    @ObservationIgnored private var joining = 0
    @ObservationIgnored private var offerAsked = false
    @ObservationIgnored private var destroyed = false

    @ObservationIgnored private let server: URL
    @ObservationIgnored private let fetchOffer: @MainActor () async throws -> Bool
    @ObservationIgnored private let fetchToken: @MainActor (String) async throws -> VoiceTokenResponse
    @ObservationIgnored private let joinRoom: TableVoiceJoiner
    @ObservationIgnored private let askMicrophone: @MainActor () async -> Bool
    @ObservationIgnored private let save: (Data) -> Void
    @ObservationIgnored public var log: (String) -> Void = { _ in }

    /// - Parameters:
    ///   - server: the site the app plays on, whose voice service the room joins.
    ///   - offer: whether the site offers voice (`GET /api/voice`).
    ///   - token: a voice token for a table (`POST /api/tables/{id}/voice`).
    ///   - join: joins the room (RiverMindVoice's NativeVoiceRoom in the app).
    ///   - microphone: asks the phone for the microphone, once; whether it was allowed.
    ///   - stored: the settings as last saved, and where to save them.
    public init(
        server: URL, offer: @escaping @MainActor () async throws -> Bool,
        token: @escaping @MainActor (String) async throws -> VoiceTokenResponse, join: @escaping TableVoiceJoiner,
        microphone: @escaping @MainActor () async -> Bool, stored: Data?, save: @escaping (Data) -> Void
    ) {
        self.server = server
        fetchOffer = offer
        fetchToken = token
        joinRoom = join
        askMicrophone = microphone
        settings = VoiceSettings.parse(stored)
        self.save = save
    }

    public var inVoice: Bool { phase == .in || phase == .reconnecting }

    /// The microphone is open and sending: the table always shows it.
    public var live: Bool { inVoice && sendingNow }

    /// What the table's screens show, as the page's bridge posts it.
    public var state: VoiceState {
        let mine = view?.you.seat
        var seats: [SeatVoiceState] = []
        for case let seat? in view?.seats ?? [] where seat.kind == .human {
            guard let ref = seat.ref, let shown = self.seat(seat.seat, ref: ref, mine: seat.seat == mine) else { continue }
            seats.append(shown)
        }
        return VoiceState(
            phase: phase.rawValue, offered: offered, mode: mode, inVoice: inVoice, live: live,
            speakingSelf: mySpeaking, selfMuted: selfMuted, deafened: deafened, talking: talking,
            pushToTalk: settings.pushToTalk, micProblem: micProblem, denoiseProblem: nil, failure: failure, code: code,
            strangers: strangers, silencedUntil: silencedUntil, quality: quality, needsGesture: false,
            announcement: announcement, notice: notice, denoise: settings.denoise, bitrate: settings.bitrate,
            ask: settings.ask, spatial: settings.spatial, seats: seats)
    }

    /// What this phone hears of each person (the page's `diagnostics().heard`), for a debug
    /// build's checks: whose seat, the gain their volume gives them, and whether sound is
    /// arriving from them now. Never a key.
    public var heard: [HeardVoice] {
        people.filter { $0.player != nil }.map { person in
            HeardVoice(
                seat: person.seat, gain: person.player.map(volumeOf) ?? 1,
                speaking: speaking[person.peer] ?? false)
        }
    }

    /// What a seat shows of its person's voice.
    func seat(_ seat: Int, ref: String, mine: Bool) -> SeatVoiceState? {
        guard inVoice else { return nil }
        if mine {
            let state =
                deafened ? "deafened" : mode == "listen" ? "listening" : sendingNow ? "talking" : "muted"
            return SeatVoiceState(seat: seat, ref: ref, state: state, speaking: mySpeaking, mutedByMe: false, volume: 1)
        }
        let mutedByMe = isMuted(ref)
        let volume = volumeOf(ref)
        guard let person = people.first(where: { $0.seat == seat && $0.player == ref }) else {
            return SeatVoiceState(seat: seat, ref: ref, state: "out", speaking: false, mutedByMe: mutedByMe, volume: volume)
        }
        let state =
            person.deafened ? "deafened" : person.muted ? "muted" : person.sending ? "talking" : "listening"
        let speaking = !mutedByMe && !deafened && (self.speaking[person.peer] ?? false)
        return SeatVoiceState(seat: seat, ref: ref, state: state, speaking: speaking, mutedByMe: mutedByMe, volume: volume)
    }

    /// This person's own mute of `ref`, or the one their P4.5 mute gives.
    public func isMuted(_ ref: String) -> Bool {
        if let own = settings.mute(ref) { return own }
        return relations.contains { $0.ref == ref && $0.kind == .mute }
    }

    public func volumeOf(_ ref: String) -> Double { settings.volume(ref) ?? 1 }

    /// How far left (-1) or right (+1) a voice comes from, matching web/src/lib/voice/playback.ts `panFor`.
    public static func panFor(left: Double, spread: Double = 0.7) -> Double {
        let pan = ((left - 50) / 50) * spread
        return max(-spread, min(spread, (pan * 100).rounded() / 100))
    }

    public func panOf(seat: Int?) -> Double {
        guard let view, let seat else { return 0 }
        let count = view.settings.seatCount
        let spots = TableLayout.places(count, .wide)
        let place = TableLayout.placeOf(seat, anchor: view.you.seat, count: count)
        guard spots.indices.contains(place) else { return 0 }
        return Self.panFor(left: spots[place].left)
    }

    private func allPans() -> [String: Double] {
        guard let view else { return [:] }
        var pans: [String: Double] = [:]
        for case let seat? in view.seats where seat.kind == .human && seat.seat != view.you.seat {
            guard let ref = seat.ref else { continue }
            pans[ref] = panOf(seat: seat.seat)
        }
        return pans
    }

    private func place() {
        guard let room else { return }
        let pans = allPans()
        Task {
            for (ref, pan) in pans {
                try? await room.setPan(player: ref, pan)
            }
        }
    }

    // MARK: The table

    /// The table changed: who is seated, and whether this person may be in voice.
    public func update(view: TableView, relations: [RelationItem]) {
        guard !destroyed else { return }
        let relationsChanged = relations != self.relations
        let before = self.relations
        self.relations = relations
        if view.tableID != tableID {
            leaveRoom(announce: false)
            tableID = view.tableID
            decided = false
            phase = .idle
        }
        self.view = view
        if !offerAsked {
            offerAsked = true
            Task { [weak self] in
                guard let self else { return }
                do {
                    offered = try await fetchOffer()
                    if let view = self.view { update(view: view, relations: self.relations) }
                } catch {
                    offered = false
                }
            }
        }
        let mine = view.you.seat
        let me = mine.flatMap { view.seats.indices.contains($0) ? view.seats[$0] : nil }
        let humans = view.seats.compactMap { $0 }.filter { $0.kind == .human }
        let wasEligible = eligible
        eligible =
            offered && view.practice != true && me != nil
            && !(me!.stack == 0 && !me!.inHand && view.you.pendingRebuy == 0) && humans.count >= 2
        guard eligible else {
            if phase != .idle { leaveRoom(announce: false) }
            phase = .idle
            return
        }
        if !wasEligible && phase == .idle { arrive() }
        let seats = humans.compactMap { one in one.ref.map { TableVoiceSeat(player: $0, seat: one.seat) } }
        if seats != seated {
            seated = seats
            room?.seats(seats)
            place()
        }
        if relationsChanged { self.relationsChanged(before) }
    }

    /// Seated with someone: offer voice, or do what this phone chose last time.
    private func arrive() {
        if decided {
            phase = .out
            return
        }
        switch settings.firstStep {
        case "ask": phase = .offer
        case "not-now": phase = .out
        default: Task { await join(talking: settings.firstStep == "join") }
        }
    }

    // MARK: The controls

    /// A tap, as the page's bridge takes it.
    public func command(_ command: VoiceCommand) {
        switch command {
        case let .choose(choice): choose(choice)
        case .offer: offer()
        case .leave: leave()
        case .speak: speak()
        case .listenOnly: listenOnly()
        case .resumeSound: resumeAudio()
        case .toggleSelfMute: toggleSelfMute()
        case .toggleDeafen: toggleDeafen()
        case .press: press()
        case .release: release()
        case let .toggleMute(ref): toggleMute(ref)
        case let .setVolume(ref, volume): setVolume(ref, volume)
        case let .setPushToTalk(value): setPushToTalk(value)
        case let .setDenoise(value): setDenoise(value)
        case let .setBitrate(value): setBitrate(value)
        case let .setAsk(value): change { $0.ask = value }
        case let .setSpatial(value): setSpatial(value)
        }
    }

    /// The card's buttons.
    public func choose(_ choice: String) {
        decided = true
        if !settings.ask { change { $0.choice = choice } }
        if choice == "not-now" {
            phase = .out
            return
        }
        Task { await join(talking: choice == "join") }
    }

    /// Open the card again, from the bar.
    public func offer() {
        if phase == .out || phase == .failed {
            failure = nil
            phase = .offer
        }
    }

    /// Leave voice: out until the person joins again here, the microphone closed now.
    public func leave() {
        decided = true
        leaveRoom(announce: true)
        phase = .out
    }

    /// Start the microphone, for someone listening only.
    public func speak() {
        Task {
            guard await openMic() else { return }
            try? await room?.setMicrophone(true)
            await apply()
        }
    }

    /// Stop the microphone and keep listening.
    public func listenOnly() {
        mode = "listen"
        closeMic()
        Task {
            try? await room?.setMicrophone(false)
            await apply()
        }
    }

    public func toggleSelfMute() {
        guard inVoice, mode != "listen" else { return }
        selfMuted.toggle()
        announcement = selfMuted ? "Your microphone is muted." : "Your microphone is on."
        Task { await apply() }
    }

    public func toggleDeafen() {
        guard inVoice else { return }
        deafened.toggle()
        announcement =
            deafened ? "Voice is silenced: you hear nobody, and your microphone is off." : "You hear the table again."
        let deafened = deafened
        Task {
            try? await room?.deafen(deafened)
            await apply()
        }
    }

    /// Push-to-talk, held and let go.
    public func press() {
        guard settings.pushToTalk, !talking else { return }
        talking = true
        Task { await apply() }
    }

    public func release() {
        guard talking else { return }
        talking = false
        Task { await apply() }
    }

    public func toggleMute(_ ref: String) {
        let muted = !isMuted(ref)
        change { $0.setMute(ref, muted) }
        Task { try? await room?.mute(player: ref, muted) }
    }

    public func setVolume(_ ref: String, _ volume: Double) {
        let value = VoiceSettings.clampVolume(volume)
        change { $0.setVolume(ref, value) }
        Task { try? await room?.setVolume(player: ref, value) }
    }

    private func setPushToTalk(_ value: Bool) {
        change { $0.pushToTalk = value }
        talking = false
        Task { await apply() }
    }

    private func setDenoise(_ value: Bool) {
        change { $0.denoise = value }
        Task { try? await room?.setNoiseSuppression(value) }
    }

    private func setBitrate(_ value: Int) {
        guard VoiceSettings.bitrates.contains(value) else { return }
        change { $0.bitrate = value }
        Task { try? await room?.setBitrate(value) }
    }

    private func setSpatial(_ value: Bool) {
        change { $0.spatial = value }
        Task { try? await room?.setSpatial(value) }
    }

    // MARK: The phone

    /// The app left the front: a held push-to-talk ends, as a page's blur ends it. Voice
    /// itself goes on.
    public func background() {
        release()
    }

    /// The app is in front again: sound that a call took and never gave back is tried again.
    public func foreground() {
        if interrupted { resumeAudio() }
    }

    /// The phone is back on a network, perhaps another.
    public func networkChanged() {
        room?.networkChanged()
    }

    private func resumeAudio() {
        room?.resumeAudio()
    }

    /// What the room reports of itself now, for a debug build's log.
    public func describe() async -> String? {
        await room?.describe()
    }

    public func destroy() {
        destroyed = true
        leaveRoom(announce: false)
    }

    // MARK: Inside

    private func change(_ edit: (inout VoiceSettings) -> Void) {
        edit(&settings)
        save(settings.data)
    }

    private var sendingNow: Bool {
        mode == "talk" && !selfMuted && !deafened && !strangers && silencedUntil == nil && !interrupted
            && (!settings.pushToTalk || talking)
    }

    /// What everyone else is told of this person: listening only, once they chose it
    /// after joining with the microphone, shows them so on every seat.
    private var status: VoicePeerStatus {
        VoicePeerStatus(muted: selfMuted, deafened: deafened, listening: mode == "listen" ? true : nil)
    }

    private func apply() async {
        guard let room else { return }
        try? await room.setSending(sendingNow)
        try? await room.setStatus(status)
    }

    /// Ask for the microphone; the room opens it when it sends.
    private func openMic() async -> Bool {
        micProblem = nil
        let allowed = await askMicrophone()
        guard !destroyed, eligible else { return false }
        guard allowed else {
            mode = "listen"
            micProblem = Self.deniedText
            log("voice: no microphone (denied)")
            return false
        }
        mode = "talk"
        return true
    }

    private func closeMic() {
        level = 0
        mySpeaking = false
    }

    private func join(talking withMic: Bool) async {
        guard let tableID, view != nil else { return }
        joining += 1
        let attempt = joining
        failure = nil
        phase = .joining
        if !withMic {
            mode = "listen"
        } else {
            _ = await openMic()
        }
        guard attempt == joining, eligible else { return }
        do {
            let first = try await fetchToken(tableID)
            let fetch = fetchToken
            let fresh = FirstToken(first.token)
            let token: @Sendable () async throws -> String = {
                if let given = fresh.take() { return given }
                return try await fetch(tableID).token
            }
            guard let url = socketURL(first.url) else { throw URLError(.badURL) }
            let muted = Set(view?.seats.compactMap { $0?.ref }.filter { isMuted($0) } ?? [])
            let volumes = Dictionary(settings.volumes.map { ($0.ref, $0.value) }, uniquingKeysWith: { $1 })
            let pans = allPans()
            let request = TableVoiceJoin(
                url: url, table: tableID, token: token, microphone: mode == "talk", seated: seated ?? [],
                muted: muted, volumes: volumes, pans: pans, spatial: settings.spatial, sending: sendingNow,
                status: status, deafened: deafened, bitrate: settings.bitrate, noiseSuppression: settings.denoise)
            let events = TableVoiceEvents()
            listen(to: events)
            self.events = events
            let room = try await joinRoom(request, events)
            guard attempt == joining, eligible, !destroyed else {
                room.close()
                return
            }
            self.room = room
            phase = .in
            changed()
            watch()
            await apply()
        } catch {
            guard attempt == joining else { return }
            events = nil
            closeMic()
            phase = .failed
            if let refusal = error as? VoiceRefusal, refusal.error == .full {
                failure = Self.fullText
            } else {
                failure = "Voice could not start: \(Self.describe(error)). The table plays as before."
            }
        }
    }

    private func listen(to events: TableVoiceEvents) {
        events.epoch = { [weak self, weak events] code, seatsOk in
            guard let self, events != nil, self.events === events else { return }
            epoch(code, seatsOk)
        }
        events.change = { [weak self, weak events] in
            guard let self, events != nil, self.events === events else { return }
            changed()
        }
        events.close = { [weak self, weak events] code in
            guard let self, events != nil, self.events === events else { return }
            closed(code)
        }
        events.reconnecting = { [weak self, weak events] in
            guard let self, events != nil, self.events === events, room != nil else { return }
            phase = .reconnecting
        }
        events.reconnected = { [weak self, weak events] in
            guard let self, events != nil, self.events === events, room != nil else { return }
            phase = .in
            changed()
        }
        events.audio = { [weak self, weak events] event in
            guard let self, events != nil, self.events === events else { return }
            audio(event)
        }
    }

    private func audio(_ event: String) {
        switch event {
        case "interrupted":
            interrupted = true
            talking = false
            notice = Self.pausedText
            announcement = Self.pausedText
            Task { await apply() }
        case "resumed":
            guard interrupted else { return }
            interrupted = false
            if notice == Self.pausedText { notice = nil }
            announcement = "Voice is back."
            Task { await apply() }
        default:
            if event.hasPrefix("failed") { log("voice: \(event)") }
        }
    }

    /// The voice service's WebSocket on the app's server.
    private func socketURL(_ path: String) -> URL? {
        guard var parts = URLComponents(url: server, resolvingAgainstBaseURL: false) else { return nil }
        parts.scheme = parts.scheme == "https" ? "wss" : "ws"
        parts.path = path
        parts.query = nil
        return parts.url
    }

    private func closed(_ code: Int) {
        leaveRoom(announce: false)
        guard let why = Self.closedWhy(code) else {
            phase = eligible ? .out : .idle
            return
        }
        phase = .failed
        failure = why
    }

    private func leaveRoom(announce: Bool) {
        joining += 1
        for task in watching { task.cancel() }
        watching = []
        events = nil
        room?.close()
        room = nil
        people = []
        speaking = [:]
        gates = [:]
        heardEnergy = [:]
        closeMic()
        code = nil
        strangers = false
        silencedUntil = nil
        quality = nil
        talking = false
        interrupted = false
        if notice == Self.pausedText { notice = nil }
        lost = nil
        if announce { announcement = "You left voice." }
    }

    private func epoch(_ code: [String], _ seatsOk: Bool) {
        self.code = code
        let strangers = !seatsOk
        if strangers != self.strangers {
            self.strangers = strangers
            Task { await apply() }
        }
    }

    private func changed() {
        guard let room else { return }
        people = room.people
        place()
        if let code = room.code { epoch(code, room.seatsOk) }
        let until = room.silencedUntil.map(Double.init)
        if until != silencedUntil {
            silencedUntil = until
            announcement =
                until == nil
                ? "You can speak in voice again." : "Your speaking in voice is suspended for now. You can still listen."
            Task { await apply() }
        }
    }

    private func relationsChanged(_ before: [RelationItem]) {
        func kind(_ list: [RelationItem], _ ref: String) -> RelationKind? { list.first { $0.ref == ref }?.kind }
        var seen = Set<String>()
        for ref in (before + relations).map(\.ref) where seen.insert(ref).inserted {
            if settings.mute(ref) != nil { continue }
            if (kind(before, ref) == .mute) != (kind(relations, ref) == .mute) {
                let muted = isMuted(ref)
                Task { try? await room?.mute(player: ref, muted) }
            }
        }
    }

    /// The meter, this person's own ring, everyone's rings and the connection's quality.
    private func watch() {
        for task in watching { task.cancel() }
        watching = [
            Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: Self.levelEvery)
                    guard let self, let room else { return }
                    let level = mode == "talk" ? await room.inputLevel() : 0
                    self.level = level
                    let speaking = sendingNow && gate.update(level, .now)
                    if speaking != mySpeaking { mySpeaking = speaking }
                }
            },
            Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: Self.speakingEvery)
                    guard let self, let room else { return }
                    hear(await room.energies())
                }
            },
            Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: Self.qualityEvery)
                    guard let self, let room else { return }
                    measure(await room.connection())
                }
            },
        ]
    }

    /// Who is speaking, from each stream's energy since the last reading.
    private func hear(_ energies: [String: TableVoiceEnergy]) {
        let now = ContinuousClock.now
        var next = speaking.filter { energies[$0.key] != nil }
        for (peer, reading) in energies {
            let before = heardEnergy[peer]
            heardEnergy[peer] = reading
            guard let before, reading.duration > before.duration else { continue }
            let level = ((reading.energy - before.energy) / (reading.duration - before.duration)).squareRoot()
            var gate = gates[peer] ?? SpeakingGate()
            next[peer] = gate.update(level.isFinite ? level : 0, now)
            gates[peer] = gate
        }
        if next != speaking { speaking = next }
    }

    private func measure(_ reading: TableVoiceConnection?) {
        guard let reading, let rtt = reading.rtt else {
            quality = nil
            return
        }
        let before = lost
        lost = (reading.packets, reading.lost)
        let got = before.map { reading.packets - $0.packets } ?? 0
        let missed = before.map { reading.lost - $0.lost } ?? 0
        let loss = got + missed > 0 ? Double(missed) / Double(got + missed) : 0
        quality = rtt < 0.25 && loss < 0.02 ? "good" : rtt < 0.5 && loss < 0.08 ? "fair" : "poor"
    }

    /// Why a room ended, for the table; nil when it ended because the person left the seat.
    public static func closedWhy(_ code: Int) -> String? {
        switch code {
        case VoiceSignalling.Close.unseated: nil
        case VoiceSignalling.Close.full: fullText
        case VoiceSignalling.Close.unreachable:
            "Voice could not connect from this network: it may block the port voice uses. The table plays as before."
        case VoiceSignalling.Close.replaced: "Voice moved to another device or tab of yours at this table."
        case VoiceSignalling.Close.removed: "You were taken out of the voice group. Join again to come back."
        case VoiceSignalling.Close.unauthorised: "The voice service did not accept the app. Join again to try once more."
        case VoiceSignalling.Close.protocol:
            "Table voice has been updated since this version of RiverMind. Update the app to use it."
        default: "The connection to voice was lost. Join again to come back."
        }
    }

    private static func describe(_ error: any Error) -> String {
        if let refusal = error as? VoiceRefusal { return "the voice service refused (\(refusal.error.rawValue))" }
        return (error as? LocalizedError)?.errorDescription ?? String(describing: error)
    }
}

/// The token a join started with, handed out once.
private final class FirstToken: Sendable {
    private let token: Mutex<String?>
    init(_ token: String) { self.token = Mutex(token) }
    func take() -> String? { token.withLock { value in defer { value = nil }; return value } }
}
