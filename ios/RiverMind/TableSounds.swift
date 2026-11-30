import AVFoundation
import RiverMindKit

/// The table's sounds (P5D.13): a soft chime when the guest's turn comes and a brighter one
/// when they win a pot. They are drawn in code, a few sine notes with a short fade, so the
/// app ships no recording of anyone's. The settings' “Sounds” is their mute, and they play
/// in the ambient category out of voice, so the silent switch mutes them and music
/// elsewhere plays on; in voice they join the voice chat's audio.
///
/// The players are made off the main thread (`prepare`, when a table appears): an
/// `AVAudioPlayer`'s `prepareToPlay` waits for the audio engine, which held the main thread
/// for about 0.2 s at the first turn, and with the category the first second at a table
/// stalled for half a second and more (P6A.9). A cue asked for before its player is ready
/// is not played.
nonisolated final class TableSounds: @unchecked Sendable {
    enum Cue: Sendable { case turn, win }

    static let shared = TableSounds()

    /// Guards `players` and `preparing`, which the main thread reads and the preparing
    /// task writes.
    private let lock = NSLock()
    private var players: [Cue: AVAudioPlayer] = [:]
    private var preparing = false

    private init() {}

    /// Makes the players in the background, once; the table calls it when it appears.
    func prepare() {
        let start = lock.withLock {
            defer { preparing = true }
            return !preparing
        }
        guard start else { return }
        Task.detached(priority: .utility) { [self] in
            // Voice may have taken the session meanwhile: it gives it back as ambient itself.
            if AVAudioSession.sharedInstance().category != .playAndRecord { Self.ambient() }
            let made: [Cue: AVAudioPlayer] = [
                .turn: Self.player(notes: [(659.26, 0.09), (987.77, 0.16)], level: 0.22),
                .win: Self.player(notes: [(523.25, 0.08), (659.26, 0.08), (783.99, 0.2)], level: 0.2),
            ].compactMapValues { $0 }
            lock.withLock { players = made }
        }
    }

    @MainActor func play(_ cue: Cue, if on: Bool) {
        guard on else { return }
        guard let player = lock.withLock({ players[cue] }) else {
            prepare()
            return
        }
        player.currentTime = 0
        player.play()
    }

    /// The category out of voice: ambient, which the silent switch mutes and which mixes
    /// with other apps' audio. `VoiceAudio` takes the session for voice and gives it back.
    static func ambient() {
        try? AVAudioSession.sharedInstance().setCategory(.ambient, mode: .default)
    }

    /// One cue as a 16-bit mono WAV in memory: each note a sine with a 6 ms rise and an
    /// exponential fall, so nothing clicks.
    private static func player(notes: [(hz: Double, seconds: Double)], level: Double) -> AVAudioPlayer? {
        let rate = 44_100.0
        var samples: [Int16] = []
        for note in notes {
            let count = Int(note.seconds * rate)
            for i in 0..<count {
                let t = Double(i) / rate
                let rise = min(1, t / 0.006)
                let fall = exp(-3.5 * t / note.seconds)
                let value = sin(2 * .pi * note.hz * t) * rise * fall * level
                samples.append(Int16(max(-1, min(1, value)) * Double(Int16.max)))
            }
        }
        var data = Data()
        func append<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        let bytes = samples.count * 2
        data.append(contentsOf: Array("RIFF".utf8))
        append(UInt32(36 + bytes))
        data.append(contentsOf: Array("WAVEfmt ".utf8))
        append(UInt32(16))  // the format chunk's size
        append(UInt16(1))  // PCM
        append(UInt16(1))  // one channel
        append(UInt32(rate))
        append(UInt32(rate * 2))  // bytes a second
        append(UInt16(2))  // bytes a frame
        append(UInt16(16))  // bits a sample
        data.append(contentsOf: Array("data".utf8))
        append(UInt32(bytes))
        for sample in samples { append(sample) }
        let player = try? AVAudioPlayer(data: data, fileTypeHint: AVFileType.wav.rawValue)
        player?.prepareToPlay()
        return player
    }
}

#if DEBUG
    import QuartzCore

    /// `RIVERMIND_FRAME_TIMING=1`: counts the table's frames on the display link and how
    /// many came late (more than half a frame past their time), printing a line every five
    /// seconds (P5D.13's frame-rate measurement; Instruments' hitch template does not run
    /// in the Simulator). Each frame more than 100 ms late in the first three seconds at a
    /// table gets a line of its own, with when it came (P6A.9). Debug builds only.
    @MainActor final class FrameMeter: NSObject {
        static let shared = FrameMeter()
        private var link: CADisplayLink?
        private var last: CFTimeInterval = 0
        private var frames = 0
        private var late = 0
        private var worst: CFTimeInterval = 0
        private var since: CFTimeInterval = 0
        /// When the table appeared, for the first seconds' late frames.
        private var appeared: CFTimeInterval = 0

        /// The table appeared: the next three seconds' late frames are each printed.
        func tableAppeared() {
            start()
            guard link != nil else { return }
            appeared = CACurrentMediaTime()
            print("TABLE-APPEARED")
        }

        func start() {
            guard link == nil, ProcessInfo.processInfo.environment["RIVERMIND_FRAME_TIMING"] == "1" else { return }
            let link = CADisplayLink(target: self, selector: #selector(tick))
            link.add(to: .main, forMode: .common)
            self.link = link
        }

        @objc private func tick(_ link: CADisplayLink) {
            let now = link.timestamp
            let interval = link.targetTimestamp - link.timestamp
            if last > 0 {
                let gap = now - last
                frames += 1
                if gap > interval * 1.5 { late += 1 }
                worst = max(worst, gap)
                let after = now - appeared
                if appeared > 0, after < 3, gap - interval > 0.1 {
                    print("LATE-FRAME \(Int((gap - interval) * 1000)) ms late, \(Int((last - appeared) * 1000)) ms after the table appeared")
                }
            } else {
                since = now
            }
            last = now
            if now - since >= 5 {
                print("FRAMES \(frames) in \(Int((now - since) * 1000)) ms, late \(late), worst \(Int(worst * 1000)) ms")
                (frames, late, worst, since) = (0, 0, 0, now)
            }
        }
    }
#endif
