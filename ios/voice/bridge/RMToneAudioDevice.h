// Private to the bridge (P8.2): a test tone in place of the phone's audio.
// See RMToneAudioDevice.mm.

#import <Foundation/Foundation.h>

#import "components/audio/RTCAudioDevice.h"

NS_ASSUME_NONNULL_BEGIN

@interface RMToneAudioDevice : NSObject <RTCAudioDevice>
- (instancetype)initWithHertz:(double)hertz;
// The RMS of what was played over the last second, all of it and the tone's part.
@property(nonatomic, readonly) double playoutRMS;
@property(nonatomic, readonly) double playoutToneRMS;
// Whether the tone is recorded at all (the phone device's microphoneAllowed).
@property(atomic) BOOL microphoneAllowed;
@end

NS_ASSUME_NONNULL_END
