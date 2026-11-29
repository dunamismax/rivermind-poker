import RiverMindKit
import SwiftUI

@main
struct RiverMindApp: App {
    @State private var lobby = LobbyModel(client: .app(server: RiverMindApp.server), build: RiverMindApp.build)
    /// The guest's table, followed across launches (P5D.3).
    @State private var table = TableConnection(
        client: .app(server: RiverMindApp.server), memory: DefaultsTableMemory(server: RiverMindApp.server))
    /// What the guest chose in the settings (P5D.13).
    @State private var preferences = Preferences()
    @Environment(\.scenePhase) private var scenePhase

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
                .environment(\.cardBack, preferences.cardBack)
                .task {
                    table.watchNetwork()
                    table.start()
                }
        }
        .onChange(of: scenePhase) { _, phase in
            // Q-16: out of voice, the table lets go in the background and rejoins on return.
            switch phase {
            case .active: table.phase(.active)
            case .background: table.phase(.background)
            default: table.phase(.inactive)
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
                RootView(model: lobby, table: table)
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
                RootView(model: lobby, table: table)
            }
        #else
            RootView(model: lobby, table: table)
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
}
