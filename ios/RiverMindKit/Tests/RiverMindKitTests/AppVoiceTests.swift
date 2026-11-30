import Foundation
import Testing
@testable import RiverMindKit

/// The app's side of the voice bridge (P5D.10): what it hands the page and what it reads
/// back. The page itself, the site's TableVoice, is held to the site by being it.
@MainActor struct AppVoiceTests {
    /// A table view from the recorded sessions, with two people seated.
    static let view: TableView = {
        for data in ProtocolFixture.shared.server {
            guard case let .table(message)? = try? JSONDecoder().decode(ServerMessage.self, from: data) else { continue }
            if message.view.seats.compactMap({ $0 }).filter({ $0.kind == .human }).count >= 2 { return message.view }
        }
        fatalError("no recorded view seats two people")
    }()

    static func state(_ fields: [String: Any] = [:]) -> Data {
        var state: [String: Any] = [
            "phase": "in", "offered": true, "mode": "talk", "inVoice": true, "live": true,
            "speakingSelf": false, "selfMuted": false, "deafened": false, "talking": false,
            "pushToTalk": false, "micProblem": NSNull(), "denoiseProblem": NSNull(), "failure": NSNull(),
            "code": ["amber", "birch", "cedar", "delta"], "strangers": false, "silencedUntil": NSNull(),
            "quality": "good", "needsGesture": false, "announcement": "", "notice": NSNull(),
            "denoise": true, "bitrate": 64000, "ask": false, "spatial": true,
            "seats": [
                ["seat": 1, "ref": "r1", "state": "talking", "speaking": true, "mutedByMe": false, "volume": 1]
            ],
        ]
        state.merge(fields) { $1 }
        return try! JSONSerialization.data(withJSONObject: ["kind": "state", "state": state])
    }

    static let ready = Data(#"{"kind":"ready"}"#.utf8)

    @Test func theTableWaitsForThePageThenGoesOnce() throws {
        let voice = AppVoice()
        var scripts: [String] = []
        voice.run = { scripts.append($0) }
        voice.update(view: Self.view, relations: [])
        #expect(scripts.isEmpty, "nothing is run before the page is ready")
        voice.receive(Self.ready)
        #expect(scripts.count == 1)
        #expect(scripts[0].hasPrefix("window.rivermind.update({"))
        voice.update(view: Self.view, relations: [])
        #expect(scripts.count == 1, "the same table is not sent twice")
        voice.send(.toggleSelfMute)
        #expect(scripts.last == #"window.rivermind.command({"name":"toggleSelfMute"})"#)
    }

    @Test func theViewGoesToThePageAsTheProtocolWritesIt() throws {
        let script = try AppVoice.updateScript(view: Self.view, relations: [])
        let open = script.index(script.startIndex, offsetBy: "window.rivermind.update(".count)
        let close = script.range(of: ", [])", options: .backwards)!.lowerBound
        let sent = Data(script[open..<close].utf8)
        let again = try JSONDecoder().decode(TableView.self, from: sent)
        // Compared parsed: JSONEncoder promises no order of keys.
        #expect(try parsed(JSONEncoder().encode(again)) == parsed(JSONEncoder().encode(Self.view)))
    }

    @Test func commandsAreWrittenAsThePageReadsThem() {
        #expect(AppVoice.commandScript(.choose("not-now")) == #"window.rivermind.command({"choice":"not-now","name":"choose"})"#)
        #expect(
            AppVoice.commandScript(.setVolume(ref: "r1", volume: 0.5))
                == #"window.rivermind.command({"name":"setVolume","ref":"r1","volume":0.5})"#)
        #expect(AppVoice.commandScript(.setPushToTalk(true)) == #"window.rivermind.command({"name":"setPushToTalk","value":true})"#)
        #expect(AppVoice.commandScript(.setAsk(true)) == #"window.rivermind.command({"name":"setAsk","value":true})"#)
        #expect(AppVoice.commandScript(.setSpatial(false)) == #"window.rivermind.command({"name":"setSpatial","value":false})"#)
    }

    @Test func thePageStateIsRead() throws {
        let voice = AppVoice()
        voice.receive(Self.state())
        let state = try #require(voice.state)
        #expect(state.phase == "in")
        #expect(state.code == ["amber", "birch", "cedar", "delta"])
        #expect(state.seat(1)?.speaking == true)
        #expect(state.seat(2) == nil)
        voice.receive(Data(#"{"kind":"error","message":"boom"}"#.utf8))
        #expect(voice.problem == "boom")
        voice.receive(Data("not json".utf8))
        #expect(voice.state?.phase == "in", "a message it cannot read changes nothing")
    }

    @Test func theVectorsAnswerIsRead() {
        let voice = AppVoice()
        #expect(AppVoice.commandScript(.vectors) == #"window.rivermind.command({"name":"vectors"})"#)
        voice.receive(Data(#"{"kind":"vectors","check":{"headers":289,"frames":1,"otherSuites":4,"failures":[]}}"#.utf8))
        #expect(voice.vectors == .checked(VectorCheck(headers: 289, frames: 1, otherSuites: 4, failures: [])))
        #expect(voice.vectors?.text == "SFrame vectors: 289 headers, 1 frames, 0 failures")
        voice.receive(Data(#"{"kind":"vectors","error":"TypeError"}"#.utf8))
        #expect(voice.vectors == .failed("TypeError"))
    }

    @Test func whatThePageHearsIsRead() {
        let voice = AppVoice()
        #expect(AppVoice.commandScript(.diagnostics) == #"window.rivermind.command({"name":"diagnostics"})"#)
        voice.receive(
            Data(#"{"kind":"diagnostics","heard":[{"seat":2,"gain":0.5,"pan":null,"speaking":true},{"seat":null,"gain":null,"pan":null,"speaking":false}]}"#.utf8))
        #expect(voice.heard == [HeardVoice(seat: 2, gain: 0.5, speaking: true), HeardVoice(seat: nil, gain: nil, speaking: false)])
        #expect(voice.heard?.map(\.text) == ["seat 2 speaking gain 0.50", "seat none quiet gain none"])
        voice.reloaded()
        #expect(voice.heard == nil)
    }

    @Test func theMicrophonesLevelIsReadForTheMeter() {
        let voice = AppVoice()
        voice.receive(Data(#"{"kind":"level","level":0.1}"#.utf8))
        #expect(voice.level == 0.1)
        #expect(VoiceWords.lit(voice.level) == 8)
        voice.reloaded()
        #expect(voice.level == 0)
    }

    @Test func theBackgroundLeavesVoiceAndSaysSo() {
        let voice = AppVoice()
        var scripts: [String] = []
        voice.run = { scripts.append($0) }
        voice.receive(Self.ready)
        voice.end(.background)
        #expect(scripts.isEmpty && voice.ended == nil, "out of voice, nothing to end")
        voice.receive(Self.state())
        voice.end(.background)
        #expect(scripts.last == #"window.rivermind.command({"name":"leave"})"#)
        #expect(voice.ended == .background)
        voice.joinAgain(talking: true)
        #expect(voice.ended == nil)
        #expect(scripts.last == #"window.rivermind.command({"choice":"join","name":"choose"})"#)
    }

    @Test func aWebKitInterruptionLeavesVoiceOnceAndSaysSo() {
        let voice = AppVoice()
        var scripts: [String] = []
        voice.run = { scripts.append($0) }
        voice.receive(Self.ready)
        let interrupted = Data(#"{"kind":"interrupted"}"#.utf8)
        voice.receive(interrupted)
        #expect(scripts.isEmpty && voice.ended == nil, "out of voice, an interruption changes nothing")
        voice.receive(Self.state())
        voice.receive(interrupted)
        #expect(scripts == [#"window.rivermind.command({"name":"leave"})"#])
        #expect(voice.ended == .interruption)
        voice.receive(interrupted)
        #expect(scripts.count == 1, "a duplicate interruption before state settles does not leave twice")
        voice.joinAgain(talking: false)
        #expect(voice.ended == nil)
        #expect(scripts.last == #"window.rivermind.command({"choice":"listen","name":"choose"})"#)
    }

    @Test func aReloadedPageIsToldTheTableAgain() {
        let voice = AppVoice()
        var scripts: [String] = []
        voice.run = { scripts.append($0) }
        voice.receive(Self.ready)
        voice.update(view: Self.view, relations: [])
        voice.reloaded()
        #expect(voice.state == nil && !voice.ready)
        voice.receive(Self.ready)
        #expect(scripts.count == 2 && scripts[0] == scripts[1])
    }
}
