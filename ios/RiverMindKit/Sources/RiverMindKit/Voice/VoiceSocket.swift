import Foundation
import Synchronization

/// The app's end of voice signalling v2 (P8.2), as `web/src/lib/voice/signalling-client.ts`
/// is a page's: requests answered by id, and notices handed on as they come, in order.
/// The handshake carries the app's voice origin (`rivermind-voice://app`, which the voice
/// service lists beside the site's) and no cookie: the voice token in `hello` is what
/// says who this is.
public final class VoiceSocket: Sendable {
    /// The origin the app's voice speaks from, as its web view's page did (P5D.10).
    public static let origin = "rivermind-voice://app"

    /// The socket ended before an answer came.
    public struct Closed: Error, Equatable, CustomStringConvertible {
        public var code: Int
        public var description: String { "closed: \(code)" }
    }

    struct State {
        var nextID = 1
        var waiting: [Int: CheckedContinuation<VoiceAnswer, any Error>] = [:]
        var closed: (code: Int, reason: String)?
        var onNotice: (@Sendable (VoiceNotice) -> Void)?
        var onClose: (@Sendable (Int, String) -> Void)?
        /// Notices that came before `listen`, handed on when it is called.
        var early: [VoiceNotice] = []
        var listening = false
    }

    private let task: URLSessionWebSocketTask
    private let session: URLSession
    private let opened = OpenSignal()
    private let state = Mutex(State())
    private let delegate: Delegate

    private init(url: URL) {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        configuration.timeoutIntervalForRequest = 60 * 60
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        delegate = Delegate(opened: opened)
        session = URLSession(configuration: configuration, delegate: delegate, delegateQueue: queue)
        var request = URLRequest(url: url)
        request.setValue(Self.origin, forHTTPHeaderField: "Origin")
        task = session.webSocketTask(with: request)
        task.maximumMessageSize = VoiceSignalling.maxMessageBytes * 4
    }

    /// Open the socket and start reading it: answers reach their requests at once, and
    /// notices wait for `listen`.
    public static func open(url: URL) async throws -> VoiceSocket {
        let socket = VoiceSocket(url: url)
        socket.task.resume()
        do {
            try await socket.opened.wait()
        } catch {
            socket.close()
            throw error
        }
        Task { await socket.read() }
        return socket
    }

    /// Each notice is handed to `notice` in the order it came, those before this call
    /// first, and `close` is called once when the socket ends, with its close code (1006
    /// when it just went), at once if it already has.
    public func listen(
        notice: @escaping @Sendable (VoiceNotice) -> Void, close: @escaping @Sendable (Int, String) -> Void
    ) {
        let closed = state.withLock { state in
            // Under the lock, so no later notice overtakes these.
            for one in state.early { notice(one) }
            state.early = []
            state.listening = true
            state.onNotice = notice
            if state.closed == nil { state.onClose = close }
            return state.closed
        }
        if let closed { close(closed.code, closed.reason) }
    }

    private func read() async {
        while true {
            let text: String
            do {
                switch try await task.receive() {
                case let .string(value): text = value
                case let .data(data): text = String(decoding: data, as: UTF8.self)
                @unknown default: continue
                }
            } catch {
                let code = task.closeCode.rawValue
                let reason = task.closeReason.map { String(decoding: $0, as: UTF8.self) } ?? ""
                finish(code: code == 0 ? 1006 : code, reason: reason)
                return
            }
            guard let message = try? JSONDecoder().decode(VoiceServerMessage.self, from: Data(text.utf8)) else {
                continue
            }
            switch message {
            case let .answer(answer):
                let waiter = state.withLock { $0.waiting.removeValue(forKey: answer.id) }
                waiter?.resume(returning: answer)
            case let .notice(notice):
                // Handed on outside the lock; the reading is one task, so in order.
                let handler: (@Sendable (VoiceNotice) -> Void)? = state.withLock { state in
                    if !state.listening { state.early.append(notice) }
                    return state.onNotice
                }
                handler?(notice)
            }
        }
    }

    private func finish(code: Int, reason: String) {
        let (waiting, onClose) = state.withLock { state -> ([CheckedContinuation<VoiceAnswer, any Error>], (@Sendable (Int, String) -> Void)?) in
            guard state.closed == nil else { return ([], nil) }
            state.closed = (code, reason)
            let waiting = Array(state.waiting.values)
            state.waiting = [:]
            let onClose = state.onClose
            state.onClose = nil
            state.onNotice = nil
            return (waiting, onClose)
        }
        for waiter in waiting { waiter.resume(throwing: Closed(code: code)) }
        onClose?(code, reason)
        session.finishTasksAndInvalidate()
    }

    /// The service's answer to a request, refusals included.
    public func ask<Request: VoiceRequest>(_ request: Request) async throws -> VoiceAnswer {
        let id: Int = try state.withLock { state in
            if let closed = state.closed { throw Closed(code: closed.code) }
            defer { state.nextID += 1 }
            return state.nextID
        }
        let text = String(decoding: try JSONEncoder().encode(VoiceEnvelope(id: id, request: request)), as: UTF8.self)
        return try await withCheckedThrowingContinuation { continuation in
            let closed: Int? = state.withLock { state in
                if let closed = state.closed { return closed.code }
                state.waiting[id] = continuation
                return nil
            }
            if let closed {
                continuation.resume(throwing: Closed(code: closed))
                return
            }
            task.send(.string(text)) { [weak self] error in
                guard error != nil, let self else { return }
                let waiter = self.state.withLock { $0.waiting.removeValue(forKey: id) }
                waiter?.resume(throwing: Closed(code: 1006))
            }
        }
    }

    /// A request that must succeed: a refusal throws `VoiceRefusal`.
    public func request<Request: VoiceRequest>(_ request: Request) async throws -> Request.Response {
        try await ask(request).response(to: Request.self)
    }

    public var isOpen: Bool { state.withLock { $0.closed == nil } }

    /// Close the socket from this end. `listen`'s close is called as for any other close,
    /// with 1005 (no status), as a browser reports a close its page asked for.
    public func close() {
        task.cancel(with: .normalClosure, reason: nil)
        opened.fail(URLError(.cancelled))
        finish(code: 1005, reason: "closed")
    }

    private final class Delegate: NSObject, URLSessionWebSocketDelegate, @unchecked Sendable {
        let opened: OpenSignal
        init(opened: OpenSignal) { self.opened = opened }

        func urlSession(
            _ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?
        ) {
            opened.succeed()
        }

        func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
            opened.fail(error ?? URLError(.networkConnectionLost))
        }
    }
}
