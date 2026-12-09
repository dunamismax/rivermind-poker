import AuthenticationServices
import RiverMindKit
import SwiftUI

/// Your profile (P11.1), as the site's `ProfilePage.svelte` has it: who the app plays as,
/// signing in with Google in Apple's sign-in sheet (`WebAuthenticationSession`, no SDK of
/// Google's) or with Apple (D-42, Apple's own button and sheet, asking for no name or email),
/// the username, and signing out. Deleting stays in the lobby (P5D.11).
struct ProfileView: View {
    let lobby: LobbyModel
    let table: TableConnection
    @State private var model: AccountModel
    @Environment(\.webAuthenticationSession) private var webAuthenticationSession
    @Environment(AppPush.self) private var push: AppPush?
    @Environment(PlayerNotesStore.self) private var notes: PlayerNotesStore?
    @Environment(\.colorScheme) private var colorScheme
    /// The nonce of the Apple sign-in under way, whose hash went in Apple's request.
    @State private var appleNonce = ""

    init(lobby: LobbyModel, table: TableConnection) {
        self.lobby = lobby
        self.table = table
        _model = State(initialValue: AccountModel(client: lobby.client))
    }

    var body: some View {
        List {
            if let notice = model.notice {
                Section {
                    Label(notice, systemImage: "checkmark.circle")
                        .foregroundStyle(Palette.paper.color)
                        .accessibilityIdentifier("profile.notice")
                }
            }
            if let error = model.error {
                Section {
                    Label(error, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Palette.redLight.color)
                        .accessibilityIdentifier("profile.error")
                }
            }
            if let account = model.account {
                Section {
                    LabeledContent("You play as") {
                        Text(account.name)
                            .foregroundStyle(Palette.gold.color)
                            .accessibilityIdentifier("profile.name")
                    }
                    if account.signedIn {
                        Label("Signed in with \(model.providerName)", systemImage: "person.crop.circle.badge.checkmark")
                        if let since = account.since {
                            LabeledContent("Account since") {
                                Text(Date(timeIntervalSince1970: since), format: .dateTime.year().month().day())
                            }
                        }
                    } else {
                        Label("Guest", systemImage: "person.crop.circle")
                    }
                } footer: {
                    Text(
                        account.signedIn
                            ? "Sign in the same way on the site or another iPhone to play as you there, with the same chips, hands and stats."
                            : "You play as a guest, with no account and no sign-in. The site in a browser is a guest of its own."
                    )
                }
                if let bankroll = model.wallet?.bankroll {
                    bankrollSection(bankroll)
                }
                if let trophies = model.trophies, let summary = TournamentWords.trophies(trophies) {
                    TournamentTrophiesSection(trophies: trophies, summary: summary, identifierPrefix: "profile.trophies")
                }
                if let results = model.tournamentHistory?.results, !results.isEmpty {
                    TournamentHistorySection(results: results, identifierPrefix: "profile.tournaments")
                }
                if !account.signedIn, model.offered || model.appleOffered {
                    signInSection
                }
                if account.signedIn {
                    usernameSection(account)
                    listedSection(account)
                    signOutSection
                }
            } else if model.error == nil {
                ProgressView()
            }
        }
        .navigationTitle("Your profile")
        .scrollContentBackground(.hidden)
        .kitPage()
        .disabled(model.busy)
        .task { await model.load() }
        .accessibilityIdentifier("profile")
    }

    /// The bankroll (P11.2): what play won or lost, kept apart from the free chips.
    private func bankrollSection(_ bankroll: Bankroll) -> some View {
        Section {
            Text(ReloadWords.net(bankroll))
                .foregroundStyle(Palette.paper.color)
                .accessibilityIdentifier("profile.net")
            Text(ReloadWords.reloaded(bankroll))
                .kitFont(Metrics.textS)
                .foregroundStyle(Palette.haze.text)
                .accessibilityIdentifier("profile.reloaded")
            if bankroll.chipsInPlay > 0 {
                LabeledContent("At tables now", value: "\(ConfigResponse.chips(bankroll.chipsInPlay)) chips")
            }
        } header: {
            Text("Your bankroll")
        }
    }

    private var signInSection: some View {
        Section {
            if model.appleOffered {
                SignInWithAppleButton(.signIn) { request in
                    let nonce = AppleSignIn.randomNonce()
                    appleNonce = nonce
                    // No name and no email: Apple tells the site an account number alone.
                    request.requestedScopes = []
                    request.nonce = AppleSignIn.hash(nonce)
                } onCompletion: { result in
                    let nonce = appleNonce
                    let credential = result.flatMap { authorization -> Result<AppleSignIn.Credential, any Error> in
                        guard let apple = authorization.credential as? ASAuthorizationAppleIDCredential,
                              let token = apple.identityToken.flatMap({ String(data: $0, encoding: .utf8) })
                        else { return .failure(ASAuthorizationError(.invalidResponse)) }
                        return .success(AppleSignIn.Credential(
                            identityToken: token,
                            authorizationCode: apple.authorizationCode.flatMap { String(data: $0, encoding: .utf8) }))
                    }
                    Task {
                        if await model.finishAppleSignIn(credential, nonce: nonce) {
                            await notes?.sync(signedIn: true)
                            await lobby.accountChanged(leaving: table)
                            await model.load()
                        }
                    }
                }
                .signInWithAppleButtonStyle(colorScheme == .dark ? .white : .black)
                .frame(height: 44)
                .disabled(model.busy)
                .accessibilityIdentifier("profile.signInApple")
            }
            if model.offered {
                Button {
                    Task {
                        let signedIn = await model.signIn { url in
                            try await webAuthenticationSession.authenticate(
                                using: url,
                                callback: .customScheme(AppSignIn.callbackScheme),
                                preferredBrowserSession: .shared,
                                additionalHeaderFields: [:])
                        }
                        if signedIn {
                            await notes?.sync(signedIn: true)
                            await lobby.accountChanged(leaving: table)
                            await model.load()
                        }
                    }
                } label: {
                    Label("Sign in with Google", systemImage: "person.badge.key")
                }
                .accessibilityIdentifier("profile.signIn")
            }
        } header: {
            Text("Sign in")
        } footer: {
            Text(
                "Optional. Keep this guest’s chips, hands and stats as your account’s, play as you on other devices, and choose a username. The site asks Apple and Google only for an account number: never your email address, name or picture. An account made with Apple signs in from the app. Signing in where another guest already plays leaves that guest as it is; nothing is merged and no chips move."
            )
        }
    }

    private func usernameSection(_ account: AccountResponse) -> some View {
        @Bindable var model = model
        return Section {
            TextField("Username", text: $model.chosen)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .textContentType(.username)
                .submitLabel(.done)
                .onSubmit { Task { await save() } }
                .accessibilityIdentifier("profile.username")
            Button(account.username == nil ? "Choose username" : "Change username") {
                Task { await save() }
            }
            .disabled(model.chosen.trimmingCharacters(in: .whitespaces).isEmpty)
            .accessibilityIdentifier("profile.saveUsername")
        } header: {
            Text("Your username")
        } footer: {
            if let next = account.usernameChangeAt {
                Text(
                    "You can choose another username from \(Date(timeIntervalSince1970: next).formatted(date: .long, time: .omitted)). Changing only its capitals is always fine."
                )
            } else {
                Text(
                    "Others see it at the table and in their hands. 3 to 20 letters, digits and underscores, starting with a letter, and yours alone whatever its capitals. After a change you can change it again in 30 days."
                )
            }
        }
    }

    /// Show or hide the account on the leaderboards and its profile (P11.3).
    private func listedSection(_ account: AccountResponse) -> some View {
        Section {
            Text(
                account.listed == false
                    ? "You are hidden from the leaderboards and from others."
                    : account.username == nil ? "Choose a username to be listed." : "You are shown on the leaderboards and to others."
            )
            .accessibilityIdentifier("profile.listedState")
            Button(account.listed == false ? "Show me" : "Hide me") { Task { await model.toggleListed() } }
                .accessibilityIdentifier("profile.listed")
        } header: {
            Text("Leaderboards")
        } footer: {
            Text(
                "With a username, you are listed on the leaderboards once you have played enough hands, and others can see your profile: your username, a few stats and your milestones. You can hide both; you keep your own stats either way."
            )
        }
    }

    private func save() async {
        await model.saveUsername()
        await lobby.accountChanged(leaving: table)
    }

    private var signOutSection: some View {
        Section {
            Button("Sign out") { signOut(everywhere: false) }
                .accessibilityIdentifier("profile.signOut")
            Button("Sign out everywhere", role: .destructive) { signOut(everywhere: true) }
                .accessibilityIdentifier("profile.signOutEverywhere")
        } header: {
            Text("Sign out")
        } footer: {
            Text(
                "Your account keeps everything. This iPhone then plays as a new guest until you sign in again. Signing out everywhere also signs out the site and every other device."
            )
        }
    }

    private func signOut(everywhere: Bool) {
        Task {
            // The account's devices are told nothing more on this phone (P11.5): forgotten
            // while the session is still the account's.
            await push?.leave()
            if await model.signOut(everywhere: everywhere) {
                notes?.resetForSignOut()
                await lobby.accountChanged(leaving: table)
            }
        }
    }
}
