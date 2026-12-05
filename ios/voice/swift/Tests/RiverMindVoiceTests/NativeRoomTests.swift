// The app's native voice session in one room with browsers (P8.2 slice 2), in the
// Simulator: `ios/voice/test.sh room` starts web/voice/check/native-room.native.ts,
// which seats a person in Chromium and one in Firefox in a table's voice room on the
// voice service and serves this test its seat (RIVERMIND_NATIVE_ROOM). The session
// joins as the third seat with a test tone for its microphone, and at each step posts
// what it sees and waits for the browsers' side to check what they see of it.

import AVFAudio
import Foundation
import RiverMindKit
import RiverMindMLS
import RiverMindVoice
import Testing

let harness = ProcessInfo.processInfo.environment["RIVERMIND_NATIVE_ROOM"].flatMap(URL.init(string:))

struct HarnessError: Error, CustomStringConvertible {
    let description: String
}

struct JoinInfo: Decodable {
    struct Seat: Decodable {
        let player: String
        let seat: Int
    }
    let url: String
    let table: String
    let seated: [Seat]
    let player: String
    let seat: Int
}

func harnessCall(_ path: String, post body: Data? = nil) async throws -> Data {
    var request = URLRequest(url: harness!.appending(path: path))
    request.timeoutInterval = 240
    if let body {
        request.httpMethod = "POST"
        request.httpBody = body
        request.setValue("application/json", forHTTPHeaderField: "content-type")
    }
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
        throw HarnessError(description: "\(path): \(String(decoding: data, as: UTF8.self))")
    }
    return data
}

/// Post this step's report and wait for the browsers' verdict on it.
func step(_ name: String, _ report: NativeVoiceReport) async throws {
    print("native room: \(name): epoch \(report.epoch ?? 0), leaf \(report.leaf ?? -1), code \(report.code)")
    _ = try await harnessCall("native/\(name)", post: try JSONEncoder().encode(report))
    struct Verdict: Decodable {
        let ok: Bool
        let error: String?
    }
    let verdict = try JSONDecoder().decode(Verdict.self, from: try await harnessCall("verdict/\(name)"))
    if !verdict.ok { throw HarnessError(description: "\(name): \(verdict.error ?? "failed")") }
}

@MainActor
func current(_ room: NativeVoiceRoom) async throws -> NativeVoiceReport {
    guard let report = await room.report() else { throw HarnessError(description: "the room has no session") }
    return report
}

/// Wait until the room's report passes `check`, and give it back.
@MainActor
func until(
    _ room: NativeVoiceRoom, _ what: String, seconds: Double = 60, _ check: (NativeVoiceReport) -> Bool
) async throws -> NativeVoiceReport {
    let deadline = ContinuousClock.now + .seconds(seconds)
    var last: NativeVoiceReport?
    var said = ContinuousClock.now
    while ContinuousClock.now < deadline {
        if let report = await room.report() {
            last = report
            if ContinuousClock.now - said > .seconds(10) {
                said = .now
                print("native room: waiting for \(what): \(report)")
            }
            if check(report) { return report }
        }
        try await Task.sleep(for: .milliseconds(250))
    }
    throw HarnessError(description: "\(what): \(String(describing: last))")
}

/// Frames opened from each person over a while, by leaf.
@MainActor
func opened(_ room: NativeVoiceRoom, over: Duration = .milliseconds(1500)) async throws -> [Int: Int] {
    let before = try await current(room)
    try await Task.sleep(for: over)
    let after = try await current(room)
    var grew: [Int: Int] = [:]
    for stream in after.heard {
        grew[stream.leaf] = stream.opened - (before.heard.first { $0.leaf == stream.leaf }?.opened ?? 0)
    }
    return grew
}

/// Two browsers heard, their audio opened and played, nothing refused, and the epoch
/// the same a second later: everyone is in.
@MainActor
func settled(_ room: NativeVoiceRoom, unlike: [String]? = nil) async throws -> NativeVoiceReport {
    var previous: NativeVoiceReport?
    return try await until(room, "everyone heard", seconds: 90) { report in
        defer { previous = report }
        let heard =
            report.heard.count == 2 && report.people.count == 2 && report.seatsOk && report.code.count == 4
            && report.heard.allSatisfy { $0.opened > 50 && $0.tally.refused.isEmpty && $0.refusedAtBridge == 0 }
            && report.sealed.frames > 50 && report.send == "connected" && report.recv == "connected"
            && report.playoutLevel > 0.005 && (unlike == nil || report.code != unlike)
        return heard && previous?.epoch == report.epoch && previous?.code == report.code
    }
}

@MainActor
@Suite(.serialized, .enabled(if: harness != nil, "needs ios/voice/test.sh room"))
struct NativeRoomTests {
    @Test(.timeLimit(.minutes(10))) func sharesARoomWithBrowsers() async throws {
        let join = try JSONDecoder().decode(JoinInfo.self, from: try await harnessCall("join"))
        print("native room: joining \(join.table) at \(join.url) as seat \(join.seat)")
        let seated = join.seated.map { VoiceIdentity(player: $0.player, seat: $0.seat) }
        var options = NativeVoiceOptions(url: URL(string: join.url)!, table: join.table, microphone: true, seated: seated)
        // RIVERMIND_NATIVE_ROOM_AUDIO=phone: the phone's own audio device (AVAudioEngine, the
        // Simulator's speaker) with a tone for its microphone, as the app's debug build has it;
        // otherwise the test tone device, which touches no audio hardware.
        let phone = ProcessInfo.processInfo.environment["RIVERMIND_NATIVE_ROOM_AUDIO"] == "phone"
        if phone {
            options.speakerToneHertz = 733
        } else {
            options.toneHertz = 733
        }
        let fetch: @Sendable () async throws -> String = {
            struct Token: Decodable { let token: String }
            return try JSONDecoder().decode(Token.self, from: try await harnessCall("token")).token
        }
        let room = try await NativeVoiceRoom.join(options: options, token: .fetch(fetch)) { room in
            room.log = { print("native room: \($0)") }
        }
        print("native room: joined")
        defer { room.close() }
        let others = seated.filter { $0.seat != join.seat }

        // 1. In: one group with the browsers, each heard and hearing.
        let joined = try await settled(room)
        #expect(Set(joined.people.compactMap(\.seat)) == Set(others.map(\.seat)))
        try await step("joined", joined)

        // 2. A mute of oneself stops the audio at the phone and at the service.
        try await room.setSending(false)
        try await room.setStatus(VoicePeerStatus(muted: true, deafened: false))
        try await step("muted", try await current(room))
        try await room.setSending(true)
        try await room.setStatus(VoicePeerStatus(muted: false, deafened: false))
        try await step("unmuted", try await current(room))

        // 3. Deafened, nothing more is heard; everyone is told.
        try await room.deafen(true)
        try await room.setStatus(VoicePeerStatus(muted: false, deafened: true))
        try await Task.sleep(for: .milliseconds(500))
        let deaf = try await opened(room)
        #expect(deaf.values.allSatisfy { $0 < 5 }, "deafened, yet heard \(deaf)")
        try await step("deafened", try await current(room))
        try await room.deafen(false)
        try await room.setStatus(VoicePeerStatus(muted: false, deafened: false))
        try await Task.sleep(for: .milliseconds(500))
        #expect(try await opened(room).values.allSatisfy { $0 > 25 })

        // 4. A mute of one person stops theirs alone; a volume turns one down.
        let first = try #require(joined.heard.first { $0.player == others[0].player })
        let second = try #require(joined.heard.first { $0.player == others[1].player })
        try await room.mute(player: others[0].player, true)
        try await Task.sleep(for: .milliseconds(500))
        var grew = try await opened(room)
        #expect((grew[first.leaf] ?? 0) < 5, "muted, yet heard: \(grew)")
        #expect((grew[second.leaf] ?? 0) > 25, "not muted, yet unheard: \(grew)")
        let one = try await current(room).playoutLevel
        try await room.setVolume(player: others[1].player, 0)
        let silent = try await until(room, "silent with one muted and one at volume 0", seconds: 10) {
            $0.playoutLevel < 0.2 * one
        }
        print("native room: level \(one) with one person, \(silent.playoutLevel) at volume 0")
        try await room.setVolume(player: others[1].player, 1)
        try await room.mute(player: others[0].player, false)
        _ = try await until(room, "loud again", seconds: 10) { $0.playoutLevel > 0.5 * one }
        try await Task.sleep(for: .milliseconds(500))
        grew = try await opened(room)
        #expect(grew.values.allSatisfy { $0 > 25 }, "unmuted, yet unheard: \(grew)")

        // 5. Listen only, and talk again.
        try await room.setMicrophone(false)
        try await room.setStatus(VoicePeerStatus(muted: false, deafened: false, listening: true))
        try await step("listening", try await current(room))
        try await room.setMicrophone(true)
        try await room.setStatus(VoicePeerStatus(muted: false, deafened: false))
        try await step("talking", try await current(room))

        // On the phone's own audio: a call takes the sound (the system's interruption, as
        // AVAudioSession posts it). The engine stops, nothing more is sealed, and the room
        // says so; when the call ends the engine is built again and the tone goes out again.
        if phone {
            let audio = AudioEvents()
            room.onAudio = { audio.events.append($0) }
            let session = AVAudioSession.sharedInstance()
            func interruption(_ type: AVAudioSession.InterruptionType) {
                NotificationCenter.default.post(
                    name: AVAudioSession.interruptionNotification, object: session,
                    userInfo: [AVAudioSessionInterruptionTypeKey: type.rawValue])
            }
            interruption(.began)
            try await Task.sleep(for: .milliseconds(500))
            let paused = try await current(room).sealed.frames
            try await Task.sleep(for: .seconds(2))
            let stillPaused = try await current(room).sealed.frames
            interruption(.ended)
            try await Task.sleep(for: .seconds(2))
            let resumed = try await current(room).sealed.frames
            print("native room: interrupted \(audio.events): sealed \(paused), \(stillPaused) two seconds later, \(resumed) after it ended")
            #expect(audio.events.prefix(2) == ["interrupted", "resumed"])
            #expect(stillPaused - paused < 5, "the call's sound was not let go")
            #expect(resumed - stillPaused > 25, "the tone did not go out again after the call")
        }

        // 6. The voice service restarts: the room comes back in a new group by itself.
        try await step("restart", try await current(room))
        let back = try await settled(room, unlike: joined.code)
        #expect(back.epoch != nil)
        try await step("back", back)
        _ = try await harnessCall("native/done", post: Data("{}".utf8))
    }
}

/// What the phone's audio said, in order.
@MainActor final class AudioEvents {
    var events: [String] = []
}

/// The check of the group's members against the table's seats (`checkSeats` in group-keys.ts).
struct VoiceSeatsTests {
    @Test func seatsCheckCountsStrangersAndThoseJustGone() {
        let a = VoiceIdentity(player: "a", seat: 0)
        let b = VoiceIdentity(player: "b", seat: 1)
        let roster = [VoiceLeaf(leaf: 0, identity: a), VoiceLeaf(leaf: 1, identity: b)]
        #expect(VoiceSeats.check(roster: roster, seated: [a, b]).ok)
        #expect(!VoiceSeats.check(roster: roster, seated: [a]).ok)
        #expect(VoiceSeats.check(roster: roster, seated: [a], leaving: [b]).ok)
        #expect(!VoiceSeats.check(roster: roster + [VoiceLeaf(leaf: 2, identity: nil)], seated: [a, b]).ok)
    }
}
