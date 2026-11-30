import GameController
import RiverMindKit
import UIKit

/// V held to talk on a hardware keyboard (P6A.10). A SwiftUI shortcut acts on a key's press
/// alone, and no UIKit responder at the table gets presses while nothing there holds the
/// focus (a recognizer on the window saw none in the Simulator), so V is read from the
/// GameController keyboard, which reports every key going down and coming up. `TalkKey`
/// decides what the voice page is told; this hands it the keys and what stands around them.
@MainActor final class TalkKeyReader {
    private var key = TalkKey()
    private var context: () -> TalkKey.Context = {
        TalkKey.Context(inVoice: false, pushToTalk: false, shortcuts: false, editing: false, modified: false)
    }
    private var send: (VoiceCommand) -> Void = { _ in }
    /// The text fields and views being edited now: while any is, V is typed there.
    private var editing = Set<ObjectIdentifier>()
    private var observers: [NSObjectProtocol] = []

    /// Starts reading V at a table. `context` is asked at each press.
    func start(context: @escaping () -> TalkKey.Context, send: @escaping (VoiceCommand) -> Void) {
        stop()
        self.context = context
        self.send = send
        let center = NotificationCenter.default
        let watch: [(Notification.Name, Bool)] = [
            (UITextField.textDidBeginEditingNotification, true), (UITextField.textDidEndEditingNotification, false),
            (UITextView.textDidBeginEditingNotification, true), (UITextView.textDidEndEditingNotification, false),
        ]
        for (name, begins) in watch {
            observers.append(
                center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                    let field = note.object.map { ObjectIdentifier($0 as AnyObject) }
                    MainActor.assumeIsolated { self?.editing(field, begins: begins) }
                })
        }
        observers.append(
            center.addObserver(forName: .GCKeyboardDidConnect, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.hook() }
            })
        observers.append(
            center.addObserver(forName: .GCKeyboardDidDisconnect, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.cancel() }
            })
        hook()
    }

    /// Stops reading, and lets go of a hold.
    func stop() {
        cancel()
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers = []
        editing = []
        GCKeyboard.coalesced?.keyboardInput?.keyChangedHandler = nil
    }

    /// The hold ends without a release: the app left the foreground or the keyboard went.
    func cancel() {
        if let command = key.up() { send(command) }
    }

    private func editing(_ field: ObjectIdentifier?, begins: Bool) {
        guard let field else { return }
        if begins {
            editing.insert(field)
            // A field that takes the keys mid-hold ends it.
            cancel()
        } else {
            editing.remove(field)
        }
    }

    private func hook() {
        guard let keyboard = GCKeyboard.coalesced else { return }
        // Delivered on the main queue, the handler queue's default.
        keyboard.handlerQueue = .main
        keyboard.keyboardInput?.keyChangedHandler = { [weak self] input, _, code, pressed in
            guard code == .keyV else { return }
            let modified = [GCKeyCode.leftGUI, .rightGUI, .leftControl, .rightControl, .leftAlt, .rightAlt]
                .contains { input.button(forKeyCode: $0)?.isPressed == true }
            MainActor.assumeIsolated { self?.changed(pressed: pressed, modified: modified) }
        }
    }

    private func changed(pressed: Bool, modified: Bool) {
        var context = context()
        context.editing = context.editing || !editing.isEmpty
        context.modified = modified
        let command = pressed ? key.down(context) : key.up()
        #if DEBUG
            if ProcessInfo.processInfo.environment["RIVERMIND_KEY_LOG"] == "1" {
                print("TALK-KEY \(pressed ? "down" : "up") \(command.map { "\($0)" } ?? "-")")
            }
        #endif
        if let command { send(command) }
    }
}
