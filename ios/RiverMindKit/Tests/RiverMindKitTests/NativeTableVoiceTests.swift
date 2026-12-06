import Foundation
import Testing
@testable import RiverMindKit

/// Table voice in the app's own code (P8.2): the page's TableVoice ported, over a stand-in
/// room. What it does with a real room is checked in the Simulator with browsers
/// (`ios/voice/test.sh room`, `ios/voice-crossplay.sh native`).
@MainActor struct NativeTableVoiceTests {
    /// A recorded table with two people, the guest seated in one of their seats.
    static var view: TableView {
        var view = AppVoiceTests.view
        view.practice = nil
        let humans = view.seats.compactMap { $0 }.filter { $0.kind == .human }
        view.you.seat = humans[0].seat
        if var me = view.seats[humans[0].seat] {
            me.stack = max(me.stack, 100)
            view.seats[humans[0].seat] = me
        }
        return view
    }

    static var other: SeatInfo { view.seats.compactMap { $0 }.filter { $0.kind == .human && $0.seat != view.you.seat }[0] }

    @MainActor final class Room: TableVoiceRoomLink {
        var people: [TableVoicePerson] = []
        var code: [String]? = ["amber", "birch", "cedar", "delta"]
        var seatsOk = true
        var silencedUntil: Int?
        var calls: [String] = []
        var sending: Bool?
        var status: VoicePeerStatus?
        var microphone: Bool?
        var energy: [String: TableVoiceEnergy] = [:]
        var closed = false

        func setMicrophone(_ on: Bool) async throws {
            microphone = on
            calls.append("microphone \(on)")
        }
        func setSending(_ sending: Bool) async throws { self.sending = sending }
        func setStatus(_ status: VoicePeerStatus) async throws { self.status = status }
        func deafen(_ deafened: Bool) async throws { calls.append("deafen \(deafened)") }
        func mute(player: String, _ muted: Bool) async throws { calls.append("mute \(player) \(muted)") }
        func setVolume(player: String, _ volume: Double) async throws { calls.append("volume \(player) \(volume)") }
        func setPan(player: String, _ pan: Double) async throws { calls.append("pan \(player) \(pan)") }
        func setSpatial(_ spatial: Bool) async throws { calls.append("spatial \(spatial)") }
        func setNoiseSuppression(_ on: Bool) async throws { calls.append("noise \(on)") }
        func setBitrate(_ bitrate: Int) async throws { calls.append("bitrate \(bitrate)") }
        func seats(_ seated: [TableVoiceSeat]) { calls.append("seats \(seated.count)") }
        func inputLevel() async -> Double { 0.2 }
        func energies() async -> [String: TableVoiceEnergy] { energy }
        func connection() async -> TableVoiceConnection? { TableVoiceConnection(rtt: 0.05, packets: 100, lost: 0) }
        func resumeAudio() { calls.append("resume") }
        func networkChanged() { calls.append("network") }
        func close() { closed = true }
        func describe() async -> String { "a stand-in" }
    }

    @MainActor final class Harness {
        var room = Room()
        var joins: [TableVoiceJoin] = []
        var events: TableVoiceEvents?
        var saved: Data?
        var allowed = true
        var offered = true
        var refuse: (any Error)?
        var voice: NativeTableVoice!

        init(stored: Data? = nil) {
            voice = NativeTableVoice(
                server: URL(string: "https://rivermindpoker.com")!,
                offer: { [unowned self] in offered },
                token: { table in VoiceTokenResponse(table: table, seat: 0, token: "t", url: "/voice") },
                join: { [unowned self] request, events in
                    if let refuse { throw refuse }
                    joins.append(request)
                    self.events = events
                    return room
                },
                microphone: { [unowned self] in allowed }, stored: stored,
                save: { [unowned self] in saved = $0 })
        }

        /// Seated with another person, after the site said whether it offers voice.
        func seat() async {
            voice.update(view: NativeTableVoiceTests.view, relations: [])
            await settle()
        }
    }

    /// Lets the tasks the voice started run.
    static func settle() async {
        for _ in 0..<50 { await Task.yield() }
    }

    @Test func seatedWithSomeoneTheCardAsksFirst() async {
        let harness = Harness()
        await harness.seat()
        #expect(harness.voice.phase == .offer)
        #expect(harness.voice.state.offered)
        #expect(harness.joins.isEmpty)
    }

    @Test func noVoiceWhereTheSiteOffersNoneOrAtPractice() async {
        let off = Harness()
        off.offered = false
        await off.seat()
        #expect(off.voice.phase == .idle)

        let practice = Harness()
        var view = Self.view
        view.practice = true
        practice.voice.update(view: view, relations: [])
        await Self.settle()
        #expect(practice.voice.phase == .idle)
    }

    @Test func joiningTalksAndRemembersTheChoice() async throws {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        #expect(harness.voice.phase == .in)
        #expect(harness.voice.mode == "talk")
        let join = try #require(harness.joins.first)
        #expect(join.microphone)
        #expect(join.url.absoluteString == "wss://rivermindpoker.com/voice")
        #expect(join.seated.count == 2)
        #expect(try await join.token() == "t", "the first token is the one fetched")
        #expect(harness.room.sending == true)
        #expect(harness.voice.state.live)
        #expect(harness.voice.state.code == ["amber", "birch", "cedar", "delta"])
        let mine = try #require(harness.voice.state.seats.first { $0.seat == Self.view.you.seat })
        #expect(mine.state == "talking")
        // The next table makes the same choice without asking.
        let next = Harness(stored: harness.saved)
        await next.seat()
        #expect(next.voice.phase == .in)
        #expect(next.joins.count == 1)
    }

    @Test func aRefusedMicrophoneListensAndSaysWhere() async throws {
        let harness = Harness()
        harness.allowed = false
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        #expect(harness.voice.phase == .in)
        #expect(harness.voice.mode == "listen")
        #expect(harness.voice.micProblem == NativeTableVoice.deniedText)
        #expect(try #require(harness.joins.first).microphone == false)
        #expect(harness.voice.state.live == false)
    }

    @Test func muteDeafenAndPushToTalkStopSending() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.voice.toggleSelfMute()
        await Self.settle()
        #expect(harness.room.sending == false)
        #expect(harness.room.status?.muted == true)
        #expect(harness.voice.announcement == "Your microphone is muted.")
        harness.voice.toggleSelfMute()
        harness.voice.toggleDeafen()
        await Self.settle()
        #expect(harness.room.calls.contains("deafen true"))
        #expect(harness.room.sending == false)
        harness.voice.toggleDeafen()
        harness.voice.command(.setPushToTalk(true))
        await Self.settle()
        #expect(harness.room.sending == false, "push-to-talk sends only while held")
        harness.voice.press()
        await Self.settle()
        #expect(harness.room.sending == true)
        harness.voice.background()
        await Self.settle()
        #expect(harness.room.sending == false, "leaving the front lets go")
    }

    @Test func listeningOnlyClosesTheMicrophoneAndSpeakingOpensIt() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.voice.listenOnly()
        await Self.settle()
        #expect(harness.room.microphone == false)
        #expect(harness.room.status?.listening == true)
        #expect(harness.voice.state.seats.first { $0.seat == Self.view.you.seat }?.state == "listening")
        harness.voice.speak()
        await Self.settle()
        #expect(harness.room.microphone == true)
        #expect(harness.room.sending == true)
    }

    @Test func leavingClosesTheRoomAtOnce() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.voice.leave()
        #expect(harness.room.closed)
        #expect(harness.voice.phase == .out)
        #expect(harness.voice.announcement == "You left voice.")
        #expect(harness.voice.state.seats.isEmpty)
    }

    @Test func aPersonsMuteAndVolumeAreKept() async throws {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        let ref = try #require(Self.other.ref)
        harness.voice.toggleMute(ref)
        harness.voice.setVolume(ref, 0.456)
        await Self.settle()
        #expect(harness.room.calls.contains("mute \(ref) true"))
        #expect(harness.room.calls.contains("volume \(ref) 0.46"))
        let kept = VoiceSettings.parse(harness.saved)
        #expect(kept.mute(ref) == true)
        #expect(kept.volume(ref) == 0.46)
    }

    @Test func othersSeatsShowWhatTheRoomSays() async throws {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        let other = Self.other
        harness.room.people = [
            TableVoicePerson(peer: "p2", player: other.ref, seat: other.seat, sending: true, muted: false, deafened: false)
        ]
        harness.events?.change?()
        #expect(harness.voice.state.seats.first { $0.seat == other.seat }?.state == "talking")
        harness.room.energy = ["p2": TableVoiceEnergy(energy: 0, duration: 1)]
        try await Task.sleep(for: .milliseconds(300))
        harness.room.energy = ["p2": TableVoiceEnergy(energy: 0.01, duration: 2)]
        try await Task.sleep(for: .milliseconds(300))
        #expect(harness.voice.state.seats.first { $0.seat == other.seat }?.speaking == true)
    }

    @Test func aCallPausesSendingUntilTheSoundIsBack() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.events?.audio?("interrupted")
        await Self.settle()
        #expect(harness.voice.state.notice == NativeTableVoice.pausedText)
        #expect(harness.room.sending == false)
        #expect(harness.voice.phase == .in, "voice is paused, not left")
        harness.voice.foreground()
        #expect(harness.room.calls.contains("resume"))
        harness.events?.audio?("resumed")
        await Self.settle()
        #expect(harness.voice.state.notice == nil)
        #expect(harness.room.sending == true)
    }

    @Test func aRoomThatEndsSaysWhy() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.events?.close?(VoiceSignalling.Close.full)
        #expect(harness.voice.phase == .failed)
        #expect(harness.voice.failure == NativeTableVoice.fullText)
        #expect(harness.room.closed)

        let unseated = Harness()
        await unseated.seat()
        unseated.voice.choose("join")
        await Self.settle()
        unseated.events?.close?(VoiceSignalling.Close.unseated)
        #expect(unseated.voice.phase == .out)
    }

    @Test func aFullServiceAtJoinSaysSo() async {
        let harness = Harness()
        harness.refuse = VoiceRefusal(error: .full, groupInfo: nil)
        await harness.seat()
        harness.voice.choose("listen")
        await Self.settle()
        #expect(harness.voice.phase == .failed)
        #expect(harness.voice.failure == NativeTableVoice.fullText)
    }

    @Test func strangersInTheGroupHoldTheMicrophone() async {
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        harness.events?.epoch?(["a", "b", "c", "d"], false)
        await Self.settle()
        #expect(harness.voice.strangers)
        #expect(harness.room.sending == false)
    }

    @Test func settingsReadWhatTheyCanAndKeepTheNewest() {
        #expect(VoiceSettings.parse(Data("nonsense".utf8)) == VoiceSettings())
        let read = VoiceSettings.parse(
            Data(#"{"choice":"listen","ask":true,"bitrate":12,"pushToTalk":"yes","volumes":[["a",3],["",1]],"mutes":[["b",true]]}"#.utf8))
        #expect(read.choice == "listen")
        #expect(read.ask)
        #expect(read.bitrate == 64000)
        #expect(read.pushToTalk == false)
        #expect(read.volume("a") == 2)
        #expect(read.volumes.count == 1)
        #expect(read.mute("b") == true)
        #expect(read.firstStep == "ask")
        var many = VoiceSettings()
        for n in 0..<(VoiceSettings.maxPeople + 5) { many.setVolume("p\(n)", 0.5) }
        #expect(many.volumes.count == VoiceSettings.maxPeople)
        #expect(many.volume("p0") == nil)
        #expect(VoiceSettings.parse(many.data) == many)
    }

    @Test func spatialPanMatchesSeatSideAndTogglesCleanly() async throws {
        #expect(NativeTableVoice.panFor(left: 50) == 0)
        #expect(NativeTableVoice.panFor(left: 0) == -0.7)
        #expect(NativeTableVoice.panFor(left: 100) == 0.7)
        #expect(NativeTableVoice.panFor(left: 25) == -0.35)
        let harness = Harness()
        await harness.seat()
        harness.voice.choose("join")
        await Self.settle()
        let join = try #require(harness.joins.first)
        #expect(join.spatial == true)
        let ref = try #require(Self.other.ref)
        #expect(join.pans[ref] == harness.voice.panOf(seat: Self.other.seat))
        harness.voice.command(.setSpatial(false))
        await Self.settle()
        #expect(harness.voice.state.spatial == false)
        #expect(harness.room.calls.contains("spatial false"))
        #expect(VoiceSettings.parse(harness.saved).spatial == false)
    }
}
