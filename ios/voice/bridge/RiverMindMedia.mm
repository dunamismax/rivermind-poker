// RiverMindMedia (P8.2): libmediasoupclient on WebRTC M140 with SFrame hooks.
// See include/RiverMindMedia.h for what it promises and how to call it.

#import "RiverMindMedia.h"
#import "RMPhoneAudioDevice.h"
#import "RMToneAudioDevice.h"

#include <atomic>
#include <exception>
#include <future>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <vector>

#include "Consumer.hpp"
#include "Device.hpp"
#include "Logger.hpp"
#include "Producer.hpp"
#include "Transport.hpp"
#include "mediasoupclient.hpp"

#include "api/audio_options.h"
#include "api/crypto/crypto_options.h"
#include "api/crypto/frame_decryptor_interface.h"
#include "api/crypto/frame_encryptor_interface.h"
#include "api/make_ref_counted.h"
#include "api/media_stream_interface.h"
#include "api/rtp_parameters.h"
#include "api/rtp_receiver_interface.h"
#include "api/rtp_sender_interface.h"

#import "peerconnection/RTCAudioSource.h"
#import "peerconnection/RTCAudioTrack.h"
#import "peerconnection/RTCMediaStreamTrack+Private.h"
#import "peerconnection/RTCPeerConnectionFactory+Private.h"
#import "peerconnection/RTCPeerConnectionFactory.h"
#import "components/video_codec/RTCDefaultVideoDecoderFactory.h"
#import "components/video_codec/RTCDefaultVideoEncoderFactory.h"

NSErrorDomain const RMMediaErrorDomain = @"com.rivermindpoker.media";

namespace {

// The largest an SFrame header (RFC 9605 §4.3: one byte, then a key id and a
// counter of up to eight bytes each) and its 16-byte tag can add to a frame.
constexpr size_t kSealOverhead = 1 + 8 + 8 + 16;

NSError *MakeError(RMMediaError code, NSString *what) {
	return [NSError errorWithDomain:RMMediaErrorDomain
		code:code
		userInfo:@{NSLocalizedDescriptionKey: what}];
}

NSString *ToString(const std::string &value) {
	return [[NSString alloc] initWithBytes:value.data() length:value.size() encoding:NSUTF8StringEncoding] ?: @"";
}

std::string FromString(NSString *value) {
	return std::string(value.UTF8String ?: "");
}

nlohmann::json ParseJSON(NSString *value) {
	return nlohmann::json::parse(FromString(value));
}

// Runs body, turning any C++ exception into an NSError.
template <typename Body>
BOOL Attempt(NSError **error, Body &&body) {
	try {
		body();
		return YES;
	} catch (const std::exception &failure) {
		if (error) *error = MakeError(RMMediaErrorFailed, ToString(failure.what()));
	} catch (...) {
		if (error) *error = MakeError(RMMediaErrorFailed, @"unknown failure");
	}
	return NO;
}

// WebRTC's statistics as JSON, or an empty list if it has none to give.
template <typename Body>
NSString *StatsOf(Body &&body) {
	try {
		return ToString(body().dump());
	} catch (...) {
		return @"[]";
	}
}

// A microphone track, with or without WebRTC's own noise suppression on top of
// the phone's voice processing.
webrtc::scoped_refptr<webrtc::AudioTrackInterface> MakeTrack(
	webrtc::PeerConnectionFactoryInterface *factory, BOOL noiseSuppression) {
	webrtc::AudioOptions options;
	options.noise_suppression = static_cast<bool>(noiseSuppression);
	auto source = factory->CreateAudioSource(options);
	return factory->CreateAudioTrack(FromString([NSUUID UUID].UUIDString), source.get());
}

// Seals each encoded frame through the caller's sealer before WebRTC
// packetizes it. A refusal (nil, or a frame too long) sends nothing.
class Encryptor : public webrtc::FrameEncryptorInterface {
public:
	explicit Encryptor(id<RMFrameSealer> sealer) : sealer_(sealer) {}

	int Encrypt(webrtc::MediaType, uint32_t, webrtc::ArrayView<const uint8_t>,
		webrtc::ArrayView<const uint8_t> frame, webrtc::ArrayView<uint8_t> sealed,
		size_t *written) override {
		@autoreleasepool {
			*written = 0;
			NSData *plain = [NSData dataWithBytes:frame.data() length:frame.size()];
			NSData *result = [sealer_ sealFrame:plain];
			if (result == nil || result.length > sealed.size() || result.length == 0) {
				refused.fetch_add(1, std::memory_order_relaxed);
				return 1;
			}
			memcpy(sealed.data(), result.bytes, result.length);
			*written = result.length;
			count.fetch_add(1, std::memory_order_relaxed);
			return 0;
		}
	}

	size_t GetMaxCiphertextByteSize(webrtc::MediaType, size_t frameSize) override {
		return frameSize + kSealOverhead;
	}

	std::atomic<uint64_t> count{0};
	std::atomic<uint64_t> refused{0};

private:
	id<RMFrameSealer> sealer_;
};

// Opens each frame from the wire through the caller's opener before WebRTC
// decodes it. A refusal is played as silence: nothing unopened reaches the decoder.
class Decryptor : public webrtc::FrameDecryptorInterface {
public:
	explicit Decryptor(id<RMFrameOpener> opener) : opener_(opener) {}

	Result Decrypt(webrtc::MediaType, const std::vector<uint32_t> &, webrtc::ArrayView<const uint8_t>,
		webrtc::ArrayView<const uint8_t> sealed, webrtc::ArrayView<uint8_t> frame) override {
		@autoreleasepool {
			NSData *wire = [NSData dataWithBytes:sealed.data() length:sealed.size()];
			NSData *result = [opener_ openFrame:wire];
			if (result == nil || result.length > frame.size()) {
				refused.fetch_add(1, std::memory_order_relaxed);
				return Result(Status::kFailedToDecrypt, 0);
			}
			memcpy(frame.data(), result.bytes, result.length);
			count.fetch_add(1, std::memory_order_relaxed);
			return Result(Status::kOk, result.length);
		}
	}

	size_t GetMaxPlaintextByteSize(webrtc::MediaType, size_t sealedSize) override {
		return sealedSize;
	}

	std::atomic<uint64_t> count{0};
	std::atomic<uint64_t> refused{0};

private:
	id<RMFrameOpener> opener_;
};

// Captures each remote consumer's decoded PCM frames before WebRTC's mono mixer
// so RMPhoneAudioDevice can mix them in stereo with per-seat equal-power panning.
class SpatialSink final : public webrtc::AudioTrackSinkInterface {
public:
	explicit SpatialSink(RMSpatialChannel *channel) : channel_(channel) {}

	void OnData(const void *audioData, int bitsPerSample, int sampleRate,
		size_t numberOfChannels, size_t numberOfFrames) override {
		if (bitsPerSample != 16 || !audioData || numberOfFrames == 0) return;
		[channel_ pushInt16Samples:static_cast<const int16_t *>(audioData)
			frames:numberOfFrames
			channels:numberOfChannels
			sampleRate:sampleRate];
	}

private:
	RMSpatialChannel *channel_;
};

// A reply block that settles a promise once, however often it is called.
template <typename Value>
struct Pending {
	std::promise<Value> promise;
	std::once_flag once;
};

} // namespace

@interface RMMediaTransport ()
- (std::future<void>)connectWith:(const nlohmann::json &)dtlsParameters;
- (std::future<std::string>)produceWith:(const nlohmann::json &)rtpParameters;
- (void)stateChanged:(const std::string &)state;
@end

namespace {

class SendListener final : public mediasoupclient::SendTransport::Listener {
public:
	__weak RMMediaTransport *owner = nil;

	std::future<void> OnConnect(mediasoupclient::Transport *, const nlohmann::json &dtls) override {
		RMMediaTransport *strong = owner;
		if (strong == nil) return Refuse<void>();
		return [strong connectWith:dtls];
	}

	void OnConnectionStateChange(mediasoupclient::Transport *, const std::string &state) override {
		[owner stateChanged:state];
	}

	std::future<std::string> OnProduce(mediasoupclient::SendTransport *, const std::string &,
		nlohmann::json rtpParameters, const nlohmann::json &) override {
		RMMediaTransport *strong = owner;
		if (strong == nil) return Refuse<std::string>();
		return [strong produceWith:rtpParameters];
	}

	std::future<std::string> OnProduceData(mediasoupclient::SendTransport *, const nlohmann::json &,
		const std::string &, const std::string &, const nlohmann::json &) override {
		return Refuse<std::string>();
	}

	template <typename Value>
	static std::future<Value> Refuse() {
		std::promise<Value> refused;
		refused.set_exception(std::make_exception_ptr(std::runtime_error("transport is gone")));
		return refused.get_future();
	}
};

class RecvListener final : public mediasoupclient::RecvTransport::Listener {
public:
	__weak RMMediaTransport *owner = nil;

	std::future<void> OnConnect(mediasoupclient::Transport *, const nlohmann::json &dtls) override {
		RMMediaTransport *strong = owner;
		if (strong == nil) return SendListener::Refuse<void>();
		return [strong connectWith:dtls];
	}

	void OnConnectionStateChange(mediasoupclient::Transport *, const std::string &state) override {
		[owner stateChanged:state];
	}
};

class ProducerListener final : public mediasoupclient::Producer::Listener {
public:
	void OnTransportClose(mediasoupclient::Producer *) override {}
};

class ConsumerListener final : public mediasoupclient::Consumer::Listener {
public:
	void OnTransportClose(mediasoupclient::Consumer *) override {}
};

class LogForwarder final : public mediasoupclient::Logger::LogHandlerInterface {
public:
	void OnLog(mediasoupclient::Logger::LogLevel, char *payload, size_t length) override {
		void (^handler)(NSString *);
		{
			std::lock_guard<std::mutex> lock(mutex);
			handler = block;
		}
		if (handler) handler([[NSString alloc] initWithBytes:payload length:length encoding:NSUTF8StringEncoding] ?: @"");
	}

	std::mutex mutex;
	void (^block)(NSString *) = nil;
};

LogForwarder &Forwarder() {
	static LogForwarder *forwarder = new LogForwarder();
	return *forwarder;
}

} // namespace

#pragma mark - Device

@interface RMMediaDevice () {
@public
	std::unique_ptr<mediasoupclient::Device> _device;
	std::unique_ptr<mediasoupclient::PeerConnection::Options> _options;
}
@property(nonatomic, strong) RTCPeerConnectionFactory *factory;
@property(nonatomic, strong, nullable) RMToneAudioDevice *tone;
@property(nonatomic, strong, nullable) RMPhoneAudioDevice *phone;
- (instancetype)initWithAudioDevice:(id<RTCAudioDevice>)audio;
@end

@interface RMMediaTransport () {
	RMMediaDevice *_owningDevice;
	std::unique_ptr<SendListener> _sendListener;
	std::unique_ptr<RecvListener> _recvListener;
	mediasoupclient::SendTransport *_send;
	mediasoupclient::RecvTransport *_recv;
}
@property(nonatomic, weak) id<RMMediaTransportDelegate> delegate;
- (instancetype)initWithDevice:(RMMediaDevice *)device
	direction:(RMMediaDirection)direction
	delegate:(id<RMMediaTransportDelegate>)delegate;
- (void)attachTo:(RMMediaDevice *)device
	transportId:(const std::string &)transportId
	ice:(const nlohmann::json &)ice
	candidates:(const nlohmann::json &)candidates
	dtls:(const nlohmann::json &)dtls;
- (RTCPeerConnectionFactory *)factory;
- (nullable RMPhoneAudioDevice *)phone;
@end

@implementation RMMediaDevice

+ (void)setLogHandler:(void (^)(NSString *))handler verbose:(BOOL)verbose {
	{
		std::lock_guard<std::mutex> lock(Forwarder().mutex);
		Forwarder().block = [handler copy];
	}
	mediasoupclient::Logger::SetHandler(&Forwarder());
	mediasoupclient::Logger::SetLogLevel(handler == nil ? mediasoupclient::Logger::LogLevel::LOG_NONE
		: verbose ? mediasoupclient::Logger::LogLevel::LOG_DEBUG
		: mediasoupclient::Logger::LogLevel::LOG_WARN);
}

+ (NSString *)libraryVersion {
	return ToString(mediasoupclient::Version());
}

- (instancetype)init {
	return [self initWithAudioDevice:[[RMPhoneAudioDevice alloc] initWithToneHertz:0]];
}

- (instancetype)initWithPhoneSpeakerAndToneHertz:(double)hertz {
	return [self initWithAudioDevice:[[RMPhoneAudioDevice alloc] initWithToneHertz:hertz]];
}

- (instancetype)initWithTestToneHertz:(double)hertz {
	return [self initWithAudioDevice:[[RMToneAudioDevice alloc] initWithHertz:hertz]];
}

- (double)playoutLevel {
	return _tone ? _tone.playoutRMS : _phone.playoutRMS;
}

- (double)playoutLeftLevel {
	return _phone ? _phone.playoutLeftRMS : (_tone ? _tone.playoutRMS : 0);
}

- (double)playoutRightLevel {
	return _phone ? _phone.playoutRightRMS : (_tone ? _tone.playoutRMS : 0);
}

- (double)playoutToneLevel {
	return _tone ? _tone.playoutToneRMS : _phone.playoutToneRMS;
}

- (double)inputLevel {
	return _phone.inputLevel;
}

- (BOOL)audioInterrupted {
	return _phone.interrupted;
}

- (void)setAudioEventHandler:(void (^)(NSString *))handler {
	_phone.onEvent = handler;
}

- (void)setMicrophoneAllowed:(BOOL)allowed {
	_phone.microphoneAllowed = allowed;
	_tone.microphoneAllowed = allowed;
}

- (void)resumeAudio {
	[_phone resume];
}

- (void)stopAudio {
	[_phone stop];
}

- (instancetype)initWithAudioDevice:(id<RTCAudioDevice>)audio {
	self = [super init];
	if (self) {
		if ([audio isKindOfClass:RMToneAudioDevice.class]) _tone = (RMToneAudioDevice *)audio;
		if ([audio isKindOfClass:RMPhoneAudioDevice.class]) _phone = (RMPhoneAudioDevice *)audio;
		static dispatch_once_t once;
		dispatch_once(&once, ^{
			mediasoupclient::Initialize();
		});
		// WebRTC's own Opus and its iOS audio unit. Voice sends no video, but
		// libmediasoupclient reads the device's capabilities from an offer with a
		// video section, which must name codecs for it to parse.
		_factory = [[RTCPeerConnectionFactory alloc]
			initWithEncoderFactory:[[RTCDefaultVideoEncoderFactory alloc] init]
			decoderFactory:[[RTCDefaultVideoDecoderFactory alloc] init]
			audioDevice:audio];
		_device = std::make_unique<mediasoupclient::Device>();
		_options = std::make_unique<mediasoupclient::PeerConnection::Options>();
		_options->factory = _factory.nativeFactory.get();
		// D-15: no audio frame leaves or plays without the SFrame hooks.
		webrtc::CryptoOptions crypto;
		crypto.sframe.require_frame_encryption = true;
		_options->config.crypto_options = crypto;
	}
	return self;
}

- (BOOL)loaded {
	return _device->IsLoaded();
}

- (BOOL)canProduceAudio {
	if (!_device->IsLoaded()) return NO;
	try {
		return _device->CanProduce("audio");
	} catch (...) {
		return NO;
	}
}

- (NSString *)recvRTPCapabilities {
	if (!_device->IsLoaded()) return nil;
	return ToString(_device->GetRtpCapabilities().dump());
}

- (BOOL)loadRouterRTPCapabilities:(NSString *)routerRTPCapabilities error:(NSError **)error {
	return Attempt(error, [&] { self->_device->Load(ParseJSON(routerRTPCapabilities), self->_options.get()); });
}

- (RMMediaTransport *)transportWithDirection:(RMMediaDirection)direction
	transportId:(NSString *)transportId
	iceParameters:(NSString *)iceParameters
	iceCandidates:(NSString *)iceCandidates
	dtlsParameters:(NSString *)dtlsParameters
	delegate:(id<RMMediaTransportDelegate>)delegate
	error:(NSError **)error {
	RMMediaTransport *made = [[RMMediaTransport alloc] initWithDevice:self direction:direction delegate:delegate];
	BOOL ok = Attempt(error, [&] {
		[made attachTo:self
			transportId:FromString(transportId)
			ice:ParseJSON(iceParameters)
			candidates:ParseJSON(iceCandidates)
			dtls:ParseJSON(dtlsParameters)];
	});
	return ok ? made : nil;
}

@end

#pragma mark - Transport

@interface RMMediaProducer ()
- (instancetype)initWithTransport:(RMMediaTransport *)transport
	producer:(mediasoupclient::Producer *)producer
	listener:(std::unique_ptr<ProducerListener>)listener
	encryptor:(webrtc::scoped_refptr<Encryptor>)encryptor
	track:(webrtc::scoped_refptr<webrtc::AudioTrackInterface>)track
	noiseSuppression:(BOOL)noiseSuppression;
@end

@interface RMMediaConsumer ()
- (instancetype)initWithTransport:(RMMediaTransport *)transport
	consumer:(mediasoupclient::Consumer *)consumer
	listener:(std::unique_ptr<ConsumerListener>)listener
	decryptor:(webrtc::scoped_refptr<Decryptor>)decryptor;
@end

@implementation RMMediaTransport

- (instancetype)initWithDevice:(RMMediaDevice *)device
	direction:(RMMediaDirection)direction
	delegate:(id<RMMediaTransportDelegate>)delegate {
	self = [super init];
	if (self) {
		_owningDevice = device;
		_direction = direction;
		_delegate = delegate;
	}
	return self;
}

- (void)attachTo:(RMMediaDevice *)device
	transportId:(const std::string &)transportId
	ice:(const nlohmann::json &)ice
	candidates:(const nlohmann::json &)candidates
	dtls:(const nlohmann::json &)dtls {
	if (_direction == RMMediaDirectionSend) {
		_sendListener = std::make_unique<SendListener>();
		_sendListener->owner = self;
		_send = device->_device->CreateSendTransport(
			_sendListener.get(), transportId, ice, candidates, dtls, device->_options.get());
	} else {
		_recvListener = std::make_unique<RecvListener>();
		_recvListener->owner = self;
		_recv = device->_device->CreateRecvTransport(
			_recvListener.get(), transportId, ice, candidates, dtls, device->_options.get());
	}
}

- (void)dealloc {
	if (_send) {
		if (!_send->IsClosed()) _send->Close();
		delete _send;
	}
	if (_recv) {
		if (!_recv->IsClosed()) _recv->Close();
		delete _recv;
	}
}

- (RTCPeerConnectionFactory *)factory {
	return _owningDevice.factory;
}

- (nullable RMPhoneAudioDevice *)phone {
	return _owningDevice.phone;
}

- (mediasoupclient::Transport *)transport {
	if (_send) return _send;
	return _recv;
}

- (NSString *)transportId {
	return ToString(self.transport->GetId());
}

- (NSString *)connectionState {
	return ToString(self.transport->GetConnectionState());
}

- (BOOL)closed {
	return self.transport->IsClosed();
}

- (std::future<void>)connectWith:(const nlohmann::json &)dtlsParameters {
	auto pending = std::make_shared<Pending<void>>();
	auto future = pending->promise.get_future();
	id<RMMediaTransportDelegate> delegate = self.delegate;
	if (delegate == nil) return SendListener::Refuse<void>();
	[delegate mediaTransport:self
		connectWithDTLSParameters:ToString(dtlsParameters.dump())
		reply:^(NSError *error) {
			std::call_once(pending->once, [&] {
				if (error) {
					pending->promise.set_exception(std::make_exception_ptr(
						std::runtime_error(FromString(error.localizedDescription))));
				} else {
					pending->promise.set_value();
				}
			});
		}];
	return future;
}

- (std::future<std::string>)produceWith:(const nlohmann::json &)rtpParameters {
	auto pending = std::make_shared<Pending<std::string>>();
	auto future = pending->promise.get_future();
	id<RMMediaTransportDelegate> delegate = self.delegate;
	if (delegate == nil) return SendListener::Refuse<std::string>();
	[delegate mediaTransport:self
		produceWithRTPParameters:ToString(rtpParameters.dump())
		reply:^(NSString *producerId, NSError *error) {
			std::call_once(pending->once, [&] {
				if (error || producerId == nil) {
					NSString *why = error.localizedDescription ?: @"the service named no producer";
					pending->promise.set_exception(std::make_exception_ptr(std::runtime_error(FromString(why))));
				} else {
					pending->promise.set_value(FromString(producerId));
				}
			});
		}];
	return future;
}

- (void)stateChanged:(const std::string &)state {
	[self.delegate mediaTransport:self connectionStateChanged:ToString(state)];
}

- (RMMediaProducer *)produceMicrophoneWithCodecOptions:(NSString *)codecOptions
	maxBitrate:(NSInteger)maxBitrate
	noiseSuppression:(BOOL)noiseSuppression
	sealer:(id<RMFrameSealer>)sealer
	error:(NSError **)error {
	if (_send == nullptr) {
		if (error) *error = MakeError(RMMediaErrorUnsupported, @"not a send transport");
		return nil;
	}
	if (_send->IsClosed()) {
		if (error) *error = MakeError(RMMediaErrorClosed, @"the transport is closed");
		return nil;
	}
	auto track = MakeTrack(self.factory.nativeFactory.get(), noiseSuppression);
	auto listener = std::make_unique<ProducerListener>();
	auto encryptor = webrtc::make_ref_counted<Encryptor>(sealer);
	mediasoupclient::Producer *producer = nullptr;
	BOOL ok = Attempt(error, [&] {
		std::vector<webrtc::RtpEncodingParameters> encodings(1);
		if (maxBitrate > 0) encodings[0].max_bitrate_bps = static_cast<int>(maxBitrate);
		nlohmann::json options = codecOptions ? ParseJSON(codecOptions) : nlohmann::json::object();
		producer = self->_send->Produce(listener.get(), track.get(), &encodings, &options, nullptr);
		// Until this is set, WebRTC sends nothing (require_frame_encryption).
		producer->GetRtpSender()->SetFrameEncryptor(encryptor);
	});
	if (!ok) {
		if (producer) {
			producer->Close();
			delete producer;
		}
		return nil;
	}
	return [[RMMediaProducer alloc] initWithTransport:self
		producer:producer
		listener:std::move(listener)
		encryptor:encryptor
		track:track
		noiseSuppression:noiseSuppression];
}

- (RMMediaConsumer *)consumeWithId:(NSString *)consumerId
	producerId:(NSString *)producerId
	rtpParameters:(NSString *)rtpParameters
	opener:(id<RMFrameOpener>)opener
	error:(NSError **)error {
	if (_recv == nullptr) {
		if (error) *error = MakeError(RMMediaErrorUnsupported, @"not a receive transport");
		return nil;
	}
	if (_recv->IsClosed()) {
		if (error) *error = MakeError(RMMediaErrorClosed, @"the transport is closed");
		return nil;
	}
	auto listener = std::make_unique<ConsumerListener>();
	auto decryptor = webrtc::make_ref_counted<Decryptor>(opener);
	mediasoupclient::Consumer *consumer = nullptr;
	BOOL ok = Attempt(error, [&] {
		nlohmann::json parameters = ParseJSON(rtpParameters);
		consumer = self->_recv->Consume(
			listener.get(), FromString(consumerId), FromString(producerId), "audio", &parameters);
		// Until this is set, WebRTC plays nothing (require_frame_encryption).
		consumer->GetRtpReceiver()->SetFrameDecryptor(decryptor);
	});
	if (!ok) {
		if (consumer) {
			consumer->Close();
			delete consumer;
		}
		return nil;
	}
	return [[RMMediaConsumer alloc] initWithTransport:self
		consumer:consumer
		listener:std::move(listener)
		decryptor:decryptor];
}

- (BOOL)restartICEWithParameters:(NSString *)iceParameters error:(NSError **)error {
	return Attempt(error, [&] { self.transport->RestartIce(ParseJSON(iceParameters)); });
}

- (NSString *)stats {
	if (self.transport->IsClosed()) return @"[]";
	return StatsOf([&] { return self.transport->GetStats(); });
}

- (void)close {
	if (!self.transport->IsClosed()) self.transport->Close();
}

@end

#pragma mark - Producer

@implementation RMMediaProducer {
	RMMediaTransport *_transport;
	mediasoupclient::Producer *_producer;
	std::unique_ptr<ProducerListener> _listener;
	webrtc::scoped_refptr<Encryptor> _encryptor;
	webrtc::scoped_refptr<webrtc::AudioTrackInterface> _track;
	BOOL _noiseSuppression;
	BOOL _inputOn;
}

- (instancetype)initWithTransport:(RMMediaTransport *)transport
	producer:(mediasoupclient::Producer *)producer
	listener:(std::unique_ptr<ProducerListener>)listener
	encryptor:(webrtc::scoped_refptr<Encryptor>)encryptor
	track:(webrtc::scoped_refptr<webrtc::AudioTrackInterface>)track
	noiseSuppression:(BOOL)noiseSuppression {
	self = [super init];
	if (self) {
		_transport = transport;
		_producer = producer;
		_listener = std::move(listener);
		_encryptor = encryptor;
		_track = track;
		_noiseSuppression = noiseSuppression;
		_inputOn = YES;
	}
	return self;
}

- (NSString *)stats {
	if (_producer->IsClosed()) return @"[]";
	return StatsOf([&] { return self->_producer->GetStats(); });
}

- (BOOL)setInputOn:(BOOL)on noiseSuppression:(BOOL)noiseSuppression error:(NSError **)error {
	if (_producer->IsClosed()) {
		if (error) *error = MakeError(RMMediaErrorClosed, @"the producer is closed");
		return NO;
	}
	return Attempt(error, [&] {
		if (!on) {
			// No track: WebRTC stops this stream, and with it the recording.
			if (self->_inputOn) self->_producer->GetRtpSender()->SetTrack(nullptr);
			self->_inputOn = NO;
			return;
		}
		if (noiseSuppression != self->_noiseSuppression) {
			auto track = MakeTrack(self->_transport.factory.nativeFactory.get(), noiseSuppression);
			// libmediasoupclient keeps its own pointer to the track: change it there.
			self->_producer->ReplaceTrack(track.get());
			self->_track = track;
			self->_noiseSuppression = noiseSuppression;
		} else if (!self->_inputOn) {
			self->_producer->GetRtpSender()->SetTrack(self->_track.get());
			self->_track->set_enabled(!self->_producer->IsPaused());
		}
		self->_inputOn = YES;
	});
}

- (BOOL)setMaxBitrate:(NSInteger)maxBitrate error:(NSError **)error {
	if (_producer->IsClosed()) {
		if (error) *error = MakeError(RMMediaErrorClosed, @"the producer is closed");
		return NO;
	}
	auto *sender = _producer->GetRtpSender();
	auto parameters = sender->GetParameters();
	if (parameters.encodings.empty()) {
		if (error) *error = MakeError(RMMediaErrorFailed, @"the sender has no encoding");
		return NO;
	}
	parameters.encodings[0].max_bitrate_bps = static_cast<int>(maxBitrate);
	auto result = sender->SetParameters(parameters);
	if (!result.ok()) {
		if (error) *error = MakeError(RMMediaErrorFailed, ToString(std::string(result.message())));
		return NO;
	}
	return YES;
}

- (void)dealloc {
	if (!_producer->IsClosed()) _producer->Close();
	delete _producer;
}

- (NSString *)producerId {
	return ToString(_producer->GetId());
}

- (BOOL)paused {
	return _producer->IsPaused();
}

- (BOOL)closed {
	return _producer->IsClosed();
}

- (NSString *)rtpParameters {
	return ToString(_producer->GetRtpParameters().dump());
}

- (uint64_t)sealedFrames {
	return _encryptor->count.load();
}

- (uint64_t)refusedFrames {
	return _encryptor->refused.load();
}

- (void)pause {
	if (!_producer->IsClosed()) _producer->Pause();
}

- (void)resume {
	if (!_producer->IsClosed()) _producer->Resume();
}

- (void)close {
	if (!_producer->IsClosed()) _producer->Close();
}

@end

#pragma mark - Consumer

@implementation RMMediaConsumer {
	RMMediaTransport *_transport;
	mediasoupclient::Consumer *_consumer;
	std::unique_ptr<ConsumerListener> _listener;
	webrtc::scoped_refptr<Decryptor> _decryptor;
	RMSpatialChannel *_spatialChannel;
	std::unique_ptr<SpatialSink> _spatialSink;
	webrtc::AudioTrackInterface *_spatialTrack;
}

- (instancetype)initWithTransport:(RMMediaTransport *)transport
	consumer:(mediasoupclient::Consumer *)consumer
	listener:(std::unique_ptr<ConsumerListener>)listener
	decryptor:(webrtc::scoped_refptr<Decryptor>)decryptor {
	self = [super init];
	if (self) {
		_transport = transport;
		_consumer = consumer;
		_listener = std::move(listener);
		_decryptor = decryptor;
		RMPhoneAudioDevice *phone = transport.phone;
		if (phone && !_consumer->IsClosed()) {
			auto *track = static_cast<webrtc::AudioTrackInterface *>(_consumer->GetTrack());
			if (track) {
				_spatialChannel = [phone addSpatialChannel];
				_spatialSink = std::make_unique<SpatialSink>(_spatialChannel);
				_spatialTrack = track;
				_spatialTrack->AddSink(_spatialSink.get());
			}
		}
	}
	return self;
}

- (void)detachSpatial {
	if (_spatialTrack && _spatialSink) {
		_spatialTrack->RemoveSink(_spatialSink.get());
	}
	_spatialTrack = nullptr;
	_spatialSink.reset();
	if (_spatialChannel) {
		[_transport.phone removeSpatialChannel:_spatialChannel];
		_spatialChannel = nil;
	}
}

- (void)dealloc {
	[self detachSpatial];
	if (!_consumer->IsClosed()) _consumer->Close();
	delete _consumer;
}

- (NSString *)consumerId {
	return ToString(_consumer->GetId());
}

- (NSString *)producerId {
	return ToString(_consumer->GetProducerId());
}

- (BOOL)paused {
	return _consumer->IsPaused();
}

- (BOOL)closed {
	return _consumer->IsClosed();
}

- (NSString *)stats {
	if (_consumer->IsClosed()) return @"[]";
	return StatsOf([&] { return self->_consumer->GetStats(); });
}

- (uint64_t)openedFrames {
	return _decryptor->count.load();
}

- (uint64_t)refusedFrames {
	return _decryptor->refused.load();
}

- (void)setGain:(double)gain {
	if (_consumer->IsClosed()) return;
	const double clamped = std::max(0.0, std::min(10.0, gain));
	if (_spatialChannel) _spatialChannel.gain = clamped;
	auto *track = static_cast<webrtc::AudioTrackInterface *>(_consumer->GetTrack());
	if (track && track->GetSource()) track->GetSource()->SetVolume(clamped);
}

- (void)setPan:(double)pan {
	if (_consumer->IsClosed()) return;
	if (_spatialChannel) _spatialChannel.pan = std::max(-1.0, std::min(1.0, pan));
}

- (void)pause {
	if (_spatialChannel) _spatialChannel.paused = YES;
	if (!_consumer->IsClosed()) _consumer->Pause();
}

- (void)resume {
	if (_spatialChannel) _spatialChannel.paused = NO;
	if (!_consumer->IsClosed()) _consumer->Resume();
}

- (void)close {
	[self detachSpatial];
	if (!_consumer->IsClosed()) _consumer->Close();
}

@end
