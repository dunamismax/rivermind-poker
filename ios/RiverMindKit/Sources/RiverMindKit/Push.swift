import Foundation
import Observation

// The app's push notifications (P11.5), opt-in per phone. The server offers them once the
// owner's APNs key is on the host (`GET /api/push`'s `apns`); the phone is asked for
// permission only when the person turns them on in the settings, and only then registers.
// The device token goes to the server with whether it is a development one (a debug
// build's, sent through Apple's sandbox) or a production one (TestFlight and the App
// Store), and is taken back when they turn them off, sign out or delete the guest.

/// Extended push preferences adding opt-in `club` (P14.3), `tournament` and `waitlist` alerts
/// (`push_settings.{club,tournament,waitlist}`, P16.2) without modifying generated `ProtocolV2.PushPreferences`.
public struct ExtendedPushPreferences: Codable, Sendable, Hashable {
    public var turn: Bool
    public var friends: Bool
    public var invites: Bool
    public var club: Bool
    public var tournament: Bool
    public var waitlist: Bool

    public init(
        turn: Bool,
        friends: Bool,
        invites: Bool,
        club: Bool = false,
        tournament: Bool = false,
        waitlist: Bool = false
    ) {
        self.turn = turn
        self.friends = friends
        self.invites = invites
        self.club = club
        self.tournament = tournament
        self.waitlist = waitlist
    }

    public init(base: PushPreferences, club: Bool = false, tournament: Bool = false, waitlist: Bool = false) {
        self.turn = base.turn
        self.friends = base.friends
        self.invites = base.invites
        self.club = club
        self.tournament = tournament
        self.waitlist = waitlist
    }

    public var base: PushPreferences {
        PushPreferences(turn: turn, friends: friends, invites: invites)
    }

    enum CodingKeys: String, CodingKey {
        case turn, friends, invites, club, tournament, waitlist
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        turn = try c.decode(Bool.self, forKey: .turn)
        friends = try c.decode(Bool.self, forKey: .friends)
        invites = try c.decode(Bool.self, forKey: .invites)
        club = try c.decodeIfPresent(Bool.self, forKey: .club) ?? false
        tournament = try c.decodeIfPresent(Bool.self, forKey: .tournament) ?? false
        waitlist = try c.decodeIfPresent(Bool.self, forKey: .waitlist) ?? false
    }
}

/// Extended `GET /api/push` response decoding `preferences.{club,tournament,waitlist}` (P14.3, P16.2).
public struct ExtendedPushConfigResponse: Codable, Sendable, Hashable {
    public var webKey: String?
    public var apns: Bool
    public var preferences: ExtendedPushPreferences
    public var subscriptions: Int

    public init(webKey: String? = nil, apns: Bool, preferences: ExtendedPushPreferences, subscriptions: Int) {
        self.webKey = webKey
        self.apns = apns
        self.preferences = preferences
        self.subscriptions = subscriptions
    }

    public init(
        base: PushConfigResponse,
        club: Bool = false,
        tournament: Bool = false,
        waitlist: Bool = false
    ) {
        self.webKey = base.webKey
        self.apns = base.apns
        self.preferences = ExtendedPushPreferences(
            base: base.preferences, club: club, tournament: tournament, waitlist: waitlist)
        self.subscriptions = base.subscriptions
    }

    enum CodingKeys: String, CodingKey {
        case webKey = "web_key"
        case apns
        case preferences
        case subscriptions
    }
}

/// What `AppPush` asks of the server: `APIClient`, or a test's stand-in.
public protocol PushService: Sendable {
    func pushConfig() async throws -> PushConfigResponse
    func subscribeApns(token: String, sandbox: Bool) async throws -> PushConfigResponse
    func unsubscribePush(endpoint: String) async throws -> PushConfigResponse
    func setPushPreferences(_ preferences: PushPreferences) async throws -> PushConfigResponse
    func extendedPushConfig() async throws -> ExtendedPushConfigResponse
    func subscribeApnsExtended(token: String, sandbox: Bool) async throws -> ExtendedPushConfigResponse
    func unsubscribePushExtended(endpoint: String) async throws -> ExtendedPushConfigResponse
    func setExtendedPushPreferences(_ preferences: ExtendedPushPreferences) async throws -> ExtendedPushConfigResponse
}

public extension PushService {
    func extendedPushConfig() async throws -> ExtendedPushConfigResponse {
        ExtendedPushConfigResponse(base: try await pushConfig())
    }

    func subscribeApnsExtended(token: String, sandbox: Bool) async throws -> ExtendedPushConfigResponse {
        ExtendedPushConfigResponse(base: try await subscribeApns(token: token, sandbox: sandbox))
    }

    func unsubscribePushExtended(endpoint: String) async throws -> ExtendedPushConfigResponse {
        ExtendedPushConfigResponse(base: try await unsubscribePush(endpoint: endpoint))
    }

    func setExtendedPushPreferences(_ preferences: ExtendedPushPreferences) async throws -> ExtendedPushConfigResponse {
        ExtendedPushConfigResponse(
            base: try await setPushPreferences(preferences.base),
            club: preferences.club,
            tournament: preferences.tournament,
            waitlist: preferences.waitlist)
    }
}

extension APIClient: PushService {
    /// `GET /api/push`: what the server offers, and what this player chose.
    public func pushConfig() async throws -> PushConfigResponse {
        try await send("GET", "/api/push")
    }

    /// `GET /api/push` decoding opt-in `club` game alerts (P14.3).
    public func extendedPushConfig() async throws -> ExtendedPushConfigResponse {
        try await send("GET", "/api/push")
    }

    /// `POST /api/push/subscriptions` with this phone's APNs device token, in hex.
    public func subscribeApns(token: String, sandbox: Bool) async throws -> PushConfigResponse {
        try await send(
            "POST", "/api/push/subscriptions",
            body: PushSubscribeRequest(kind: .apns, endpoint: token, sandbox: sandbox ? true : nil))
    }

    public func subscribeApnsExtended(token: String, sandbox: Bool) async throws -> ExtendedPushConfigResponse {
        try await send(
            "POST", "/api/push/subscriptions",
            body: PushSubscribeRequest(kind: .apns, endpoint: token, sandbox: sandbox ? true : nil))
    }

    /// `POST /api/push/unsubscribe`: forget this phone's token.
    public func unsubscribePush(endpoint: String) async throws -> PushConfigResponse {
        try await send("POST", "/api/push/unsubscribe", body: PushUnsubscribeRequest(endpoint: endpoint))
    }

    public func unsubscribePushExtended(endpoint: String) async throws -> ExtendedPushConfigResponse {
        try await send("POST", "/api/push/unsubscribe", body: PushUnsubscribeRequest(endpoint: endpoint))
    }

    /// `PUT /api/push/preferences`.
    public func setPushPreferences(_ preferences: PushPreferences) async throws -> PushConfigResponse {
        try await send("PUT", "/api/push/preferences", body: preferences)
    }

    /// `PUT /api/push/preferences` including opt-in `club` alerts (P14.3).
    public func setExtendedPushPreferences(_ preferences: ExtendedPushPreferences) async throws
        -> ExtendedPushConfigResponse
    {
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
        "Notifications come only to the phones you turn them on in: when about 10 seconds of your turn are left while you are away from the table, when someone asks to be your friend, when a friend invites you to a table, and (if turned on) for club games, tournament starts & table moves, and waitlist seats. Nothing else, and nothing is ever sold or shown to anyone else."
    public static let denied = "Notifications are off for RiverMind in the phone’s Settings; allow them there first."

    /// Whether the server offers the app's notifications.
    public private(set) var offered = false
    /// Whether the person turned them on on this phone (kept in the phone's defaults).
    public private(set) var enabled: Bool
    /// Which kinds the player wants, as the server keeps them for every device of theirs.
    public private(set) var preferences: PushPreferences?
    /// Opt-in Home-Game Club game alerts (`push_settings.club`, P14.3).
    public private(set) var clubAlerts: Bool = false
    /// Opt-in tournament alerts: 5 min before scheduled start & MTT table moves (`push_settings.tournament`, P16.2).
    public private(set) var tournamentAlerts: Bool = false
    /// Opt-in cash-table waitlist seat-ready alerts (`push_settings.waitlist`, P16.2).
    public private(set) var waitlistAlerts: Bool = false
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
        guard let config = try? await service.extendedPushConfig() else { return }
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
        await setExtended(
            ExtendedPushPreferences(
                base: preferences, club: clubAlerts, tournament: tournamentAlerts, waitlist: waitlistAlerts))
    }

    /// Change the opt-in Club games notification toggle (`push_settings.club`, P14.3).
    public func setClub(_ on: Bool) async {
        let base = preferences ?? PushPreferences(turn: true, friends: true, invites: true)
        await setExtended(
            ExtendedPushPreferences(
                base: base, club: on, tournament: tournamentAlerts, waitlist: waitlistAlerts))
    }

    /// Change the opt-in Tournament start & MTT move notification toggle (`push_settings.tournament`, P16.2).
    public func setTournament(_ on: Bool) async {
        let base = preferences ?? PushPreferences(turn: true, friends: true, invites: true)
        await setExtended(
            ExtendedPushPreferences(
                base: base, club: clubAlerts, tournament: on, waitlist: waitlistAlerts))
    }

    /// Change the opt-in Waitlist seat-ready notification toggle (`push_settings.waitlist`, P16.2).
    public func setWaitlist(_ on: Bool) async {
        let base = preferences ?? PushPreferences(turn: true, friends: true, invites: true)
        await setExtended(
            ExtendedPushPreferences(
                base: base, club: clubAlerts, tournament: tournamentAlerts, waitlist: on))
    }

    /// Change all notification preferences including `club`, `tournament`, and `waitlist` (P14.3, P16.2).
    public func setExtended(_ extended: ExtendedPushPreferences) async {
        let before = self.preferences
        let beforeClub = self.clubAlerts
        let beforeTournament = self.tournamentAlerts
        let beforeWaitlist = self.waitlistAlerts
        self.preferences = extended.base
        self.clubAlerts = extended.club
        self.tournamentAlerts = extended.tournament
        self.waitlistAlerts = extended.waitlist
        do {
            apply(try await service.setExtendedPushPreferences(extended))
        } catch {
            self.preferences = before
            self.clubAlerts = beforeClub
            self.tournamentAlerts = beforeTournament
            self.waitlistAlerts = beforeWaitlist
            self.error = error.localizedDescription
        }
    }

    /// The phone's device token: hand it to the server, if the person wants notifications.
    public func received(token data: Data) async {
        let hex = data.map { String(format: "%02x", $0) }.joined()
        token = hex
        guard offered, enabled else { return }
        do {
            apply(try await service.subscribeApnsExtended(token: hex, sandbox: sandbox))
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
        if let config = try? await service.unsubscribePushExtended(endpoint: token) { apply(config) }
        self.token = nil
    }

    private func apply(_ config: ExtendedPushConfigResponse) {
        offered = config.apns
        preferences = config.preferences.base
        clubAlerts = config.preferences.club
        tournamentAlerts = config.preferences.tournament
        waitlistAlerts = config.preferences.waitlist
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
    /// Open Home-Game Clubs (`/clubs` or `/clubs?club=<id>`).
    case clubs(String?)
    /// Open a tournament lobby (`/?tournament=<id>`, P16.2).
    case tournament(String)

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
        if let tournament = components.queryItems?.first(where: { $0.name == "tournament" })?.value?
            .trimmingCharacters(in: .whitespacesAndNewlines),
           !tournament.isEmpty
        {
            return .tournament(tournament)
        }
        let path = components.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")).lowercased()
        if path == "friends" {
            return .friends
        }
        if path == "clubs" {
            let clubID = components.queryItems?.first(where: { $0.name == "club" })?.value?
                .trimmingCharacters(in: .whitespacesAndNewlines)
            return .clubs((clubID?.isEmpty == false) ? clubID : nil)
        }
        return nil
    }
}
