// What a person chose about table voice in the app (P8.2): a port of
// web/src/lib/voice/settings.ts, kept on the phone in the app's own defaults, as the
// page keeps it in the browser's storage. Nothing here leaves the phone.
//
// The microphone's device and the speakers are the phone's to choose (its route), and the
// browser's three processing switches are the phone's voice processing, always on; what is
// left is the page's own choices. Anything missing or malformed reads as its default.

import Foundation

public struct VoiceSettings: Equatable, Sendable {
    /// The bitrates a person may choose (docs/voice.md): a saver, the default and a high one.
    public static let bitrates = [32000, 64000, 96000]
    /// A phone keeps this many players' volumes and mutes, the latest first.
    public static let maxPeople = 200
    public static let storageKey = "rivermind.voice"

    /// One player's volume or mute, by public reference.
    public struct Entry<Value: Equatable & Sendable>: Equatable, Sendable {
        public var ref: String
        public var value: Value
    }

    /// The last choice made on the card (`join`, `listen` or `not-now`), which the next
    /// table makes without asking; nil until the first. With `ask`, the card always asks.
    public var choice: String?
    public var ask = false
    /// Hold a button (or V on a keyboard) to talk, instead of an open microphone.
    public var pushToTalk = false
    /// Noise suppression on top of the phone's voice processing.
    public var denoise = true
    public var bitrate = 64000
    /// Each voice from its seat's side of the table: kept for the page's sake, and
    /// without effect in the app, whose voice plays in one channel.
    public var spatial = true
    /// Oldest first, as the page's maps keep them.
    public var volumes: [Entry<Double>] = []
    public var mutes: [Entry<Bool>] = []

    public init() {}

    public func volume(_ ref: String) -> Double? { volumes.first { $0.ref == ref }?.value }
    public func mute(_ ref: String) -> Bool? { mutes.first { $0.ref == ref }?.value }

    /// Whether to show the voice card on sitting down, or go straight to a choice.
    public var firstStep: String { ask || choice == nil ? "ask" : choice! }

    public mutating func setVolume(_ ref: String, _ volume: Double) {
        volumes = Self.with(volumes, ref, Self.clampVolume(volume))
    }

    public mutating func setMute(_ ref: String, _ muted: Bool) {
        mutes = Self.with(mutes, ref, muted)
    }

    public static func clampVolume(_ volume: Double) -> Double {
        volume.isFinite ? min(2, max(0, (volume * 100).rounded() / 100)) : 1
    }

    /// Set a per-player entry, moving it to the newest end and keeping the newest
    /// `maxPeople`.
    static func with<Value>(_ list: [Entry<Value>], _ ref: String, _ value: Value) -> [Entry<Value>] {
        var rest = list.filter { $0.ref != ref }
        rest.append(Entry(ref: ref, value: value))
        return Array(rest.suffix(maxPeople))
    }

    // MARK: Stored

    /// The settings as stored (the page's JSON), with anything missing or malformed at its
    /// default.
    public static func parse(_ data: Data?) -> VoiceSettings {
        var settings = VoiceSettings()
        guard let data, let stored = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return settings
        }
        if let choice = stored["choice"] as? String, ["join", "listen", "not-now"].contains(choice) {
            settings.choice = choice
        }
        func flag(_ name: String) -> Bool? {
            guard let number = stored[name] as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else { return nil }
            return number.boolValue
        }
        if let value = flag("ask") { settings.ask = value }
        if let value = flag("pushToTalk") { settings.pushToTalk = value }
        if let value = flag("denoise") { settings.denoise = value }
        if let value = flag("spatial") { settings.spatial = value }
        if let bitrate = stored["bitrate"] as? Int, bitrates.contains(bitrate) { settings.bitrate = bitrate }
        let isRef = { (ref: String) in !ref.isEmpty && ref.count <= 64 }
        if let volumes = stored["volumes"] as? [[Any]] {
            for pair in volumes where pair.count == 2 {
                if let ref = pair[0] as? String, isRef(ref), let volume = pair[1] as? Double {
                    settings.volumes = with(settings.volumes, ref, clampVolume(volume))
                }
            }
        }
        if let mutes = stored["mutes"] as? [[Any]] {
            for pair in mutes where pair.count == 2 {
                if let ref = pair[0] as? String, isRef(ref), let number = pair[1] as? NSNumber,
                   CFGetTypeID(number) == CFBooleanGetTypeID()
                {
                    settings.mutes = with(settings.mutes, ref, number.boolValue)
                }
            }
        }
        return settings
    }

    /// As stored: the maps as lists of pairs, which keep their order.
    public var data: Data {
        var stored: [String: Any] = [
            "ask": ask, "pushToTalk": pushToTalk, "denoise": denoise, "bitrate": bitrate, "spatial": spatial,
            "volumes": volumes.map { [$0.ref, $0.value] as [Any] },
            "mutes": mutes.map { [$0.ref, $0.value] as [Any] },
        ]
        if let choice { stored["choice"] = choice }
        return (try? JSONSerialization.data(withJSONObject: stored, options: [.sortedKeys])) ?? Data()
    }
}
