// The app's native voice media (P8.2), over RiverMindMediaCore (../../bridge):
// one serial queue for every call on its objects, and frame sealers and openers
// made from closures. What a frame is sealed with is the caller's: this module
// never holds a key, and it never sends or plays a frame that skipped them
// (RiverMindMedia.h, D-15).

import Foundation
@_exported import RiverMindMediaCore

/// The one queue every call on a device, transport, producer or consumer runs
/// on, off the main thread: a produce blocks it until the voice service answers.
public final class MediaQueue: Sendable {
    private let queue = DispatchQueue(label: "com.rivermindpoker.voice.media", qos: .userInitiated)

    public init() {}

    public func run<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async { continuation.resume(with: Result { try body() }) }
        }
    }
}

/// Holds a media object that is not `Sendable` while it moves between the media
/// queue and its caller; only ever touch `value` on the media queue.
public struct MediaHandle<Value: AnyObject>: @unchecked Sendable {
    public let value: Value
    public init(_ value: Value) { self.value = value }
}

/// Seals each encoded frame; nil sends nothing. Runs on WebRTC's media threads.
public final class FrameSealer: NSObject, RMFrameSealer, Sendable {
    private let body: @Sendable (Data) -> Data?

    public init(_ body: @escaping @Sendable (Data) -> Data?) {
        self.body = body
    }

    public func sealFrame(_ frame: Data) -> Data? {
        body(frame)
    }
}

/// Opens each frame from the wire; nil drops it. Runs on WebRTC's media threads.
public final class FrameOpener: NSObject, RMFrameOpener, Sendable {
    private let body: @Sendable (Data) -> Data?

    public init(_ body: @escaping @Sendable (Data) -> Data?) {
        self.body = body
    }

    public func openFrame(_ frame: Data) -> Data? {
        body(frame)
    }
}
