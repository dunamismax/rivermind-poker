import Foundation
import Observation

// The app's push notifications (P11.5), opt-in per phone. The server offers them once the
// owner's APNs key is on the host (`GET /api/push`'s `apns`); the phone is asked for
// permission only when the person turns them on in the settings, and only then registers.
// The device token goes to the server with whether it is a development one (a debug
// build's, sent through Apple's sandbox) or a production one (TestFlight and the App
// Store), and is taken back when they turn them off, sign out or delete the guest.

/// What `AppPush` asks of the server: `APIClient`, or a test's stand-in.
public protocol PushService: Sendable {
    func pushConfig() async throws -> PushConfigResponse
    func subscribeApns(token: String, sandbox: Bool) async throws -> PushConfigResponse
    func unsubscribePush(endpoint: String) async throws -> PushConfigResponse
    func setPushPreferences(_ preferences: PushPreferences) async throws -> PushConfigResponse
}

extension APIClient: PushService {
    /// `GET /api/push`: what the server offers, and what this player chose.
    public func pushConfig() async throws -> PushConfigResponse {
        try await send("GET", "/api/push")
    }

    /// `POST /api/push/subscriptions` with this phone's APNs device token, in hex.
    public func subscribeApns(token: String, sandbox: Bool) async throws -> PushConfigResponse {
        try await send(
            "POST", "/api/push/subscriptions",
            body: PushSubscribeRequest(kind: .apns, endpoint: token, sandbox: sandbox ? true : nil))
    }

    /// `POST /api/push/unsubscribe`: forget this phone's token.
    public func unsubscribePush(endpoint: String) async throws -> PushConfigResponse {
        try await send("POST", "/api/push/unsubscribe", body: PushUnsubscribeRequest(endpoint: endpoint))
    }

    /// `PUT /api/push/preferences`.
    public func setPushPreferences(_ preferences: PushPreferences) async throws -> PushConfigResponse {
        try await send("PUT", "/api/push/preferences", body: preferences)
    }
}

/// What the phone does for notifications: ask the person, and register with APNs.
@MainActor
public protocol PushPermission {
    /// Ask to show notifications (the phone asks only once); whether they are allowed.
    func request() async -> Bool
    /// Ask the phone for a device token; it arrives through `AppPush.received(token:)`.
    func register()
    /// Stop receiving notifications on this phone.
    func unregister()
}

/// The app's side of push notifications: off until the server offers APNs and the person
/// turns them on.
@MainActor
@Observable
public final class AppPush {
    /// The app's own words for its settings.
    public static let note =
        "Notifications come only to the phones you turn them on in: when about 10 seconds of your turn are left while you are away from the table, when someone asks to be your friend, and when a friend invites you to a table. Nothing else, and nothing is ever sold or shown to anyone else."
    public static let denied = "Notifications are off for RiverMind in the phone’s Settings; allow them there first."

    /// Whether the server offers the app's notifications.
    public private(set) var offered = false
    /// Whether the person turned them on on this phone (kept in the phone's defaults).
    public private(set) var enabled: Bool
    /// Which kinds the player wants, as the server keeps them for every device of theirs.
    public private(set) var preferences: PushPreferences?
    public private(set) var token: String?
    public private(set) var error: String?
    private let service: any PushService
    private let permission: any PushPermission
    private let sandbox: Bool
    private let defaults: UserDefaults
    static let key = "rivermind.push"

    /// `sandbox`: this build's tokens are development ones (a debug build's).
    public init(service: any PushService, permission: any PushPermission, sandbox: Bool, defaults: UserDefaults = .standard) {
        self.service = service
        self.permission = permission
        self.sandbox = sandbox
        self.defaults = defaults
        enabled = defaults.bool(forKey: Self.key)
    }

    /// Look at what the server offers; when it offers APNs and the person turned them on
    /// here, register again (the token can change, and the server may have forgotten it).
    public func start() async {
        guard let config = try? await service.pushConfig() else { return }
        apply(config)
        guard offered, enabled else { return }
        if await permission.request() { permission.register() } else { setEnabled(false) }
    }

    /// Turn notifications on on this phone: ask, then register.
    public func turnOn() async {
        error = nil
        guard offered else { return }
        guard await permission.request() else {
            error = Self.denied
            return
        }
        setEnabled(true)
        permission.register()
    }

    /// Turn them off on this phone: the server forgets its token.
    public func turnOff() async {
        error = nil
        setEnabled(false)
        await forget()
        permission.unregister()
    }

    /// Change which kinds come, for every device of the player's.
    public func set(_ preferences: PushPreferences) async {
        let before = self.preferences
        self.preferences = preferences
        do {
            apply(try await service.setPushPreferences(preferences))
        } catch {
            self.preferences = before
            self.error = error.localizedDescription
        }
    }

    /// The phone's device token: hand it to the server, if the person wants notifications.
    public func received(token data: Data) async {
        let hex = data.map { String(format: "%02x", $0) }.joined()
        token = hex
        guard offered, enabled else { return }
        do {
            apply(try await service.subscribeApns(token: hex, sandbox: sandbox))
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Signing out or deleting the guest: the server forgets this phone, and notifications
    /// stay off here until the person turns them on again (for whoever plays then).
    public func leave() async {
        guard enabled || token != nil else { return }
        setEnabled(false)
        await forget()
        permission.unregister()
    }

    private func forget() async {
        guard let token else { return }
        if let config = try? await service.unsubscribePush(endpoint: token) { apply(config) }
        self.token = nil
    }

    private func apply(_ config: PushConfigResponse) {
        offered = config.apns
        preferences = config.preferences
    }

    private func setEnabled(_ on: Bool) {
        enabled = on
        defaults.set(on, forKey: Self.key)
    }
}

/// Deep links opened from a tapped push notification or universal link (P11.5, P13.4).
public enum AppRoute: Sendable, Hashable {
    /// A private table invite (`/?invite=<code>`).
    case invite(String)
    /// Jump directly to a table (`/?table=<table_id>`).
    case table(String)
    /// Open the friends screen (`/friends`).
    case friends

    public static func parse(_ url: URL) -> AppRoute? {
        parse(url.absoluteString)
    }

    public static func parse(_ raw: String) -> AppRoute? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if let code = LobbyWords.inviteCode(in: trimmed) {
            return .invite(code)
        }
        let normalized = trimmed.hasPrefix("/") ? "https://rivermindpoker.com" + trimmed : trimmed
        guard let components = URLComponents(string: normalized) else { return nil }
        if let table = components.queryItems?.first(where: { $0.name == "table" })?.value?
            .trimmingCharacters(in: .whitespacesAndNewlines),
           !table.isEmpty
        {
            return .table(table)
        }
        let path = components.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")).lowercased()
        if path == "friends" {
            return .friends
        }
        return nil
    }
}
