import RiverMindKit
import SwiftUI

@main
struct RiverMindApp: App {
    @State private var lobby = LobbyModel(client: RiverMindApp.client, build: RiverMindApp.build)
    /// Multi-table manager (P13.4): follows up to 4 simultaneous tables, restoring the last
    /// table across launches (P5D.3) and keeping E2E voice scoped to the active table (D-15).
    @State private var multiTable = MultiTableSession(
        client: RiverMindApp.client, memory: DefaultsTableMemory(server: RiverMindApp.server))
    /// What the guest chose in the settings (P5D.13, P13.1, P13.2).
    @State private var preferences = Preferences()
    /// Private per-opponent player notes & 6 color tags (P14.2, Q-4).
    @State private var notes = PlayerNotesStore(client: RiverMindApp.client)
    @Environment(\.scenePhase) private var scenePhase
    /// Push notifications (P11.5): opt-in in the settings, once the server offers APNs.
    @UIApplicationDelegateAdaptor(PushDelegate.self) private var pushDelegate
    @State private var push = AppPush(
        service: RiverMindApp.client, permission: PhonePushPermission(), sandbox: AppPush.sandboxBuild)

    init() {
        #if DEBUG
            if ProcessInfo.processInfo.environment["RIVERMIND_LAUNCH_TIMING"] == "1" {
                print("APP-INIT \(Int(LaunchTiming.sinceProcessStart() * 1000)) ms")
            }
        #endif
    }

    var body: some Scene {
        WindowGroup {
            root
                .kitPage()  // the site's night and gold, dark whatever the phone's appearance (Q-12)
                .environment(preferences)
                .environment(notes)
                .environment(push)
                .environment(multiTable)
                .environment(\.cardBack, preferences.cardBack)
                .environment(\.feltTheme, preferences.feltTheme)
                .environment(\.deckColors, preferences.deckColors)
                .onChange(of: preferences.autoJumpTurn, initial: true) { _, on in
                    multiTable.autoJumpToTurn = on
                }
                .onChange(of: preferences.liveActivities) { _, on in
                    if !on { TableLiveActivityManager.endAllActive() }
                }
                .onChange(of: multiTable.activeTableID) { _, activeID in
                    if activeID == nil { TableLiveActivityManager.endAllActive() }
                }
                .onChange(of: lobby.balance, initial: true) { _, balance in
                    multiTable.syncBalance(balance)
                }
                .onChange(of: lobby.state) { _, state in
                    switch state {
                    case .deleted:
                        multiTable.forgetAll()
                        notes.clearLocal()
                    case let .ready(_, guest):
                        Task { await notes.sync(signedIn: guest.signedIn == true) }
                    default:
                        break
                    }
                }
                .task {
                    multiTable.watchNetwork()
                    multiTable.start()
                    PushDelegate.push = push
                    await push.start()
                }
        }
        .onChange(of: scenePhase) { _, phase in
            // Q-16: out of voice, open tables let go in the background and rejoin on return.
            switch phase {
            case .active: multiTable.phase(.active)
            case .background: multiTable.phase(.background)
            default: multiTable.phase(.inactive)
            }
        }
    }

    @ViewBuilder private var root: some View {
        #if DEBUG
            // `-gallery` opens the kit's gallery (P5D.5), for screenshots and its UI test.
            if ProcessInfo.processInfo.arguments.contains("-gallery") {
                NavigationStack { GalleryView() }
            } else if let (url, hidden) = VoiceCheckView.fromEnvironment {
                // Voice's design check (P5D.9): the site's voice code in a web view.
                VoiceCheckView(url: url, hidden: hidden)
            } else if let size = Self.window {
                // `RIVERMIND_WINDOW=WxH` gives the app a window of that size inside the screen,
                // as split view and Stage Manager do, for the layout's UI test (P5D.12).
                RootView(model: lobby, multiTable: multiTable)
                    .frame(width: size.width, height: size.height)
                    .background {
                        // Where the window is, for the test: an element of its own, so the
                        // screens inside keep their identifiers.
                        Rectangle().fill(Color.black.opacity(0.01))
                            .accessibilityElement()
                            .accessibilityLabel("Window")
                            .accessibilityIdentifier("debug.window")
                    }
                    .border(Color.gray)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else {
                RootView(model: lobby, multiTable: multiTable)
            }
        #else
            RootView(model: lobby, multiTable: multiTable)
        #endif
    }

    #if DEBUG
        static var window: CGSize? {
            let parts = (ProcessInfo.processInfo.environment["RIVERMIND_WINDOW"] ?? "").split(separator: "x")
            guard parts.count == 2, let width = Double(parts[0]), let height = Double(parts[1]) else { return nil }
            return CGSize(width: width, height: height)
        }
    #endif

    /// This build's number, or in a debug build the older one `RIVERMIND_PRETEND_BUILD`
    /// names, for the UI test of the update screen (P5D.11).
    static var build: Int {
        #if DEBUG
            if let pretend = ProcessInfo.processInfo.environment["RIVERMIND_PRETEND_BUILD"].flatMap(Int.init) {
                return pretend
            }
        #endif
        return AppBuild.number
    }

    /// The live site, or in a debug build the server `RIVERMIND_SERVER` names
    /// (the UI tests and `ios/test.sh` set it to a local Node server).
    static var server: Server {
        #if DEBUG
            if let local = Server.from(environment: ProcessInfo.processInfo.environment) {
                return local
            }
        #endif
        return .live
    }

    /// The app's client for `server`.
    static var client: APIClient { .app(server: server, timeout: requestTimeout) }

    /// The app's request timeout. In a debug build against a local server (the UI tests),
    /// `RIVERMIND_REQUEST_TIMEOUT` seconds, or 60: CI's macOS runner once took longer than
    /// the app's 15 s to answer a lobby request, and the test saw "No connection" (P6A.13).
    static var requestTimeout: TimeInterval {
        #if DEBUG
            let environment = ProcessInfo.processInfo.environment
            if Server.from(environment: environment) != nil {
                return environment["RIVERMIND_REQUEST_TIMEOUT"].flatMap(TimeInterval.init) ?? 60
            }
        #endif
        return APIClient.defaultTimeout
    }
}
