// RiverMindMedia: the app's native voice media (P8.2). libmediasoupclient on
// WebRTC M140, with every frame sealed and opened by the caller's SFrame
// (RFC 9605) before WebRTC packetizes it and after it depacketizes it. Plain
// Objective-C, so Swift imports it; the C++ stays in RiverMindMedia.mm.
//
// What it guarantees (D-15): every PeerConnection it makes requires frame
// encryption (CryptoOptions.sframe.require_frame_encryption), so WebRTC sends no
// audio frame that did not go through a sealer and plays none that did not go
// through an opener. A sealer that returns nil sends nothing; an opener that
// returns nil plays the frame as silence.
//
// Threading: libmediasoupclient is not thread-safe. Make every call on these
// objects from one serial queue that is not the main thread: a produce or the
// first consume blocks until its transport's delegate replies, and the delegate
// is called on that queue's thread. Sealers and openers are called on WebRTC's
// own media threads, many times a second, and must not block.

#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

extern NSErrorDomain const RMMediaErrorDomain;

typedef NS_ERROR_ENUM(RMMediaErrorDomain, RMMediaError) {
	RMMediaErrorFailed = 1,        // libmediasoupclient or WebRTC refused; the description says why
	RMMediaErrorUnsupported = 2,   // the router offers nothing this device can send or receive
	RMMediaErrorClosed = 3,        // the transport, producer or consumer is closed
};

typedef NS_ENUM(NSInteger, RMMediaDirection) {
	RMMediaDirectionSend = 0,
	RMMediaDirectionReceive = 1,
};

// Seals one encoded Opus frame for the wire; nil sends nothing.
@protocol RMFrameSealer <NSObject>
- (nullable NSData *)sealFrame:(NSData *)frame;
@end

// Opens one frame from the wire into an encoded Opus frame; nil drops it.
@protocol RMFrameOpener <NSObject>
- (nullable NSData *)openFrame:(NSData *)frame;
@end

@class RMMediaTransport;

// What a transport asks of the voice service. Each reply must be called once.
@protocol RMMediaTransportDelegate <NSObject>
// transport.connect with these DTLS parameters (JSON).
- (void)mediaTransport:(RMMediaTransport *)transport
	connectWithDTLSParameters:(NSString *)dtlsParameters
	reply:(void (^)(NSError *_Nullable error))reply;
// produce with these RTP parameters (JSON); the reply names the service's producer.
- (void)mediaTransport:(RMMediaTransport *)transport
	produceWithRTPParameters:(NSString *)rtpParameters
	reply:(void (^)(NSString *_Nullable producerId, NSError *_Nullable error))reply;
// new, connecting, connected, disconnected, failed or closed.
- (void)mediaTransport:(RMMediaTransport *)transport connectionStateChanged:(NSString *)state;
@end

@interface RMMediaProducer : NSObject
@property(nonatomic, readonly) NSString *producerId;
@property(nonatomic, readonly) BOOL paused;
@property(nonatomic, readonly) BOOL closed;
// The RTP parameters it sends with (JSON), for checks.
@property(nonatomic, readonly) NSString *rtpParameters;
// Frames the sealer sealed, and frames not sent because it returned nil.
@property(nonatomic, readonly) uint64_t sealedFrames;
@property(nonatomic, readonly) uint64_t refusedFrames;
- (void)pause;
- (void)resume;
- (void)close;
- (instancetype)init NS_UNAVAILABLE;
@end

@interface RMMediaConsumer : NSObject
@property(nonatomic, readonly) NSString *consumerId;
@property(nonatomic, readonly) NSString *producerId;
@property(nonatomic, readonly) BOOL paused;
@property(nonatomic, readonly) BOOL closed;
// Frames the opener opened, and frames it refused (played as silence).
@property(nonatomic, readonly) uint64_t openedFrames;
@property(nonatomic, readonly) uint64_t refusedFrames;
// The gain WebRTC applies to this person, 0 (silent) to 10; 1 as received.
- (void)setGain:(double)gain;
- (void)pause;
- (void)resume;
- (void)close;
- (instancetype)init NS_UNAVAILABLE;
@end

@interface RMMediaTransport : NSObject
@property(nonatomic, readonly) NSString *transportId;
@property(nonatomic, readonly) RMMediaDirection direction;
@property(nonatomic, readonly) NSString *connectionState;
@property(nonatomic, readonly) BOOL closed;

// Sends the microphone, Opus with these codec options (JSON, mediasoup-client's
// ProducerCodecOptions) and no more than maxBitrate bits a second. Blocks until
// the delegate has connected the transport (the first time) and the service has
// accepted the producer. Send transports only.
- (nullable RMMediaProducer *)produceMicrophoneWithCodecOptions:(nullable NSString *)codecOptions
	maxBitrate:(NSInteger)maxBitrate
	sealer:(id<RMFrameSealer>)sealer
	error:(NSError **)error;

// Receives a producer the service offered (`consume`'s answer: its consumer id,
// producer id and RTP parameters as JSON). Receive transports only.
- (nullable RMMediaConsumer *)consumeWithId:(NSString *)consumerId
	producerId:(NSString *)producerId
	rtpParameters:(NSString *)rtpParameters
	opener:(id<RMFrameOpener>)opener
	error:(NSError **)error;

// ICE again under the service's new parameters (transport.restart).
- (BOOL)restartICEWithParameters:(NSString *)iceParameters error:(NSError **)error;
- (void)close;
- (instancetype)init NS_UNAVAILABLE;
@end

@interface RMMediaDevice : NSObject
// libmediasoupclient's version, such as 3.5.0.
@property(class, nonatomic, readonly) NSString *libraryVersion;
@property(nonatomic, readonly) BOOL loaded;
@property(nonatomic, readonly) BOOL canProduceAudio;
// The device's receiving RTP capabilities (JSON), for `consume`; nil until loaded.
@property(nonatomic, readonly, nullable) NSString *recvRTPCapabilities;

// libmediasoupclient's own log (its warnings and errors, or with verbose its
// debug lines, SDP included), for a debug build's diagnostics; nil stops it.
// It names no key: frames are sealed outside libmediasoupclient.
+ (void)setLogHandler:(void (^_Nullable)(NSString *line))handler verbose:(BOOL)verbose;

// A device with its own PeerConnection factory and WebRTC's audio unit, which
// sets the phone's audio session to play and record for voice chat while it
// sends or plays.
- (instancetype)init;
// A device whose microphone is a steady tone at this pitch and whose speaker
// plays into nothing, measured by playoutLevel: for a debug build's checks
// only (the Simulator's microphone is silent), never a release build's.
- (instancetype)initWithTestToneHertz:(double)hertz;
// With a test tone: the RMS of what WebRTC played over the last second (full
// scale 1), and of the tone's own pitch in it. 0 on a phone's own audio.
@property(nonatomic, readonly) double playoutLevel;
@property(nonatomic, readonly) double playoutToneLevel;
// The router's RTP capabilities from the service's welcome (JSON).
- (BOOL)loadRouterRTPCapabilities:(NSString *)routerRTPCapabilities error:(NSError **)error;
// A transport from the service's transport.create answer (each part JSON).
- (nullable RMMediaTransport *)transportWithDirection:(RMMediaDirection)direction
	transportId:(NSString *)transportId
	iceParameters:(NSString *)iceParameters
	iceCandidates:(NSString *)iceCandidates
	dtlsParameters:(NSString *)dtlsParameters
	delegate:(id<RMMediaTransportDelegate>)delegate
	error:(NSError **)error;
@end

NS_ASSUME_NONNULL_END
