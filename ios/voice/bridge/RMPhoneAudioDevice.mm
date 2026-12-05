// The phone's own audio for table voice (P8.2), on AVAudioEngine, in place of
// WebRTC's iOS audio unit. WebRTC's unit is a voice-processing I/O unit whose
// input is always on: it opens the microphone, and asks for it, for someone
// who only listens. This device opens the microphone only while WebRTC records,
// which is only while a microphone track is being sent (RiverMindMedia.mm's
// -setInputOn:), and it owns the app's audio session while voice plays:
//
//   recording   play-and-record, voice chat, the speaker by default, Bluetooth
//               headsets, with the system's voice processing on the microphone
//               (echo cancellation, noise suppression, gain)
//   listening   playback, no microphone
//   neither     the engine stops, the session is released to other apps, and
//               the app's category goes back to ambient (TableSounds)
//
// The `audio` background mode keeps a running engine, and the app with it,
// alive in the background and with the screen locked. A call or another app's
// audio interrupts it; when the interruption ends the engine is built again,
// and a route change (headphones, a Bluetooth headset) builds it again too.
//
// WebRTC asks for 16-bit samples at the device's rates. Playout is pulled at
// 48 kHz in the engine's source node and the mixer converts it for the
// hardware; recording is delivered at the microphone's own rate from a sink
// node on the input's real-time thread. With a tone (a debug build's checks)
// the source node's thread delivers the tone as recorded audio instead, pulsed
// like speech, and the microphone is never touched.

#import "RMPhoneAudioDevice.h"

#import <AVFoundation/AVFoundation.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <memory>
#include <vector>

namespace {

constexpr double kOutRate = 48000;
constexpr UInt32 kChunk = 4096;  // frames converted at a time

struct State {
	std::atomic<bool> playing{false};
	std::atomic<bool> recording{false};
	std::atomic<double> inputLevel{0};
	std::atomic<double> inputRate{kOutRate};
	std::atomic<double> playoutRMS{0};
	std::atomic<double> playoutToneRMS{0};
	std::atomic<bool> interrupted{false};
	std::atomic<bool> allowed{true};
	double hertz = 0;
	// The output thread's own.
	std::vector<int16_t> out = std::vector<int16_t>(kChunk);
	std::vector<int16_t> tone = std::vector<int16_t>(kChunk);
	double tonePhase = 0, outPhase = 0, sum = 0, toneCos = 0, toneSin = 0;
	uint64_t toneClock = 0;
	UInt32 counted = 0;
	// The input thread's own.
	std::vector<int16_t> in = std::vector<int16_t>(kChunk);
};

AudioBufferList OneBuffer(int16_t *data, UInt32 frames) {
	AudioBufferList list;
	list.mNumberBuffers = 1;
	list.mBuffers[0].mNumberChannels = 1;
	list.mBuffers[0].mDataByteSize = frames * sizeof(int16_t);
	list.mBuffers[0].mData = data;
	return list;
}

int16_t ToSample(float x) {
	return static_cast<int16_t>(std::max(-1.0f, std::min(1.0f, x)) * 32767.0f);
}

}  // namespace

@implementation RMPhoneAudioDevice {
	std::shared_ptr<State> _state;
	__weak id<RTCAudioDeviceDelegate> _delegate;
	dispatch_queue_t _queue;
	AVAudioEngine *_engine;
	id _engineObserver;
	NSArray<id> *_observers;
	BOOL _active;
}

- (instancetype)initWithToneHertz:(double)hertz {
	self = [super init];
	if (self) {
		_state = std::make_shared<State>();
		_state->hertz = hertz;
		_queue = dispatch_queue_create("com.rivermindpoker.voice.audio", DISPATCH_QUEUE_SERIAL);
		__weak RMPhoneAudioDevice *weakSelf = self;
		NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
		AVAudioSession *session = AVAudioSession.sharedInstance;
		_observers = @[
			[center addObserverForName:AVAudioSessionInterruptionNotification
				object:session
				queue:nil
				usingBlock:^(NSNotification *note) {
					NSUInteger type = [note.userInfo[AVAudioSessionInterruptionTypeKey] unsignedIntegerValue];
					RMPhoneAudioDevice *device = weakSelf;
					if (!device) return;
					dispatch_async(device->_queue, ^{
						if (type == AVAudioSessionInterruptionTypeBegan) [device interruptionBegan];
						else [device interruptionEnded];
					});
				}],
			[center addObserverForName:AVAudioSessionMediaServicesWereResetNotification
				object:session
				queue:nil
				usingBlock:^(NSNotification *note) {
					RMPhoneAudioDevice *device = weakSelf;
					if (!device) return;
					dispatch_async(device->_queue, ^{
						device->_active = NO;
						[device rebuild];
					});
				}],
			[center addObserverForName:AVAudioSessionRouteChangeNotification
				object:session
				queue:nil
				usingBlock:^(NSNotification *note) {
					RMPhoneAudioDevice *device = weakSelf;
					if (!device) return;
					dispatch_async(device->_queue, ^{
						if (device->_engine) [device emit:@"route"];
					});
				}],
		];
	}
	return self;
}

- (void)dealloc {
	for (id observer in _observers) [NSNotificationCenter.defaultCenter removeObserver:observer];
	if (_engineObserver) [NSNotificationCenter.defaultCenter removeObserver:_engineObserver];
	[_engine stop];
}

- (double)inputLevel { return _state->recording.load() && _state->allowed.load() ? _state->inputLevel.load() : 0; }
- (double)playoutRMS { return _state->playoutRMS.load(); }
- (double)playoutToneRMS { return _state->playoutToneRMS.load(); }

- (BOOL)interrupted { return _state->interrupted.load(); }

- (BOOL)microphoneAllowed { return _state->allowed.load(); }

- (void)setMicrophoneAllowed:(BOOL)allowed {
	if (_state->allowed.exchange(allowed) == static_cast<bool>(allowed)) return;
	if (!allowed) _state->inputLevel = 0;
	dispatch_sync(_queue, ^{ [self rebuild]; });
}

- (double)deviceInputSampleRate { return _state->inputRate.load(); }
- (NSTimeInterval)inputIOBufferDuration { return 0.01; }
- (NSInteger)inputNumberOfChannels { return 1; }
- (NSTimeInterval)inputLatency { return 0; }
- (double)deviceOutputSampleRate { return kOutRate; }
- (NSTimeInterval)outputIOBufferDuration { return 0.01; }
- (NSInteger)outputNumberOfChannels { return 1; }
- (NSTimeInterval)outputLatency { return 0; }
- (BOOL)isInitialized { return _delegate != nil; }
- (BOOL)isPlayoutInitialized { return _delegate != nil; }
- (BOOL)isRecordingInitialized { return _delegate != nil; }
- (BOOL)isPlaying { return _state->playing.load(); }
- (BOOL)isRecording { return _state->recording.load(); }

- (BOOL)initializeWithDelegate:(id<RTCAudioDeviceDelegate>)delegate {
	_delegate = delegate;
	return YES;
}

- (BOOL)terminateDevice {
	[self stop];
	_delegate = nil;
	return YES;
}

- (BOOL)initializePlayout { return YES; }
- (BOOL)initializeRecording { return YES; }

- (BOOL)startPlayout { return [self setPlaying:YES recording:_state->recording.load()]; }
- (BOOL)stopPlayout { return [self setPlaying:NO recording:_state->recording.load()]; }
- (BOOL)startRecording { return [self setPlaying:_state->playing.load() recording:YES]; }
- (BOOL)stopRecording { return [self setPlaying:_state->playing.load() recording:NO]; }

- (BOOL)setPlaying:(BOOL)playing recording:(BOOL)recording {
	_state->playing = playing;
	_state->recording = recording;
	if (!recording) _state->inputLevel = 0;
	dispatch_sync(_queue, ^{ [self rebuild]; });
	return YES;
}

- (void)stop {
	_state->playing = false;
	_state->recording = false;
	_state->inputLevel = 0;
	dispatch_sync(_queue, ^{ [self rebuild]; });
}

- (void)resume {
	dispatch_async(_queue, ^{
		if (!self->_state->interrupted) return;
		[self interruptionEnded];
	});
}

#pragma mark - On the device's queue

- (void)emit:(NSString *)event {
	void (^handler)(NSString *) = self.onEvent;
	if (handler) handler(event);
}

- (void)interruptionBegan {
	if (!_state->playing.load() && !_state->recording.load()) return;
	_state->interrupted = true;
	[self teardown];
	_active = NO;
	[self emit:@"interrupted"];
}

- (void)interruptionEnded {
	if (!_state->interrupted.load()) return;
	_state->interrupted = false;
	[self rebuild];
	if (_engine.running) {
		[self emit:@"resumed"];
	} else if (_state->playing.load() || _state->recording.load()) {
		// The other app still holds the audio: try again when the app comes back.
		_state->interrupted = true;
	}
}

- (void)teardown {
	if (_engineObserver) {
		[NSNotificationCenter.defaultCenter removeObserver:_engineObserver];
		_engineObserver = nil;
	}
	[_engine stop];
	_engine = nil;
}

// Build the engine for what WebRTC plays and records now, or stop it.
- (void)rebuild {
	[self teardown];
	State &state = *_state;
	const BOOL playing = state.playing.load();
	// WebRTC may go on "recording" a sender it has muted: the microphone opens only while
	// the person sends at all (microphoneAllowed).
	const BOOL recording = state.recording.load() && state.allowed.load();
	AVAudioSession *session = AVAudioSession.sharedInstance;
	if (!playing && !recording) {
		if (_active) {
			[session setActive:NO withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation error:nil];
			_active = NO;
			[self emit:@"stopped"];
		}
		// Out of voice the app's sounds are ambient (TableSounds).
		[session setCategory:AVAudioSessionCategoryAmbient mode:AVAudioSessionModeDefault options:0 error:nil];
		_state->interrupted = false;
		return;
	}
	if (_state->interrupted.load()) return;
	const BOOL microphone = recording && state.hertz <= 0;
	NSError *error = nil;
	BOOL ok = microphone
		? [session setCategory:AVAudioSessionCategoryPlayAndRecord
			mode:AVAudioSessionModeVoiceChat
			options:AVAudioSessionCategoryOptionDefaultToSpeaker | AVAudioSessionCategoryOptionAllowBluetooth
			error:&error]
		: [session setCategory:AVAudioSessionCategoryPlayback mode:AVAudioSessionModeDefault options:0 error:&error];
	if (ok && !_active) ok = [session setActive:YES error:&error];
	if (!ok) {
		[self emit:[NSString stringWithFormat:@"failed: the audio session: %@", error.localizedDescription]];
		return;
	}
	_active = YES;

	AVAudioEngine *engine = [[AVAudioEngine alloc] init];
	id<RTCAudioDeviceDelegate> delegate = _delegate;
	RTCAudioDeviceGetPlayoutDataBlock pull = delegate.getPlayoutData;
	RTCAudioDeviceDeliverRecordedDataBlock push = delegate.deliverRecordedData;
	std::shared_ptr<State> shared = _state;

	if (microphone) {
		AVAudioInputNode *input = engine.inputNode;
		if (![input setVoiceProcessingEnabled:YES error:&error]) {
			[self emit:[NSString stringWithFormat:@"failed: voice processing: %@", error.localizedDescription]];
		}
		AVAudioFormat *format = [input outputFormatForBus:0];
		if (format.sampleRate <= 0 || format.channelCount == 0) {
			[self emit:@"failed: no microphone"];
		} else {
			const double rate = format.sampleRate;
			const UInt32 stride = format.interleaved ? format.channelCount : 1;
			if (state.inputRate.exchange(rate) != rate) {
				[delegate dispatchAsync:^{ [delegate notifyAudioInputParametersChange]; }];
			}
			AVAudioSinkNode *sink = [[AVAudioSinkNode alloc]
				initWithReceiverBlock:^OSStatus(const AudioTimeStamp *stamp, AVAudioFrameCount frames,
					const AudioBufferList *list) {
					State &s = *shared;
					if (!s.recording.load() || !s.allowed.load() || !push || list->mNumberBuffers == 0) return noErr;
					const float *source = static_cast<const float *>(list->mBuffers[0].mData);
					if (!source) return noErr;
					double sum = 0;
					for (UInt32 done = 0; done < frames;) {
						const UInt32 n = std::min<UInt32>(frames - done, kChunk);
						for (UInt32 i = 0; i < n; i++) {
							const float x = source[(done + i) * stride];
							sum += double(x) * x;
							s.in[i] = ToSample(x);
						}
						AudioBufferList chunk = OneBuffer(s.in.data(), n);
						AudioUnitRenderActionFlags flags = 0;
						push(&flags, stamp, 1, n, &chunk, nullptr, nil);
						done += n;
					}
					if (frames > 0) s.inputLevel = std::sqrt(sum / frames);
					return noErr;
				}];
			[engine attachNode:sink];
			[engine connect:input to:sink format:format];
		}
	} else {
		state.inputRate = kOutRate;
	}

	AVAudioFormat *outFormat = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:kOutRate channels:1];
	const BOOL toneIn = recording && state.hertz > 0;
	AVAudioSourceNode *source = [[AVAudioSourceNode alloc]
		initWithFormat:outFormat
		renderBlock:^OSStatus(BOOL *silence, const AudioTimeStamp *stamp, AVAudioFrameCount frames,
			AudioBufferList *output) {
			State &s = *shared;
			float *target = static_cast<float *>(output->mBuffers[0].mData);
			const double step = 2 * M_PI * (s.hertz > 0 ? s.hertz : 1) / kOutRate;
			for (UInt32 done = 0; done < frames;) {
				const UInt32 n = std::min<UInt32>(frames - done, kChunk);
				if (toneIn && s.recording.load() && s.allowed.load() && push) {
					double sum = 0;
					for (UInt32 i = 0; i < n; i++) {
						// Pulsed like speech, 0.35 s on in every 0.5 s, as the page's debug tone
						// is: noise suppression takes a steady tone for noise and removes it.
						const bool on = std::fmod(s.toneClock++ / kOutRate, 0.5) < 0.35;
						const double x = on ? 0.3 * std::sin(s.tonePhase) : 0.0;
						sum += x * x;
						s.tone[i] = static_cast<int16_t>(x * 32767);
						s.tonePhase = std::fmod(s.tonePhase + step, 2 * M_PI);
					}
					s.inputLevel = std::sqrt(sum / n);
					AudioBufferList chunk = OneBuffer(s.tone.data(), n);
					AudioUnitRenderActionFlags flags = 0;
					push(&flags, stamp, 1, n, &chunk, nullptr, nil);
				}
				if (s.playing.load() && pull) {
					AudioBufferList chunk = OneBuffer(s.out.data(), n);
					AudioUnitRenderActionFlags flags = 0;
					pull(&flags, stamp, 0, n, &chunk);
					for (UInt32 i = 0; i < n; i++) {
						const double x = s.out[i] / 32768.0;
						target[done + i] = static_cast<float>(x);
						s.sum += x * x;
						s.toneCos += x * std::cos(s.outPhase);
						s.toneSin += x * std::sin(s.outPhase);
						s.outPhase = std::fmod(s.outPhase + step, 2 * M_PI);
					}
					s.counted += n;
					if (s.counted >= kOutRate) {
						s.playoutRMS = std::sqrt(s.sum / s.counted);
						s.playoutToneRMS = std::sqrt(2.0) * std::hypot(s.toneCos, s.toneSin) / s.counted;
						s.sum = s.toneCos = s.toneSin = 0;
						s.counted = 0;
					}
				} else {
					std::fill(target + done, target + done + n, 0.0f);
				}
				done += n;
			}
			for (UInt32 b = 1; b < output->mNumberBuffers; b++) {
				memcpy(output->mBuffers[b].mData, target, std::min(output->mBuffers[b].mDataByteSize,
					output->mBuffers[0].mDataByteSize));
			}
			return noErr;
		}];
	[engine attachNode:source];
	[engine connect:source to:engine.mainMixerNode format:outFormat];
	[engine prepare];
	if (![engine startAndReturnError:&error]) {
		[self emit:[NSString stringWithFormat:@"failed: the audio engine: %@", error.localizedDescription]];
		return;
	}
	_engine = engine;
	__weak RMPhoneAudioDevice *weakSelf = self;
	_engineObserver = [NSNotificationCenter.defaultCenter
		addObserverForName:AVAudioEngineConfigurationChangeNotification
		object:engine
		queue:nil
		usingBlock:^(NSNotification *note) {
			RMPhoneAudioDevice *device = weakSelf;
			if (!device) return;
			dispatch_async(device->_queue, ^{
				if (device->_engine != engine) return;
				[device rebuild];
				[device emit:@"route"];
			});
		}];
}

@end
