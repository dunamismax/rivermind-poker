// Private to the bridge (P8.2): the phone's own audio for table voice.
// See RMPhoneAudioDevice.mm.

#import <Foundation/Foundation.h>

#import "components/audio/RTCAudioDevice.h"

NS_ASSUME_NONNULL_BEGIN

@interface RMSpatialChannel : NSObject
@property(atomic) double gain;
@property(atomic) double pan;
@property(atomic) BOOL paused;
- (void)pushInt16Samples:(const int16_t *)samples
	frames:(size_t)frames
	channels:(size_t)channels
	sampleRate:(int)sampleRate;
@end

@interface RMPhoneAudioDevice : NSObject <RTCAudioDevice>
// hertz 0: the microphone. Above 0, a debug build's and the checks' tone in
// place of the microphone, with the speaker as it is.
- (instancetype)initWithToneHertz:(double)hertz;
// The level of what the microphone (or tone) gave over its last block, 0 to 1;
// 0 while nothing records.
@property(nonatomic, readonly) double inputLevel;
// The RMS of what was played over the last second, all of it, each stereo
// channel, and the tone's part.
@property(nonatomic, readonly) double playoutRMS;
@property(nonatomic, readonly) double playoutLeftRMS;
@property(nonatomic, readonly) double playoutRightRMS;
@property(nonatomic, readonly) double playoutToneRMS;
// A call or another app has the audio: nothing plays or records until it ends.
@property(nonatomic, readonly) BOOL interrupted;
// Called on a queue of the device's own: "interrupted", "resumed", "route",
// "stopped" or "failed: <why>".
@property(atomic, copy, nullable) void (^onEvent)(NSString *event);
// Whether the microphone may be opened at all: NO while the person only
// listens, whatever WebRTC asks for. YES at first.
@property(atomic) BOOL microphoneAllowed;
// Registers a per-consumer mono audio feed mixed into stereo playout with its
// own gain and equal-power pan (-1 left to +1 right).
- (RMSpatialChannel *)addSpatialChannel;
- (void)removeSpatialChannel:(RMSpatialChannel *)channel;
// Try the audio again after an interruption whose end never came (the app came
// back to the front).
- (void)resume;
// Stop playing and recording now, and give the audio back to other apps.
- (void)stop;
@end

NS_ASSUME_NONNULL_END
