import Foundation
import Testing

@testable import RiverMindKit

/// The app's push notifications (P11.5): opt-in per phone, off while the server offers no
/// APNs, the token sent with its environment and taken back on turning off or leaving.
@MainActor
struct AppPushTests {
    final class Phone: PushPermission {
        var asked = 0
        var registered = 0
        var unregistered = 0
        var allow = true
        func request() async -> Bool {
            asked += 1
            return allow
        }
        func register() { registered += 1 }
        func unregister() { unregistered += 1 }
    }

    /// The server's side, as `/api/push` answers.
    actor Server: PushService {
        var apns: Bool
        var preferences = PushPreferences(turn: true, friends: true, invites: true)
        var tokens: [String: Bool] = [:]
        init(apns: Bool) { self.apns = apns }
        private var config: PushConfigResponse {
            PushConfigResponse(webKey: nil, apns: apns, preferences: preferences, subscriptions: tokens.count)
        }
        func pushConfig() async throws -> PushConfigResponse { config }
        func subscribeApns(token: String, sandbox: Bool) async throws -> PushConfigResponse {
            tokens[token] = sandbox
            return config
        }
        func unsubscribePush(endpoint: String) async throws -> PushConfigResponse {
            tokens[endpoint] = nil
            return config
        }
        func setPushPreferences(_ preferences: PushPreferences) async throws -> PushConfigResponse {
            self.preferences = preferences
            return config
        }
    }

    private func defaults() -> UserDefaults {
        let name = "AppPushTests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        return defaults
    }

    @Test func asksNothingWhileTheServerOffersNoAPNs() async throws {
        let phone = Phone()
        let server = Server(apns: false)
        let push = AppPush(service: server, permission: phone, sandbox: false, defaults: defaults())
        await push.start()
        await push.turnOn()
        #expect(!push.offered)
        #expect(phone.asked == 0 && phone.registered == 0)
        await push.received(token: Data([0xab, 0xcd]))
        #expect(push.token == "abcd")
        #expect(await server.tokens.isEmpty)
    }

    @Test func asksOnlyWhenTurnedOnAndSendsTheTokenWithItsEnvironment() async throws {
        let phone = Phone()
        let server = Server(apns: true)
        let memory = defaults()
        let push = AppPush(service: server, permission: phone, sandbox: true, defaults: memory)
        await push.start()
        #expect(push.offered && !push.enabled)
        #expect(phone.asked == 0)
        await push.turnOn()
        #expect(push.enabled && phone.asked == 1 && phone.registered == 1)
        await push.received(token: Data([0x0a, 0xff]))
        #expect(await server.tokens == ["0aff": true])

        // The next launch registers again without asking anything new of the person.
        let again = AppPush(service: server, permission: phone, sandbox: true, defaults: memory)
        #expect(again.enabled)
        await again.start()
        #expect(phone.registered == 2)

        await again.received(token: Data([0x0a, 0xff]))
        await again.turnOff()
        #expect(!again.enabled && phone.unregistered == 1)
        #expect(await server.tokens.isEmpty)
        #expect(!AppPush(service: server, permission: phone, sandbox: true, defaults: memory).enabled)
    }

    @Test func aRefusalLeavesThemOffAndSaysWhy() async throws {
        let phone = Phone()
        phone.allow = false
        let push = AppPush(service: Server(apns: true), permission: phone, sandbox: false, defaults: defaults())
        await push.start()
        await push.turnOn()
        #expect(!push.enabled && push.error == AppPush.denied && phone.registered == 0)
    }

    @Test func leavingForgetsThePhoneAndTurnsThemOff() async throws {
        let phone = Phone()
        let server = Server(apns: true)
        let push = AppPush(service: server, permission: phone, sandbox: false, defaults: defaults())
        await push.start()
        await push.turnOn()
        await push.received(token: Data([1, 2, 3]))
        #expect(await server.tokens == ["010203": false])
        await push.leave()
        #expect(!push.enabled && push.token == nil)
        #expect(await server.tokens.isEmpty)
    }

    @Test func preferencesGoToTheServer() async throws {
        let server = Server(apns: true)
        let push = AppPush(service: server, permission: Phone(), sandbox: false, defaults: defaults())
        await push.start()
        await push.set(PushPreferences(turn: true, friends: false, invites: true))
        #expect(push.preferences?.friends == false)
        #expect(await server.preferences.friends == false)
    }

    @Test func tournamentAndWaitlistPushTogglesRoundTrip() async throws {
        let initialJSON = #"""
            {"web_key":null,"apns":true,
             "preferences":{"turn":true,"friends":true,"invites":true,"club":false,"tournament":false,"waitlist":false},
             "subscriptions":1}
            """#
        let afterTournamentJSON = #"""
            {"web_key":null,"apns":true,
             "preferences":{"turn":true,"friends":true,"invites":true,"club":false,"tournament":true,"waitlist":false},
             "subscriptions":1}
            """#
        let afterWaitlistJSON = #"""
            {"web_key":null,"apns":true,
             "preferences":{"turn":true,"friends":true,"invites":true,"club":false,"tournament":true,"waitlist":true},
             "subscriptions":1}
            """#
        let fake = FakeServer([
            "GET /api/push": [.init(body: Data(initialJSON.utf8))],
            "PUT /api/push/preferences": [
                .init(body: Data(afterTournamentJSON.utf8)),
                .init(body: Data(afterWaitlistJSON.utf8)),
            ],
        ])
        let push = AppPush(
            service: APIClient(server: local, transport: fake.transport),
            permission: Phone(),
            sandbox: false,
            defaults: defaults())
        await push.start()
        #expect(push.offered)
        #expect(!push.tournamentAlerts && !push.waitlistAlerts)

        await push.setTournament(true)
        #expect(push.tournamentAlerts && !push.waitlistAlerts)

        await push.setWaitlist(true)
        #expect(push.tournamentAlerts && push.waitlistAlerts)

        let puts = fake.requests.filter { $0.httpMethod == "PUT" && $0.url?.path() == "/api/push/preferences" }
        #expect(puts.count == 2)
        let lastBody = try #require(puts.last?.httpBody)
        let sent = try JSONDecoder().decode(ExtendedPushPreferences.self, from: lastBody)
        #expect(sent.tournament == true)
        #expect(sent.waitlist == true)
        #expect(AppRoute.parse("/?tournament=mtt_abc") == .tournament("mtt_abc"))
    }
}
