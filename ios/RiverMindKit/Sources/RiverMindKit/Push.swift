import Foundation
import Observation

// The app's push notifications (P11.5), behind the server's switch: APNs is offered only
// once the owner's APNs key is on the host (`GET /api/push`'s `apns`). Until then the app
// asks the phone for nothing and registers nothing. When it is offered, the person is
// asked once; a device token the phone hands back is sent to the server, and taken back
// on signing out or deleting the guest.

extension APIClient {
    /// `GET /api/push`: what the server offers, and what this player chose.
    public func pushConfig() async throws -> PushConfigResponse {
        try await send("GET", "/api/push")
    }

    /// `POST /api/push/subscriptions` with this phone's APNs device token, in hex.
    public func subscribeApns(token: String) async throws -> PushConfigResponse {
        try await send(
            "POST", "/api/push/subscriptions",
            body: PushSubscribeRequest(kind: .apns, endpoint: token))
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
    /// Ask to show notifications; whether the person allowed them.
    func request() async -> Bool
    /// Ask the phone for a device token; it arrives through `AppPush.received(token:)`.
    func register()
}

/// The app's side of push notifications, off until the server offers APNs.
@MainActor
@Observable
public final class AppPush {
    public private(set) var offered = false
    public private(set) var token: String?
    public private(set) var error: String?
    private let client: APIClient
    private let permission: PushPermission

    public init(client: APIClient, permission: PushPermission) {
        self.client = client
        self.permission = permission
    }

    /// Look at what the server offers; only when it offers APNs, ask and register.
    public func start() async {
        guard let config = try? await client.pushConfig() else { return }
        offered = config.apns
        guard config.apns else { return }
        if await permission.request() { permission.register() }
    }

    /// The phone's device token: hand it to the server.
    public func received(token data: Data) async {
        let hex = data.map { String(format: "%02x", $0) }.joined()
        token = hex
        guard offered else { return }
        do {
            _ = try await client.subscribeApns(token: hex)
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Signing out or deleting the guest: this phone is told nothing more.
    public func forget() async {
        guard let token else { return }
        _ = try? await client.unsubscribePush(endpoint: token)
        self.token = nil
    }
}
