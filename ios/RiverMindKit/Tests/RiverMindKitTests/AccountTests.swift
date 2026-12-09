import Foundation
import Testing
@testable import RiverMindKit

/// Signing in with Google from the app (P11.1): the challenge, the callback, the routes and
/// the profile's model, against a server in memory.
@Suite struct AppSignInTests {
    @Test func challengeIsPKCEs() {
        // RFC 7636, appendix B.
        #expect(AppSignIn.challenge(of: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")
            == "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
    }

    @Test func beginsAtTheSiteWithAFreshSecret() throws {
        let first = AppSignIn.begin(server: local)
        let second = AppSignIn.begin(server: local)
        #expect(first.verifier != second.verifier)
        #expect(first.verifier.count == 43)
        #expect(first.challenge == AppSignIn.challenge(of: first.verifier))
        let components = try #require(URLComponents(url: first.url, resolvingAgainstBaseURL: false))
        #expect(components.path == "/api/auth/google/start")
        #expect(components.queryItems == [URLQueryItem(name: "app_challenge", value: first.challenge)])
    }

    @Test func readsTheCallback() throws {
        let code = try #require(URL(string: "com.rivermindpoker.app://signed-in?code=abc.def"))
        #expect(AppSignIn.outcome(of: code) == .code("abc.def"))
        let cancelled = try #require(URL(string: "com.rivermindpoker.app://signed-in?error=cancelled"))
        #expect(AppSignIn.outcome(of: cancelled) == .failed("cancelled"))
        let other = try #require(URL(string: "https://rivermindpoker.com/signed-in?code=x"))
        #expect(AppSignIn.outcome(of: other) == nil)
    }
}

private let guestAccount = #"""
    {"name":"Keen Marten 47","signed_in":false,"provider":null,"since":null,"username":null,
     "username_change_at":null,"sign_in":["google"]}
    """#
private let signedAccount = #"""
    {"name":"Keen Marten 47","signed_in":true,"provider":"google","since":1800000000.25,"username":null,
     "username_change_at":null,"sign_in":["google"]}
    """#

@MainActor
@Suite struct AccountModelTests {
    @Test func signsInAndKeepsTheAccountsCookie() async throws {
        let server = FakeServer([
            "GET /api/account": [.init(body: Data(guestAccount.utf8))],
            "POST /api/auth/app": [
                .init(headers: ["Set-Cookie": "rm_session=account-cookie; HttpOnly; Path=/"], body: Data(signedAccount.utf8))
            ],
        ])
        let store = MemorySessionStore("guest-cookie")
        let model = AccountModel(client: APIClient(server: local, session: store, transport: server.transport))
        await model.load()
        #expect(model.offered && !model.signedIn)

        var opened: URL?
        let signedIn = await model.signIn { url in
            opened = url
            return URL(string: "com.rivermindpoker.app://signed-in?code=the-code")!
        }
        #expect(signedIn)
        #expect(model.signedIn)
        #expect(model.account?.since == 1_800_000_000.25)
        #expect(store.load() == "account-cookie")
        #expect(opened?.path() == "/api/auth/google/start")
        // The app redeemed the code with its own guest's cookie and the secret behind the challenge.
        let finish = try #require(server.requests.last)
        #expect(finish.value(forHTTPHeaderField: "Cookie") == "rm_session=guest-cookie")
        let finishBody = try #require(finish.httpBody)
        let body = try JSONDecoder().decode(AppSignInRequest.self, from: finishBody)
        #expect(body.code == "the-code")
        let start = try #require(opened)
        let challenge = try #require(
            URLComponents(url: start, resolvingAgainstBaseURL: false)?.queryItems?.first?.value)
        #expect(AppSignIn.challenge(of: body.verifier) == challenge)
        #expect(model.notice?.contains("This guest is now your account") == true)
    }

    @Test func saysWhyASignInDidNotFinish() async {
        let server = FakeServer(["GET /api/account": (200, guestAccount)])
        let model = AccountModel(client: APIClient(server: local, transport: server.transport))
        await model.load()
        let declined = await model.signIn { _ in URL(string: "com.rivermindpoker.app://signed-in?error=cancelled")! }
        #expect(!declined)
        #expect(model.error == AppSignIn.message(for: "cancelled"))
        let closed = await model.signIn { _ in throw URLError(.userCancelledAuthentication) }
        #expect(!closed)
        #expect(model.error == AppSignIn.message(for: "cancelled"))
        #expect(!server.requests.contains { $0.url?.path() == "/api/auth/app" })
    }

    /// Sign in with Apple (D-42): the nonce's hash goes to Apple, the raw nonce and Apple's
    /// answer to the site with the guest's cookie, and the account's cookie is kept.
    @Test func signsInWithAppleAndKeepsTheAccountsCookie() async throws {
        let offered = guestAccount.replacingOccurrences(of: #"["google"]"#, with: #"["google","apple"]"#)
        let signed = signedAccount.replacingOccurrences(of: #""provider":"google""#, with: #""provider":"apple""#)
        let server = FakeServer([
            "GET /api/account": [.init(body: Data(offered.utf8))],
            "POST /api/auth/apple": [
                .init(headers: ["Set-Cookie": "rm_session=apple-cookie; HttpOnly; Path=/"], body: Data(signed.utf8))
            ],
        ])
        let store = MemorySessionStore("guest-cookie")
        let model = AccountModel(client: APIClient(server: local, session: store, transport: server.transport))
        await model.load()
        #expect(model.appleOffered && model.offered)

        let nonce = AppleSignIn.randomNonce()
        let hashed = AppleSignIn.hash(nonce)
        #expect(hashed.count == 64 && hashed == hashed.lowercased())
        let credential = AppleSignIn.Credential(identityToken: "header.claims.sig", authorizationCode: "one-time")
        #expect(await model.finishAppleSignIn(.success(credential), nonce: nonce))
        #expect(model.signedIn && model.providerName == "Apple")
        #expect(store.load() == "apple-cookie")
        let sent = try #require(server.requests.last)
        #expect(sent.value(forHTTPHeaderField: "Cookie") == "rm_session=guest-cookie")
        let body = try JSONDecoder().decode(AppleSignInRequest.self, from: try #require(sent.httpBody))
        #expect(body == AppleSignInRequest(identityToken: "header.claims.sig", authorizationCode: "one-time", nonce: nonce))

        // A closed sheet sends nothing and says so.
        let before = server.requests.count
        #expect(!(await model.finishAppleSignIn(.failure(CancellationError()), nonce: nonce)))
        #expect(model.error == AppSignIn.message(for: "cancelled"))
        #expect(server.requests.count == before)
    }

    @Test func hashesTheNonceAsApplesRequestCarriesIt() {
        #expect(AppleSignIn.hash("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    }

    @Test func choosesAUsernameAndShowsTheServersReason() async throws {
        let chosen = #"""
            {"name":"Ace_High","signed_in":true,"provider":"google","since":1,"username":"Ace_High",
             "username_change_at":1802592000.5,"sign_in":["google"]}
            """#
        let server = FakeServer([
            "GET /api/account": [.init(body: Data(signedAccount.utf8))],
            "PUT /api/account/username": [
                .init(status: 409, body: Data(#"{"detail":"That username is taken. Try another."}"#.utf8)),
                .init(body: Data(chosen.utf8)),
            ],
        ])
        let model = AccountModel(client: APIClient(server: local, transport: server.transport))
        await model.load()
        model.chosen = " Ace_High "
        await model.saveUsername()
        #expect(model.error == "That username is taken. Try another.")
        await model.saveUsername()
        #expect(model.account?.username == "Ace_High")
        #expect(model.notice == "Saved. You play as Ace_High.")
        let usernameBody = try #require(server.requests.last?.httpBody)
        let sent = try JSONDecoder().decode(UsernameRequest.self, from: usernameBody)
        #expect(sent.username == "Ace_High")
    }

    @Test func signsOutAndStartsAgainAsANewGuest() async throws {
        let server = FakeServer([
            "GET /api/account": [.init(body: Data(signedAccount.utf8)), .init(body: Data(guestAccount.utf8))],
            "POST /api/account/sign-out": [
                .init(status: 204, headers: ["Set-Cookie": "rm_session=; Max-Age=0; Path=/"], body: Data())
            ],
            "POST /api/session": [
                .init(
                    headers: ["Set-Cookie": "rm_session=new-guest; HttpOnly; Path=/"],
                    body: Data(#"{"player_id":"p2","name":"Bold Otter 3","created":true,"balance":20000}"#.utf8))
            ],
        ])
        let store = MemorySessionStore("account-cookie")
        let model = AccountModel(client: APIClient(server: local, session: store, transport: server.transport))
        await model.load()
        #expect(await model.signOut(everywhere: true))
        #expect(!model.signedIn)
        #expect(store.load() == "new-guest")
        let signOutBody = try #require(server.requests.first { $0.url?.path() == "/api/account/sign-out" }?.httpBody)
        let sent = try JSONDecoder().decode(SignOutRequest.self, from: signOutBody)
        #expect(sent.everywhere == true)
    }

    @Test func loadsTournamentTrophiesAlongsideAccount() async {
        let history = #"""
            {"results":[{"table_id":"t1","place":1,"entrants":6,"buy_in":1000,"prize":3900,"at":1800000000}],
             "trophies":{"played":3,"wins":1,"cashes":2,"prizes":6000,"net":3000}}
            """#
        let server = FakeServer([
            "GET /api/account": [.init(body: Data(signedAccount.utf8))],
            "GET /api/tournaments/history": [.init(body: Data(history.utf8))],
        ])
        let model = AccountModel(client: APIClient(server: local, transport: server.transport))
        await model.load()
        #expect(model.trophies == TournamentTrophies(played: 3, wins: 1, cashes: 2, prizes: 6000, net: 3000))
        #expect(
            TournamentWords.trophies(model.trophies)
                == "Tournaments: 3 played, 1 win, 2 in the money, prizes less entries +3,000")
    }
}
