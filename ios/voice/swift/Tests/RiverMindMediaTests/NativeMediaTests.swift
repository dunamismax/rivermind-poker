// The native media path end to end (P8.2), in the Simulator, against a real
// mediasoup Router (web/voice/check/native-media-server.ts, which ../test.sh
// starts): the device loads the voice service's codecs, sends the microphone
// with every frame sealed by RiverMindKit's SFrame, receives its own producer
// back through the Router and opens each frame again. The server's keyless
// listener opens every packet it forwarded with the site's sframe.ts: what the
// app seals a browser opens, and nothing arrives unsealed.

import CryptoKit
import Foundation
import RiverMindKit
import RiverMindMedia
import Synchronization
import Testing

/// The check server's key (CHECK_BASE_KEY, CHECK_SENDER, CHECK_EPOCH).
let checkKey = SFrame.frameKey(
    baseKey: SymmetricKey(data: Data((0..<16).map(UInt8.init))), kid: SFrame.kid(sender: 3, epoch: 1))

/// The test tone each device records in place of the Simulator's silent
/// microphone, and whose pitch is measured in what it plays back.
let toneHertz = 733.0

let server = URL(
    string: ProcessInfo.processInfo.environment["RIVERMIND_NATIVE_MEDIA_SERVER"] ?? "http://127.0.0.1:4398")!

struct CheckError: Error, CustomStringConvertible {
    let description: String
}

func call(_ method: String, _ path: String, _ body: [String: Any] = [:]) async throws -> Any {
    var request = URLRequest(url: server.appending(path: path))
    request.httpMethod = method
    if method == "POST" {
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        request.setValue("application/json", forHTTPHeaderField: "content-type")
    }
    let (data, response) = try await URLSession.shared.data(for: request)
    let answer = try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
        throw CheckError(description: "\(path): \(answer)")
    }
    return answer
}

/// An answer as the server wrote it.
func raw(_ path: String) async throws -> String {
    let (data, _) = try await URLSession.shared.data(from: server.appending(path: path))
    return String(decoding: data, as: UTF8.self)
}

func json(_ value: Any) throws -> String {
    String(decoding: try JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed]), as: UTF8.self)
}

func object(_ text: String) throws -> Any {
    try JSONSerialization.jsonObject(with: Data(text.utf8), options: [.fragmentsAllowed])
}

/// The voice service's side of a transport, as the check server plays it.
final class CheckSignalling: NSObject, RMMediaTransportDelegate, @unchecked Sendable {
    let states = Mutex<[String]>([])

    func mediaTransport(
        _ transport: RMMediaTransport, connectWithDTLSParameters dtlsParameters: String,
        reply: @escaping (Error?) -> Void
    ) {
        let id = transport.transportId
        let reply = MediaReply(reply)
        Task {
            do {
                _ = try await call("POST", "connect", ["transport": id, "dtlsParameters": try object(dtlsParameters)])
                reply.value(nil)
            } catch {
                reply.value(error)
            }
        }
    }

    func mediaTransport(
        _ transport: RMMediaTransport, produceWithRTPParameters rtpParameters: String,
        reply: @escaping (String?, Error?) -> Void
    ) {
        let id = transport.transportId
        let reply = MediaReply(reply)
        Task {
            do {
                let answer = try await call(
                    "POST", "produce", ["transport": id, "rtpParameters": try object(rtpParameters)])
                reply.value((answer as? [String: Any])?["producer"] as? String, nil)
            } catch {
                reply.value(nil, error)
            }
        }
    }

    func mediaTransport(_ transport: RMMediaTransport, connectionStateChanged state: String) {
        states.withLock { $0.append(state) }
    }
}

struct MediaReply<Reply>: @unchecked Sendable {
    let value: Reply
    init(_ value: Reply) { self.value = value }
}

func transport(
    _ device: MediaHandle<RMMediaDevice>, _ direction: RMMediaDirection, _ queue: MediaQueue,
    _ signalling: CheckSignalling
) async throws -> MediaHandle<RMMediaTransport> {
    let made = try #require(
        try await call("POST", "transport", ["direction": direction == .send ? "send" : "recv"]) as? [String: Any])
    let id = try #require(made["id"] as? String)
    let ice = try json(made["iceParameters"]!)
    let candidates = try json(made["iceCandidates"]!)
    let dtls = try json(made["dtlsParameters"]!)
    return try await queue.run {
        MediaHandle(
            try device.value.transport(
                with: direction, transportId: id, iceParameters: ice, iceCandidates: candidates,
                dtlsParameters: dtls, delegate: signalling))
    }
}

@Suite(.serialized)
struct NativeMediaTests {
    @Test func libraryIsTheOnePinned() {
        #expect(RMMediaDevice.libraryVersion == "3.5.0")
    }

    @Test func loadsTheServiceCodecs() async throws {
        let queue = MediaQueue()
        let capabilities = try await raw("router")
        let device = try await queue.run { MediaHandle(RMMediaDevice(testToneHertz: toneHertz)) }
        try await queue.run { try device.value.loadRouterRTPCapabilities(capabilities) }
        let (loaded, canProduce, receiving) = try await queue.run {
            (device.value.loaded, device.value.canProduceAudio, device.value.recvRTPCapabilities ?? "")
        }
        #expect(loaded)
        #expect(canProduce)
        #expect(receiving.contains("audio/opus"))
        #expect(!receiving.contains("ssrc-audio-level"))
    }

    @Test func sealsEveryFrameItSendsAndOpensEveryFrameItHears() async throws {
        let queue = MediaQueue()
        let signalling = CheckSignalling()
        let capabilities = try await raw("router")
        let device = try await queue.run { MediaHandle(RMMediaDevice(testToneHertz: toneHertz)) }
        try await queue.run { try device.value.loadRouterRTPCapabilities(capabilities) }
        let send = try await transport(device, .send, queue, signalling)
        let recv = try await transport(device, .receive, queue, signalling)

        let counter = Mutex<UInt64>(0)
        let sealer = FrameSealer { frame in
            let ctr = counter.withLock { value in
                defer { value += 1 }
                return value
            }
            return (try? SFrame.seal(checkKey, ctr: ctr, Array(frame))).map { Data($0) }
        }
        let opener = FrameOpener { wire in
            guard let header = SFrame.decodeHeader(wire), header.kid == checkKey.kid else { return nil }
            return (try? SFrame.open(checkKey, header: header, Array(wire))).map { Data($0) }
        }
        // DTX off, so the Simulator's silent microphone still sends every 20 ms.
        let options = try json([
            "opusStereo": false, "opusFec": true, "opusDtx": false, "opusMaxAverageBitrate": 64000,
            "opusPtime": 20,
        ])
        let producer = try await queue.run {
            MediaHandle(
                // Without WebRTC's noise suppression, which takes this steady tone for noise.
                try send.value.produceMicrophone(withCodecOptions: options, maxBitrate: 64000, noiseSuppression: false, sealer: sealer))
        }
        let (producerId, sent) = try await queue.run { (producer.value.producerId, producer.value.rtpParameters) }
        #expect(sent.contains("audio/opus"))
        #expect(!sent.contains("ssrc-audio-level"))

        let receiving = try await queue.run { device.value.recvRTPCapabilities ?? "" }
        let offer = try #require(
            try await call(
                "POST", "consume",
                ["transport": recv.value.transportId, "producer": producerId, "rtpCapabilities": try object(receiving)])
                as? [String: Any])
        let consumerId = try #require(offer["consumer"] as? String)
        let rtp = try json(offer["rtpParameters"]!)
        let consumer = try await queue.run {
            MediaHandle(
                try recv.value.consume(withId: consumerId, producerId: producerId, rtpParameters: rtp, opener: opener))
        }
        _ = try await call("POST", "resume", ["consumer": consumerId])

        // Five seconds of 20 ms frames is 250 each way.
        try await Task.sleep(for: .seconds(5))
        let (sealed, refusedToSeal, opened, refusedToOpen) = try await queue.run {
            (
                producer.value.sealedFrames, producer.value.refusedFrames, consumer.value.openedFrames,
                consumer.value.refusedFrames
            )
        }
        let (level, toneLevel) = try await queue.run { (device.value.playoutLevel, device.value.playoutToneLevel) }
        let taps = try #require(try await call("GET", "tap") as? [[String: Any]])
        let tap = try #require(taps.first { $0["producer"] as? String == producerId })
        let states = signalling.states.withLock { $0 }
        print(
            "native media: sealed \(sealed) (refused \(refusedToSeal)), opened \(opened) (refused \(refusedToOpen)),",
            "played \(level) RMS, \(toneLevel) of it the tone, listener \(tap), states \(states)")

        #expect(sealed > 100)
        #expect(refusedToSeal == 0)
        #expect(opened > 100)
        #expect(refusedToOpen == 0)
        // What the Router forwarded, opened by the site's sframe.ts.
        #expect((tap["packets"] as? Int ?? 0) > 100)
        #expect((tap["opened"] as? Int ?? 0) > 100)
        #expect(tap["failed"] as? Int == 0)
        #expect(tap["unsealed"] as? Int == 0)
        #expect(states.contains("connected"))
        // What came back was decoded and played: the tone (0.3 of full scale,
        // 0.21 RMS), through Opus, sealing and opening, and back.
        #expect(toneLevel > 0.1)
        #expect(toneLevel > 0.8 * level)

        // WebRTC's statistics parse: the inbound stream's energy, the transport's pair.
        let (consumerStats, transportStats) = try await queue.run { (consumer.value.stats, recv.value.stats) }
        let inbound = try #require((try object(consumerStats) as? [[String: Any]])?.first { $0["type"] as? String == "inbound-rtp" })
        #expect((inbound["totalAudioEnergy"] as? Double ?? 0) > 0)
        #expect((try object(transportStats) as? [[String: Any]])?.contains { $0["type"] as? String == "candidate-pair" } == true)

        // A live bitrate change, then the microphone given up (listening only): no frame is
        // sealed while it is off, and frames come again when it is back.
        try await queue.run { try producer.value.setMaxBitrate(32000) }
        try await queue.run {
            try producer.value.setInputOn(false, noiseSuppression: false)
            device.value.setMicrophoneAllowed(false)
        }
        try await Task.sleep(for: .seconds(1))
        let off = try await queue.run { producer.value.sealedFrames }
        try await Task.sleep(for: .seconds(2))
        let stillOff = try await queue.run { producer.value.sealedFrames }
        try await queue.run {
            device.value.setMicrophoneAllowed(true)
            try producer.value.setInputOn(true, noiseSuppression: false)
        }
        try await Task.sleep(for: .seconds(2))
        let back = try await queue.run { producer.value.sealedFrames }
        print("native media: sealed \(off) with the microphone off, \(stillOff) two seconds later, \(back) once it was back")
        #expect(stillOff - off < 5)
        #expect(back - stillOff > 50)

        try await queue.run {
            consumer.value.close()
            producer.value.close()
            send.value.close()
            recv.value.close()
        }
    }

    /// D-15: with no frame sealed, nothing reaches the wire, not even unsealed.
    @Test func sendsNothingItCannotSeal() async throws {
        let queue = MediaQueue()
        let signalling = CheckSignalling()
        let capabilities = try await raw("router")
        let device = try await queue.run { MediaHandle(RMMediaDevice(testToneHertz: toneHertz)) }
        try await queue.run { try device.value.loadRouterRTPCapabilities(capabilities) }
        let send = try await transport(device, .send, queue, signalling)
        let options = try json(["opusDtx": false, "opusPtime": 20])
        let refusing = FrameSealer { _ in nil }
        let producer = try await queue.run {
            MediaHandle(
                try send.value.produceMicrophone(withCodecOptions: options, maxBitrate: 64000, noiseSuppression: true, sealer: refusing))
        }
        let producerId = try await queue.run { producer.value.producerId }
        try await Task.sleep(for: .seconds(3))
        let (sealed, refused) = try await queue.run { (producer.value.sealedFrames, producer.value.refusedFrames) }
        let taps = try #require(try await call("GET", "tap") as? [[String: Any]])
        let tap = try #require(taps.first { $0["producer"] as? String == producerId })
        #expect(sealed == 0)
        #expect(refused > 50)
        #expect(tap["packets"] as? Int == 0)
        #expect(signalling.states.withLock { $0 }.contains("connected"))
        try await queue.run {
            producer.value.close()
            send.value.close()
        }
    }

    /// P16.3: stereo playout on RMPhoneAudioDevice pans a consumer left, right and centre.
    @Test func stereoPlayoutPansConsumerLeftAndRight() async throws {
        let queue = MediaQueue()
        let signalling = CheckSignalling()
        let capabilities = try await raw("router")
        let device = try await queue.run { MediaHandle(RMMediaDevice(phoneSpeakerAndToneHertz: toneHertz)) }
        try await queue.run { try device.value.loadRouterRTPCapabilities(capabilities) }
        let send = try await transport(device, .send, queue, signalling)
        let recv = try await transport(device, .receive, queue, signalling)

        let counter = Mutex<UInt64>(0)
        let sealer = FrameSealer { frame in
            let ctr = counter.withLock { value in
                defer { value += 1 }
                return value
            }
            return (try? SFrame.seal(checkKey, ctr: ctr, Array(frame))).map { Data($0) }
        }
        let opener = FrameOpener { wire in
            guard let header = SFrame.decodeHeader(wire), header.kid == checkKey.kid else { return nil }
            return (try? SFrame.open(checkKey, header: header, Array(wire))).map { Data($0) }
        }
        let options = try json([
            "opusStereo": false, "opusFec": true, "opusDtx": false, "opusMaxAverageBitrate": 64000,
            "opusPtime": 20,
        ])
        let producer = try await queue.run {
            MediaHandle(
                try send.value.produceMicrophone(withCodecOptions: options, maxBitrate: 64000, noiseSuppression: false, sealer: sealer))
        }
        let producerId = try await queue.run { producer.value.producerId }
        let receiving = try await queue.run { device.value.recvRTPCapabilities ?? "" }
        let offer = try #require(
            try await call(
                "POST", "consume",
                ["transport": recv.value.transportId, "producer": producerId, "rtpCapabilities": try object(receiving)])
                as? [String: Any])
        let consumerId = try #require(offer["consumer"] as? String)
        let rtp = try json(offer["rtpParameters"]!)
        let consumer = try await queue.run {
            MediaHandle(
                try recv.value.consume(withId: consumerId, producerId: producerId, rtpParameters: rtp, opener: opener))
        }
        _ = try await call("POST", "resume", ["consumer": consumerId])

        // Pan hard left (-0.7): left channel must clearly dominate right.
        try await queue.run { consumer.value.setPan(-0.7) }
        try await Task.sleep(for: .seconds(3))
        let (leftL, leftR) = try await queue.run { (device.value.playoutLeftLevel, device.value.playoutRightLevel) }
        print("native media: pan -0.7 left \(leftL) right \(leftR)")
        #expect(leftL > 0.05)
        #expect(leftL > leftR * 2.0)

        // Pan hard right (+0.7): right channel must clearly dominate left.
        try await queue.run { consumer.value.setPan(0.7) }
        try await Task.sleep(for: .seconds(3))
        let (rightL, rightR) = try await queue.run { (device.value.playoutLeftLevel, device.value.playoutRightLevel) }
        print("native media: pan +0.7 left \(rightL) right \(rightR)")
        #expect(rightR > 0.05)
        #expect(rightR > rightL * 2.0)

        // Center (0.0): left and right balanced.
        try await queue.run { consumer.value.setPan(0.0) }
        try await Task.sleep(for: .seconds(3))
        let (midL, midR) = try await queue.run { (device.value.playoutLeftLevel, device.value.playoutRightLevel) }
        print("native media: pan 0.0 left \(midL) right \(midR)")
        #expect(midL > 0.03)
        #expect(abs(midL - midR) < max(midL, midR) * 0.25)

        try await queue.run {
            device.value.stopAudio()
            consumer.value.close()
            producer.value.close()
            send.value.close()
            recv.value.close()
        }
    }
}

