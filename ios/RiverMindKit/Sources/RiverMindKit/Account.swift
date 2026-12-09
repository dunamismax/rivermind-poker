import CryptoKit
import Foundation
import Observation
import Security

/// Signing in with Google from the app (P11.1, docs/ios.md).
///
/// The app opens the site's `/api/auth/google/start` in a web authentication session,
/// Apple's sign-in sheet, whose browser has none of the app's cookies. It sends along
/// `app_challenge`, the SHA-256 (base64url) of a secret it keeps in memory. When Google
/// is done, the site sends the sheet to `com.rivermindpoker.app://signed-in?code=…`, which
/// closes it and hands the URL back. The app then redeems the code with the secret at
/// `POST /api/auth/app`, with its own session cookie, so its guest is the one upgraded,
/// and keeps the account's session cookie the answer sets. A code works once, for two
/// minutes, and only with the secret behind its challenge. No SDK of Google's is involved.
public enum AppSignIn {
    /// The app's own URL scheme, where the site ends a sign-in.
    public static let callbackScheme = "com.rivermindpoker.app"

    /// One sign-in under way: its secret, the challenge sent with it, and where it begins.
    public struct Attempt: Sendable, Equatable {
        public let verifier: String
        public let challenge: String
        public let url: URL
    }

    /// A new sign-in on `server`, with a fresh secret.
    public static func begin(server: Server, verifier: String = randomVerifier()) -> Attempt {
        let challenge = challenge(of: verifier)
        var components = URLComponents(url: server.url("/api/auth/google/start"), resolvingAgainstBaseURL: false)!
        components.queryItems = [URLQueryItem(name: "app_challenge", value: challenge)]
        return Attempt(verifier: verifier, challenge: challenge, url: components.url!)
    }

    /// PKCE's `S256`: the SHA-256 of the verifier, base64url without padding (RFC 7636).
    public static func challenge(of verifier: String) -> String {
        base64url(Data(SHA256.hash(data: Data(verifier.utf8))))
    }

    /// 32 random bytes from the system's generator, base64url: 43 characters.
    public static func randomVerifier() -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        precondition(status == errSecSuccess, "no system randomness")
        return base64url(Data(bytes))
    }

    static func base64url(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// What the site's callback URL says.
    public enum Outcome: Sendable, Equatable {
        case code(String)
        /// `cancelled`, `failed`, `expired` or `unavailable`.
        case failed(String)
    }

    /// The outcome a callback URL carries, or nil for a URL that is not the site's callback.
    public static func outcome(of url: URL) -> Outcome? {
        guard url.scheme == callbackScheme, url.host() == "signed-in",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
        else { return nil }
        if let code = items.first(where: { $0.name == "code" })?.value, !code.isEmpty { return .code(code) }
        return .failed(items.first(where: { $0.name == "error" })?.value ?? "failed")
    }

    /// What to tell the person when a sign-in did not finish, as the site's profile says it.
    public static func message(for reason: String) -> String {
        switch reason {
        case "cancelled": "Signing in was cancelled. You still play as before."
        case "expired": "That sign-in took too long. Try again."
        case "unavailable": "Signing in is not offered on this server."
        default: "Signing in with Google did not work. Try again in a moment."
        }
    }
}

/// Signing in with Apple from the app (D-42): Apple's own sheet, no browser and no SDK.
///
/// The app asks Apple for no scope (no name, no email), with the SHA-256 (hex) of a fresh
/// random nonce in the request. Apple gives back an identity token naming the person by an
/// account number, and a one-time authorization code. The app posts both, with the raw
/// nonce, to `POST /api/auth/apple` with its own session cookie, so its guest is the one
/// upgraded, as with Google. The site checks the token and keeps the code's refresh token
/// to revoke the sign-in if the account is deleted.
public enum AppleSignIn {
    /// What Apple's sheet gave back: the identity token and the authorization code.
    public struct Credential: Sendable, Equatable {
        public let identityToken: String
        public let authorizationCode: String?

        public init(identityToken: String, authorizationCode: String?) {
            self.identityToken = identityToken
            self.authorizationCode = authorizationCode
        }
    }

    /// 32 random bytes from the system's generator, base64url: a nonce for one sign-in.
    public static func randomNonce() -> String { AppSignIn.randomVerifier() }

    /// The SHA-256 of a nonce in lowercase hex, as the request to Apple carries it.
    public static func hash(_ nonce: String) -> String {
        SHA256.hash(data: Data(nonce.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

extension APIClient {
    /// `GET /api/account`: who this app plays as, a guest or an account (P11.1).
    public func account() async throws -> AccountResponse {
        try await send("GET", "/api/account")
    }

    /// `PUT /api/account/username`: choose or change the account's username.
    public func setUsername(_ username: String) async throws -> AccountResponse {
        try await send("PUT", "/api/account/username", body: UsernameRequest(username: username))
    }

    /// `POST /api/account/sign-out`: sign this app out, and with `everywhere` every other
    /// device too. The server clears the session cookie and the client forgets it; the next
    /// `startSession` makes a new guest. Not retried as a new guest on a 401.
    public func signOut(everywhere: Bool = false) async throws {
        let _: Empty? = try await send(
            "POST", "/api/account/sign-out", body: SignOutRequest(everywhere: everywhere), renew: false)
        session.save(nil)
    }

    /// `POST /api/auth/app`: finish a sign-in with the code the callback carried and the
    /// attempt's secret. The answer sets the account's session cookie, which the client keeps.
    public func finishSignIn(code: String, verifier: String) async throws -> AccountResponse {
        try await send(
            "POST", "/api/auth/app", body: AppSignInRequest(code: code, verifier: verifier), renew: false)
    }

    /// `POST /api/auth/apple`: sign in with what Apple's sheet gave back and the raw nonce
    /// (D-42). The answer sets the account's session cookie, which the client keeps.
    public func signInWithApple(_ credential: AppleSignIn.Credential, nonce: String) async throws -> AccountResponse {
        try await send(
            "POST", "/api/auth/apple",
            body: AppleSignInRequest(
                identityToken: credential.identityToken, authorizationCode: credential.authorizationCode, nonce: nonce),
            renew: false)
    }
}

/// The profile (P11.1), as the site's `ProfilePage.svelte` has it: who the app plays as,
/// signing in with Google, the username, and signing out.
@MainActor
@Observable
public final class AccountModel {
    public private(set) var account: AccountResponse?
    /// The wallet, for the bankroll: what play won or lost, apart from the free chips (P11.2).
    public private(set) var wallet: WalletResponse?
    /// The player's tournament trophies and totals (P11.6), from `/api/tournaments/history`.
    public private(set) var trophies: TournamentTrophies?
    /// Individual finished tournament rows and trophies (P11.6, P15.2).
    public private(set) var tournamentHistory: TournamentHistoryResponse?
    public private(set) var busy = false
    public private(set) var error: String?
    /// What a finished action says, shown once.
    public private(set) var notice: String?
    /// The username field.
    public var chosen = ""
    public let server: Server
    private let client: APIClient

    /// Opens the sign-in sheet at a URL and gives back the URL it ended on: the app's
    /// `WebAuthenticationSession`, a stand-in in tests.
    public typealias Authenticate = @MainActor (URL) async throws -> URL

    public init(client: APIClient) {
        self.client = client
        server = client.server
    }

    /// Whether this server offers signing in with Google.
    public var offered: Bool { account?.signIn.contains(.google) ?? false }
    /// Whether this server offers signing in with Apple (D-42).
    public var appleOffered: Bool { account?.signIn.contains(.apple) ?? false }
    /// How the account signs in, for the profile: "Google" or "Apple".
    public var providerName: String { account?.provider == .apple ? "Apple" : "Google" }
    public var signedIn: Bool { account?.signedIn ?? false }

    public func load() async {
        do {
            let account = try await client.account()
            self.account = account
            chosen = account.username ?? ""
            wallet = try? await client.wallet()
            let history = try? await client.tournamentHistory()
            tournamentHistory = history
            trophies = history?.trophies
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Sign in through `authenticate`. True when the app now plays as an account, which may be
    /// another player than before: the caller then reloads the lobby and lets go of any table.
    public func signIn(using authenticate: Authenticate) async -> Bool {
        let attempt = AppSignIn.begin(server: server)
        busy = true
        error = nil
        notice = nil
        defer { busy = false }
        do {
            let callback = try await authenticate(attempt.url)
            switch AppSignIn.outcome(of: callback) {
            case let .code(code):
                let before = account?.name
                let account = try await client.finishSignIn(code: code, verifier: attempt.verifier)
                self.account = account
                chosen = account.username ?? ""
                notice = before == account.name
                    ? "You are signed in. This guest is now your account, on every device you sign in on."
                    : "You are signed in, and play as \(account.name) on this iPhone."
                return true
            case let .failed(reason):
                error = AppSignIn.message(for: reason)
            case nil:
                error = AppSignIn.message(for: "failed")
            }
        } catch is CancellationError {
            return false
        } catch {
            // The person closed the sheet, or the network failed.
            self.error = (error as? APIError)?.localizedDescription ?? AppSignIn.message(for: "cancelled")
        }
        return false
    }

    /// Finish a sign-in with Apple (D-42) with what Apple's sheet returned for a request that
    /// carried `AppleSignIn.hash(nonce)`. True when the app now plays as an account, as
    /// `signIn(using:)` says.
    public func finishAppleSignIn(_ result: Result<AppleSignIn.Credential, any Error>, nonce: String) async -> Bool {
        busy = true
        error = nil
        notice = nil
        defer { busy = false }
        guard case let .success(credential) = result else {
            // The person closed Apple's sheet, or it failed: they play on as before.
            error = AppSignIn.message(for: "cancelled")
            return false
        }
        do {
            let before = account?.name
            let account = try await client.signInWithApple(credential, nonce: nonce)
            self.account = account
            chosen = account.username ?? ""
            notice = before == account.name
                ? "You are signed in. This guest is now your account, on every iPhone you sign in on."
                : "You are signed in, and play as \(account.name) on this iPhone."
            return true
        } catch is CancellationError {
            return false
        } catch {
            self.error = (error as? APIError)?.localizedDescription ?? "Signing in with Apple did not work. Try again in a moment."
        }
        return false
    }

    /// Show or hide the account on the leaderboards and its profile to others (P11.3).
    public func toggleListed() async {
        guard let account else { return }
        busy = true
        error = nil
        notice = nil
        defer { busy = false }
        do {
            self.account = try await client.setListed(!(account.listed ?? true))
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Choose or change the username.
    public func saveUsername() async {
        busy = true
        error = nil
        notice = nil
        defer { busy = false }
        do {
            let account = try await client.setUsername(chosen.trimmingCharacters(in: .whitespaces))
            self.account = account
            chosen = account.username ?? ""
            notice = "Saved. You play as \(account.name)."
        } catch is CancellationError {
            return
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Sign out: the app then plays as a new guest. True when it did.
    public func signOut(everywhere: Bool) async -> Bool {
        busy = true
        error = nil
        notice = nil
        defer { busy = false }
        do {
            try await client.signOut(everywhere: everywhere)
            _ = try await client.startSession()
            await load()
            notice = everywhere
                ? "You are signed out on every device. This iPhone now plays as a new guest."
                : "You are signed out. This iPhone now plays as a new guest."
            return true
        } catch is CancellationError {
            return false
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }
}
