import RiverMindKit
import SwiftUI
import UIKit
import UserNotifications

// Push notifications in the app (P11.5), behind the server's switch: `AppPush` asks the
// phone for nothing until the server offers APNs, which it does only once the owner's APNs
// key is on the host. The release build then also needs the push entitlement
// (`aps-environment`) and a profile with the Push Notifications capability (docs/ios.md).

/// Hands the phone's device token to `AppPush`.
final class PushDelegate: NSObject, UIApplicationDelegate {
    @MainActor static var push: AppPush?

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { @MainActor in await Self.push?.received(token: deviceToken) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
        // Without the push entitlement (as today) registration fails here, and nothing is sent.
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
}
