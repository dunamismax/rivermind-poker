import Foundation
import Testing
@testable import RiverMindKit

/// The screens' handle on table voice (P8.2): what they draw comes from the native voice,
/// and their taps reach it. What the native voice does is `NativeTableVoiceTests`'.
@MainActor struct AppVoiceTests {
    /// A table view from the recorded sessions, with two people seated.
    static let view: TableView = {
        for data in ProtocolFixture.shared.server {
            guard case let .table(message)? = try? JSONDecoder().decode(ServerMessage.self, from: data) else { continue }
            if message.view.seats.compactMap({ $0 }).filter({ $0.kind == .human }).count >= 2 { return message.view }
        }
        fatalError("no recorded view seats two people")
    }()

    @Test func withoutAVoiceTheTableShowsNone() {
        let voice = AppVoice()
        voice.update(view: Self.view, relations: [])
        voice.send(.toggleSelfMute)
        #expect(voice.state == nil)
        #expect(voice.level == 0)
        #expect(voice.heard == nil)
    }

    @Test func theScreensDrawTheNativeVoiceAndReachIt() async {
        let harness = NativeTableVoiceTests.Harness()
        let voice = AppVoice()
        voice.use(harness.voice)
        voice.update(view: NativeTableVoiceTests.view, relations: [])
        await NativeTableVoiceTests.settle()
        #expect(voice.state?.phase == "offer")
        voice.send(.choose("join"))
        await NativeTableVoiceTests.settle()
        #expect(voice.state?.inVoice == true)
        voice.send(.toggleSelfMute)
        #expect(voice.state?.selfMuted == true)
        #expect(voice.heard == nil, "what voice hears is shown only while diagnosing")
        voice.diagnosing = true
        #expect(voice.heard == [])
    }
}
