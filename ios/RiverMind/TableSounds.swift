import AVFoundation
import RiverMindKit

/// The table's synthesized sounds (P5D.13, P13.2): subtle cardroom cues drawn in code so
/// the app ships no external audio files. The settings' “Sounds” and volume slider control
/// them, and they play in the ambient category out of voice so the silent switch mutes them
/// and music elsewhere plays on; in voice they join the voice chat's audio.
///
/// The players are made off the main thread (`prepare`, when a table appears): an
/// `AVAudioPlayer`'s `prepareToPlay` waits for the audio engine, which held the main thread
/// for about 0.2 s at the first turn, and with the category the first second at a table
/// stalled for half a second and more (P6A.9). A cue asked for before its player is ready
/// is not played.
nonisolated final class TableSounds: @unchecked Sendable {
    enum Cue: Sendable {
        case deal, check, bet, fold, allIn, lowClock, turn, win, levelUp
    }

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
            Self.ambient()
            let made: [Cue: AVAudioPlayer] = [
                .deal: Self.percussivePlayer(duration: 0.055, baseHz: 920, noiseMix: 0.45, level: 0.16),
                .check: Self.player(notes: [(240.0, 0.045), (0.0, 0.03), (260.0, 0.045)], level: 0.18),
                .bet: Self.chipPlayer(level: 0.2),
                .fold: Self.sweepPlayer(startHz: 340, endHz: 170, duration: 0.09, level: 0.14),
                .allIn: Self.player(notes: [(440.0, 0.06), (659.26, 0.07), (880.0, 0.18)], level: 0.24),
                .lowClock: Self.player(notes: [(1046.5, 0.05)], level: 0.18),
                .turn: Self.player(notes: [(659.26, 0.09), (987.77, 0.16)], level: 0.22),
                .win: Self.player(notes: [(523.25, 0.08), (659.26, 0.08), (783.99, 0.2)], level: 0.22),
                .levelUp: Self.player(notes: [(587.33, 0.08), (739.99, 0.08), (880.0, 0.08), (1174.66, 0.22)], level: 0.22),
            ].compactMapValues { $0 }
            lock.withLock { players = made }
        }
    }

    @MainActor func play(_ cue: Cue, if on: Bool, volume: Double = 0.8) {
        guard on, volume > 0 else { return }
        guard let player = lock.withLock({ players[cue] }) else {
            prepare()
            return
        }
        player.volume = Float(min(1, max(0, volume)))
        player.currentTime = 0
        player.play()
    }

    /// The host app's audio category: ambient, which the silent switch mutes and which mixes
    /// cleanly with other apps' audio and with voice audio.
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
                if note.hz <= 0 {
                    samples.append(0)
                    continue
                }
                let t = Double(i) / rate
                let rise = min(1, t / 0.006)
                let fall = exp(-3.5 * t / note.seconds)
                let value = sin(2 * .pi * note.hz * t) * rise * fall * level
                samples.append(Int16(max(-1, min(1, value)) * Double(Int16.max)))
            }
        }
        return wavPlayer(samples: samples, rate: rate)
    }

    /// Short crisp card-snap cue blending a soft click tone with deterministic filtered noise.
    private static func percussivePlayer(duration: Double, baseHz: Double, noiseMix: Double, level: Double) -> AVAudioPlayer? {
        let rate = 44_100.0
        let count = Int(duration * rate)
        var samples: [Int16] = []
        samples.reserveCapacity(count)
        var state: UInt32 = 0x51a7_29c3
        var filtered = 0.0
        for i in 0..<count {
            let t = Double(i) / rate
            let rise = min(1, t / 0.002)
            let fall = exp(-10.0 * t / duration)
            state = state &* 1_664_525 &+ 1_013_904_223
            let white = Double(Int32(bitPattern: state)) / Double(Int32.max)
            filtered = 0.65 * filtered + 0.35 * white
            let tone = sin(2 * .pi * baseHz * t)
            let value = ((1 - noiseMix) * tone + noiseMix * filtered) * rise * fall * level
            samples.append(Int16(max(-1, min(1, value)) * Double(Int16.max)))
        }
        return wavPlayer(samples: samples, rate: rate)
    }

    /// Ceramic chip clink: two bright inharmonic partials with fast decay.
    private static func chipPlayer(level: Double) -> AVAudioPlayer? {
        let rate = 44_100.0
        let duration = 0.085
        let count = Int(duration * rate)
        var samples: [Int16] = []
        samples.reserveCapacity(count)
        for i in 0..<count {
            let t = Double(i) / rate
            let rise = min(1, t / 0.002)
            let fall = exp(-8.5 * t / duration)
            let s1 = sin(2 * .pi * 2420 * t) * 0.55
            let s2 = sin(2 * .pi * 3870 * t) * 0.35
            let s3 = sin(2 * .pi * 5180 * t) * 0.1
            let value = (s1 + s2 + s3) * rise * fall * level
            samples.append(Int16(max(-1, min(1, value)) * Double(Int16.max)))
        }
        return wavPlayer(samples: samples, rate: rate)
    }

    /// Soft downward sweep for folding cards.
    private static func sweepPlayer(startHz: Double, endHz: Double, duration: Double, level: Double) -> AVAudioPlayer? {
        let rate = 44_100.0
        let count = Int(duration * rate)
        var samples: [Int16] = []
        samples.reserveCapacity(count)
        var phase = 0.0
        for i in 0..<count {
            let t = Double(i) / rate
            let progress = t / duration
            let hz = startHz + (endHz - startHz) * progress
            phase += 2 * .pi * hz / rate
            let rise = min(1, t / 0.005)
            let fall = exp(-4.5 * progress)
            let value = sin(phase) * rise * fall * level
            samples.append(Int16(max(-1, min(1, value)) * Double(Int16.max)))
        }
        return wavPlayer(samples: samples, rate: rate)
    }

    private static func wavPlayer(samples: [Int16], rate: Double) -> AVAudioPlayer? {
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
