import Foundation
import Testing

@testable import RiverMindKit

/// The app's push notifications (P11.5) stay off until the server offers APNs.
/// Against the server `ios/test.sh` starts, which has no APNs key.
@MainActor
@Suite(.enabled(if: Server.from(environment: ProcessInfo.processInfo.environment) != nil,
                "RIVERMIND_SERVER names no server"))
struct AppPushTests {
    final class Phone: PushPermission {
        var asked = 0
        var registered = 0
        var allow = true
        func request() async -> Bool {
            asked += 1
            return allow
        }
        func register() { registered += 1 }
    }

    @Test func asksNothingWhileTheServerOffersNoAPNs() async throws {
        let server = try #require(Server.from(environment: ProcessInfo.processInfo.environment))
        let phone = Phone()
        let client = APIClient(server: server, session: MemorySessionStore())
        _ = try await client.startSession()
        let push = AppPush(client: client, permission: phone)
        await push.start()
        #expect(!push.offered)
        #expect(phone.asked == 0)
        #expect(phone.registered == 0)
        await push.received(token: Data([0xab, 0xcd]))
        #expect(push.token == "abcd")
        #expect(push.error == nil)
    }
}
