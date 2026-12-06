import RiverMindKit
import SwiftUI
import UIKit
import UserNotifications

// Push notifications in the app (P11.5): opt-in in the settings, once the server offers
// them (`AppPush`). The app is signed with the `aps-environment` entitlement: development
// in a debug build, whose tokens go through Apple's sandbox, and production in a release.

/// Hands the phone's device token to `AppPush`, and shows a notice that comes while the
/// app is open as a banner too.
final class PushDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    @MainActor static var push: AppPush?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in await Self.push?.received(token: deviceToken) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
        // No token (no network, or a build without the entitlement): nothing is sent.
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .sound]
    }

    /// A tapped notification opens what it is about: a friend's invite opens the invite, as
    /// its link does; a turn alert opens the app at the table it follows.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard let path = response.notification.request.content.userInfo["url"] as? String,
              let url = URL(string: path, relativeTo: URL(string: "https://rivermindpoker.com"))
        else { return }
        await MainActor.run { Self.open(url.absoluteURL) }
    }

    /// What opens a tapped notification's link; until the lobby sets it, the link waits.
    @MainActor static var opener: ((URL) -> Void)? {
        didSet {
            if let opener, let waiting { opener(waiting) }
            if opener != nil { waiting = nil }
        }
    }

    @MainActor private static var waiting: URL?

    @MainActor private static func open(_ url: URL) {
        if let opener { opener(url) } else { waiting = url }
    }
}

/// The phone's notification permission and APNs registration.
@MainActor
struct PhonePushPermission: PushPermission {
    func request() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    func register() {
        UIApplication.shared.registerForRemoteNotifications()
    }

    func unregister() {
        UIApplication.shared.unregisterForRemoteNotifications()
    }
}

extension AppPush {
    /// A debug build's tokens are development ones, sent through Apple's sandbox.
    static var sandboxBuild: Bool {
        #if DEBUG
            true
        #else
            false
        #endif
    }
}
