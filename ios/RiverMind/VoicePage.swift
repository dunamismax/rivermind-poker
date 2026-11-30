import AVFoundation
import RiverMindKit
import SwiftUI
import WebKit

/// Table voice's page (P5D.10, D-24): the site's own voice code, built into the app by
/// `pnpm voice:bundle` (`Voice.bundle`), in a web view the person never sees. WebKit runs a
/// page only while its view is in a window, so the view is a transparent point there.
///
/// The page is served from the app's own files under `rivermind-voice://app/`, never
/// fetched from the site, with the site's policy; its two API calls (whether voice is
/// offered, and a voice token) are made by the app with the guest's session. Its signalling
/// goes to the server the app plays on, whose voice service allows the app's origin.
@MainActor final class VoicePage: NSObject, WKUIDelegate, WKNavigationDelegate {
    static let scheme = "rivermind-voice"

    let voice: AppVoice
    let webView: WKWebView
    private let files: VoiceFiles

    /// Whether the app holds this build's voice page: a build made without
    /// `pnpm voice:bundle` has none, and offers no voice.
    static var bundled: URL? { Bundle.main.url(forResource: "Voice", withExtension: "bundle") }

    init(voice: AppVoice, client: APIClient) {
        self.voice = voice
        let configuration = WKWebViewConfiguration()
        files = VoiceFiles(root: Self.bundled, client: client)
        configuration.setURLSchemeHandler(files, forURLScheme: Self.scheme)
        configuration.allowsInlineMediaPlayback = true
        configuration.mediaTypesRequiringUserActionForPlayback = []
        // The page keeps the person's voice settings (their mutes and volumes) as the
        // site does, in its storage, which stays on the phone.
        configuration.websiteDataStore = .default()
        let messages = WKUserContentController()
        #if DEBUG
            // The Simulator's microphone gives no audio on a Mac, so a debug build's UI tests
            // speak with a tone (`RIVERMIND_VOICE_TONE`, in Hz) instead. A release build has
            // no such script: the page always asks for the real microphone there.
            if let tone = ProcessInfo.processInfo.environment["RIVERMIND_VOICE_TONE"].flatMap(Double.init) {
                messages.addUserScript(
                    WKUserScript(source: Self.toneScript(hz: tone), injectionTime: .atDocumentStart, forMainFrameOnly: true))
            }
        #endif
        configuration.userContentController = messages
        webView = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: configuration)
        #if DEBUG
            webView.isInspectable = true
        #endif
        super.init()
        #if DEBUG
            Self.log("a voice page is made")
        #endif
        messages.add(Receiver(page: self), name: "voice")
        webView.uiDelegate = self
        webView.navigationDelegate = self
        voice.run = { [weak self] script in
            self?.webView.evaluateJavaScript(script) { _, error in
                if let error { Self.log("a script failed: \(error.localizedDescription)") }
            }
        }
        load(server: client.server)
    }

    private func load(server: Server) {
        guard Self.bundled != nil else { return }
        var components = URLComponents()
        components.scheme = Self.scheme
        components.host = "app"
        components.path = "/index.html"
        components.queryItems = [URLQueryItem(name: "server", value: server.origin.absoluteString)]
        webView.load(URLRequest(url: components.url!))
    }

    fileprivate func received(_ body: Any) {
        guard let data = try? JSONSerialization.data(withJSONObject: body) else { return }
        voice.receive(data)
        #if DEBUG
            // `RIVERMIND_VOICE_VECTORS=1`: RFC 9605's vectors in this page once it is ready,
            // for the UI tests, which read the answer in the panel.
            if voice.ready, !askedVectors, ProcessInfo.processInfo.environment["RIVERMIND_VOICE_VECTORS"] == "1" {
                askedVectors = true
                voice.send(.vectors)
            }
            // `RIVERMIND_VOICE_DIAGNOSTICS=1`: what the page hears of each stream, twice a
            // second, for the UI tests that check what deafen and a person's mute and volume do.
            if voice.ready, diagnosing == nil, ProcessInfo.processInfo.environment["RIVERMIND_VOICE_DIAGNOSTICS"] == "1" {
                diagnosing = Task { [weak self] in
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .milliseconds(500))
                        guard let self else { return }
                        voice.send(.diagnostics)
                    }
                }
            }
        #endif
    }

    #if DEBUG
        private var askedVectors = false
        private var diagnosing: Task<Void, Never>?
    #endif

    // The microphone, for the app's own page alone: the person chose to join voice, and
    // iOS asks once for the app itself.
    func webView(
        _ webView: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
        initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType
    ) async -> WKPermissionDecision {
        origin.protocol == Self.scheme && type == .microphone ? .grant : .deny
    }

    // The page never goes anywhere else.
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
        action.request.url?.scheme == Self.scheme ? .allow : .cancel
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        // Its process ended (memory, or the system): load it again, and the room with it.
        Self.log("the voice page's process ended; loading it again")
        voice.reloaded()
        webView.reload()
    }

    #if DEBUG
        /// A microphone that sends a tone, pulsed like speech so that noise suppression lets
        /// it through: what `getUserMedia` gives the page in a debug build's UI tests.
        static func toneScript(hz: Double) -> String {
            """
            (() => {
              const devices = navigator.mediaDevices;
              if (!devices) return;
              devices.getUserMedia = async (asked) => {
                if (!asked || !asked.audio) throw new DOMException('only a microphone', 'NotSupportedError');
                const context = new AudioContext({ sampleRate: 48000 });
                const tone = new OscillatorNode(context, { frequency: \(hz) });
                const pulse = new GainNode(context, { gain: 0 });
                const at = context.currentTime + 0.05;
                for (let i = 0; i < 1200; i++) {
                  pulse.gain.setValueAtTime(0.3, at + i * 0.5);
                  pulse.gain.setValueAtTime(0, at + i * 0.5 + 0.35);
                }
                const out = new MediaStreamAudioDestinationNode(context, { channelCount: 1 });
                tone.connect(pulse).connect(out);
                tone.start();
                await context.resume().catch(() => {});
                return out.stream;
              };
            })();
            """
        }
    #endif

    static func log(_ line: String) {
        print("[voice] \(line)")
    }

    /// The handler the page posts to, holding the page weakly: the content controller keeps
    /// its handlers for good.
    private final class Receiver: NSObject, WKScriptMessageHandler {
        weak var page: VoicePage?
        init(page: VoicePage) { self.page = page }
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            MainActor.assumeIsolated { page?.received(message.body) }
        }
    }
}

/// `rivermind-voice://app/`: the voice page's files from the app, with the site's policy,
/// and its two API calls made by the app with the guest's session.
@MainActor final class VoiceFiles: NSObject, WKURLSchemeHandler {
    let root: URL?
    let client: APIClient
    private var stopped: Set<ObjectIdentifier> = []

    init(root: URL?, client: APIClient) {
        self.root = root
        self.client = client
    }

    /// The site's page policy (`csp.ts`), with the voice service of the app's server as the
    /// one place beyond the page it may connect to.
    var policy: String {
        var socket = URLComponents(url: client.server.origin, resolvingAgainstBaseURL: false)!
        socket.scheme = socket.scheme == "https" ? "wss" : "ws"
        socket.path = ""
        return [
            "default-src 'self'", "img-src 'self' data:", "style-src 'self'",
            "script-src 'self' 'wasm-unsafe-eval'", "connect-src 'self' \(socket.url!.absoluteString)",
            "object-src 'none'", "base-uri 'self'", "form-action 'none'",
        ].joined(separator: "; ")
    }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        let path = url.path
        if path.hasPrefix("/api/") {
            let method = task.request.httpMethod ?? "GET"
            let id = ObjectIdentifier(task)
            Task {
                let (status, body) = await answer(method: method, path: path)
                if stopped.remove(id) != nil { return }
                respond(task, url: url, status: status, type: "application/json", body: body)
            }
            return
        }
        let name = path == "/" || path.isEmpty ? "index.html" : String(path.dropFirst())
        guard let root, !name.contains(".."), let body = try? Data(contentsOf: root.appending(path: name)) else {
            respond(task, url: url, status: 404, type: "text/plain", body: Data())
            return
        }
        respond(task, url: url, status: 200, type: Self.type(of: name), body: body)
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        stopped.insert(ObjectIdentifier(task))
    }

    /// The page's API calls: whether voice is offered, and a voice token for a table. Any
    /// other is refused: the page has no business elsewhere in the API.
    private func answer(method: String, path: String) async -> (Int, Data) {
        let parts = path.split(separator: "/").map(String.init)
        do {
            if method == "GET", parts == ["api", "voice"] {
                return (200, try JSONEncoder().encode(try await client.voiceOffer()))
            }
            if method == "POST", parts.count == 4, parts[0] == "api", parts[1] == "tables", parts[3] == "voice" {
                let table = parts[2].removingPercentEncoding ?? parts[2]
                return (200, try JSONEncoder().encode(try await client.voiceToken(table: table)))
            }
            return (404, Self.detail("Not found"))
        } catch let APIError.status(code, detail) {
            return (code, Self.detail(detail ?? "The server answered \(code)."))
        } catch let APIError.limited(detail, _) {
            return (429, Self.detail(detail ?? "Too many requests; wait a moment."))
        } catch {
            return (502, Self.detail(error.localizedDescription))
        }
    }

    private static func detail(_ text: String) -> Data {
        (try? JSONSerialization.data(withJSONObject: ["detail": text])) ?? Data()
    }

    private static func type(of name: String) -> String {
        switch (name as NSString).pathExtension {
        case "html": "text/html; charset=utf-8"
        case "js": "text/javascript"
        case "wasm": "application/wasm"
        case "json": "application/json"
        case "css": "text/css"
        default: "application/octet-stream"
        }
    }

    private func respond(_ task: any WKURLSchemeTask, url: URL, status: Int, type: String, body: Data) {
        let response = HTTPURLResponse(
            url: url, statusCode: status, httpVersion: "HTTP/1.1",
            headerFields: [
                "Content-Type": type, "Content-Security-Policy": policy, "Cache-Control": "no-store",
                "Permissions-Policy": "microphone=(self), camera=(), geolocation=()",
            ])!
        task.didReceive(response)
        task.didReceive(body)
        task.didFinish()
    }
}

/// The page's view: a transparent point in the window, where WebKit runs it.
struct VoicePageView: UIViewRepresentable {
    let page: VoicePage
    func makeUIView(context: Context) -> WKWebView {
        page.webView.isOpaque = false
        page.webView.backgroundColor = .clear
        page.webView.alpha = 0.01
        page.webView.isUserInteractionEnabled = false
        page.webView.accessibilityElementsHidden = true
        return page.webView
    }
    func updateUIView(_ view: WKWebView, context: Context) {}
}

/// The phone's audio while the guest is in voice: play and record for a voice chat, to
/// the speaker unless a headset is in, Bluetooth headsets included. Out of voice the app
/// lets the audio go, so music elsewhere plays on. A call that takes the audio ends voice,
/// as the background does (Q-16).
@MainActor final class VoiceAudio {
    private var active = false
    private var observer: (any NSObjectProtocol)?

    init(voice: AppVoice) {
        observer = NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification, object: nil, queue: .main
        ) { [weak voice] note in
            let began =
                (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
                .flatMap(AVAudioSession.InterruptionType.init) == .began
            MainActor.assumeIsolated { if began { voice?.end(.interruption) } }
        }
    }

    func follow(_ phase: String?) {
        let wanted = phase == "joining" || phase == "in" || phase == "reconnecting"
        guard wanted != active else { return }
        active = wanted
        let session = AVAudioSession.sharedInstance()
        do {
            if wanted {
                try session.setCategory(
                    .playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetoothHFP])
                try session.setActive(true)
            } else {
                try session.setActive(false, options: .notifyOthersOnDeactivation)
                TableSounds.ambient()
            }
        } catch {
            VoicePage.log("the audio session: \(error.localizedDescription)")
        }
    }
}
