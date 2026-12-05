// A stand-in for the phone's audio (P8.2), for a debug build and the checks: it
// records a steady tone instead of the microphone and plays out into nothing,
// measuring what it would have played. The Simulator's microphone gives no
// audio on this Mac, and its CoreAudio gives up starting the voice audio unit
// under a heavy load; this device touches neither. A release build never makes
// one (RiverMindMedia.h: -initWithTestToneHertz:).

#import "RMToneAudioDevice.h"

#include <mach/mach_time.h>

#include <atomic>
#include <cmath>
#include <vector>

namespace {
constexpr double kRate = 48000;
constexpr UInt32 kFrames = 480;  // 10 ms, as WebRTC's audio device moves audio
}  // namespace

@implementation RMToneAudioDevice {
	double _hertz;
	double _phase;
	__weak id<RTCAudioDeviceDelegate> _delegate;
	NSThread *_thread;
	std::atomic<bool> _recording;
	std::atomic<bool> _playing;
	std::atomic<bool> _running;
	// What was played over the last second: its level and the tone's share of it.
	std::atomic<double> _playoutRMS;
	std::atomic<double> _playoutToneRMS;
}

- (instancetype)initWithHertz:(double)hertz {
	self = [super init];
	if (self) {
		_hertz = hertz;
		_recording = false;
		_playing = false;
		_running = false;
		_playoutRMS = 0;
		_playoutToneRMS = 0;
		_microphoneAllowed = YES;
	}
	return self;
}

- (double)playoutRMS {
	return _playoutRMS.load();
}

- (double)playoutToneRMS {
	return _playoutToneRMS.load();
}

- (double)deviceInputSampleRate { return kRate; }
- (NSTimeInterval)inputIOBufferDuration { return kFrames / kRate; }
- (NSInteger)inputNumberOfChannels { return 1; }
- (NSTimeInterval)inputLatency { return 0; }
- (double)deviceOutputSampleRate { return kRate; }
- (NSTimeInterval)outputIOBufferDuration { return kFrames / kRate; }
- (NSInteger)outputNumberOfChannels { return 1; }
- (NSTimeInterval)outputLatency { return 0; }
- (BOOL)isInitialized { return _delegate != nil; }
- (BOOL)isPlayoutInitialized { return _delegate != nil; }
- (BOOL)isRecordingInitialized { return _delegate != nil; }
- (BOOL)isPlaying { return _playing.load(); }
- (BOOL)isRecording { return _recording.load(); }

- (BOOL)initializeWithDelegate:(id<RTCAudioDeviceDelegate>)delegate {
	_delegate = delegate;
	return YES;
}

- (BOOL)terminateDevice {
	_recording = false;
	_playing = false;
	[self stopThreadIfIdle];
	_delegate = nil;
	return YES;
}

- (BOOL)initializePlayout { return YES; }
- (BOOL)initializeRecording { return YES; }

- (BOOL)startPlayout {
	_playing = true;
	[self startThread];
	return YES;
}

- (BOOL)stopPlayout {
	_playing = false;
	[self stopThreadIfIdle];
	return YES;
}

- (BOOL)startRecording {
	_recording = true;
	[self startThread];
	return YES;
}

- (BOOL)stopRecording {
	_recording = false;
	[self stopThreadIfIdle];
	return YES;
}

- (void)startThread {
	if (_running.exchange(true)) return;
	_thread = [[NSThread alloc] initWithTarget:self selector:@selector(run) object:nil];
	_thread.name = @"com.rivermindpoker.voice.tone";
	_thread.qualityOfService = NSQualityOfServiceUserInteractive;
	[_thread start];
}

- (void)stopThreadIfIdle {
	if (!_recording && !_playing) _running = false;
}

// Every 10 ms, on this one thread as WebRTC asks: a block of the tone in, and
// a block of what WebRTC would play out, measured.
- (void)run {
	std::vector<int16_t> input(kFrames), output(kFrames);
	AudioTimeStamp stamp = {};
	stamp.mFlags = kAudioTimeStampSampleTimeValid | kAudioTimeStampHostTimeValid;
	double sum = 0, toneCos = 0, toneSin = 0;
	UInt32 blocks = 0;
	double outPhase = 0;
	const double step = 2 * M_PI * _hertz / kRate;
	NSDate *next = [NSDate date];
	while (_running.load()) {
		@autoreleasepool {
			id<RTCAudioDeviceDelegate> delegate = _delegate;
			stamp.mHostTime = mach_absolute_time();
			if (delegate && _recording.load() && self.microphoneAllowed) {
				for (UInt32 n = 0; n < kFrames; n++) {
					input[n] = static_cast<int16_t>(0.3 * 32767 * std::sin(_phase));
					_phase = std::fmod(_phase + step, 2 * M_PI);
				}
				AudioBufferList list;
				list.mNumberBuffers = 1;
				list.mBuffers[0].mNumberChannels = 1;
				list.mBuffers[0].mDataByteSize = kFrames * sizeof(int16_t);
				list.mBuffers[0].mData = input.data();
				AudioUnitRenderActionFlags flags = 0;
				delegate.deliverRecordedData(&flags, &stamp, 1, kFrames, &list, nullptr, nil);
			}
			if (delegate && _playing.load()) {
				AudioBufferList list;
				list.mNumberBuffers = 1;
				list.mBuffers[0].mNumberChannels = 1;
				list.mBuffers[0].mDataByteSize = kFrames * sizeof(int16_t);
				list.mBuffers[0].mData = output.data();
				AudioUnitRenderActionFlags flags = 0;
				delegate.getPlayoutData(&flags, &stamp, 0, kFrames, &list);
				// The level, and the tone's own part of it by correlating with the
				// tone at its frequency (a one-bin Fourier transform).
				for (UInt32 n = 0; n < kFrames; n++) {
					double x = output[n] / 32768.0;
					sum += x * x;
					toneCos += x * std::cos(outPhase);
					toneSin += x * std::sin(outPhase);
					outPhase = std::fmod(outPhase + step, 2 * M_PI);
				}
				if (++blocks == 100) {
					double count = blocks * kFrames;
					_playoutRMS = std::sqrt(sum / count);
					// A sine of amplitude A correlates to A/2 per sample: its RMS is
					// A/sqrt(2) = sqrt(2) * |correlation| / count.
					_playoutToneRMS = std::sqrt(2.0) * std::hypot(toneCos, toneSin) / count;
					sum = toneCos = toneSin = 0;
					blocks = 0;
				}
			}
			stamp.mSampleTime += kFrames;
			next = [next dateByAddingTimeInterval:kFrames / kRate];
			NSTimeInterval wait = next.timeIntervalSinceNow;
			if (wait > 0) {
				[NSThread sleepForTimeInterval:wait];
			} else if (wait < -0.2) {
				next = [NSDate date];  // fell far behind (a loaded machine): start the clock again
			}
		}
	}
}

@end
