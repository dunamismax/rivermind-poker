import Foundation
import OSLog
import RiverMindKit
import RiverMindVoice

/// Table voice in the app's own code (P8.2): RiverMindKit's `NativeTableVoice` (the page's
/// TableVoice ported) over RiverMindVoice's native room, with the app's two voice API calls
/// and its settings in the app's own defaults, which stay on the phone.
enum NativeVoice {
    @MainActor static func make(client: APIClient) -> NativeTableVoice {
        var tone: Double?
        #if DEBUG
            // The Simulator's microphone gives no audio on a Mac, so a debug build's UI tests
            // speak with a tone (`RIVERMIND_VOICE_TONE`, in Hz) through the phone's own
            // speaker and audio session. A release build always uses the microphone.
            tone = ProcessInfo.processInfo.environment["RIVERMIND_VOICE_TONE"].flatMap(Double.init)
        #endif
        let defaults = UserDefaults.standard
        let voice = NativeTableVoice(
            server: client.server.origin,
            offer: { try await client.voiceOffer().offered },
            token: { try await client.voiceToken(table: $0) },
            join: NativeRoomLink.joiner(speakerToneHertz: tone, log: log),
            microphone: { [tone] in tone != nil ? true : await NativeRoomLink.microphone() },
            stored: defaults.data(forKey: VoiceSettings.storageKey),
            save: { defaults.set($0, forKey: VoiceSettings.storageKey) })
        voice.log = log
        return voice
    }

    static let logger = Logger(subsystem: "com.rivermindpoker.app", category: "voice")

    static func log(_ line: String) {
        logger.info("\(line, privacy: .public)")
    }
}
