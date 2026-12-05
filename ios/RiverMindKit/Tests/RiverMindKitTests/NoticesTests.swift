import Foundation
import Testing

/// The app ships the notices of the native voice it links (P8.2): WebRTC's, and those of
/// what WebRTC builds in, as licenses/native-voice.txt records them. The app's copy is
/// `RiverMind/third-party-notices.txt`, which must stay the same file.
struct NoticesTests {
    @Test func theAppCarriesTheNativeVoiceNotices() throws {
        let app = try Data(contentsOf: repository.appending(path: "ios/RiverMind/third-party-notices.txt"))
        let recorded = try Data(contentsOf: repository.appending(path: "licenses/native-voice.txt"))
        #expect(app == recorded, "copy licenses/native-voice.txt to ios/RiverMind/third-party-notices.txt")
        let text = String(decoding: recorded, as: UTF8.self)
        for name in ["WebRTC", "libmediasoupclient", "Opus", "BoringSSL", "libsrtp", "Abseil"] {
            #expect(text.contains(name), "no notice for \(name)")
        }
    }
}
