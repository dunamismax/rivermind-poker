// The words and the meter of table voice that the site's panel (NlVoice.svelte), its seats
// (NlSeat.svelte) and the iPhone app's (VoiceWords.swift, P5D.10) both show, held to each
// other by the display fixture (ios-display.spec.ts).
import type { Bitrate } from '../voice/settings.ts';
import type { Quality, SeatVoice } from './voice.svelte.ts';

/** The voice card's word on what voice is, with the 18+ note (Q-10). */
export const VOICE_ABOUT =
	'Talk with the people at this table. Voice is end-to-end encrypted: not even this site can listen, and nothing is recorded. Voice is for adults (18+).';

export const VOICE_RECONNECTING = 'Voice was cut off. Coming back…';

export const VOICE_CODE_HINT =
	'Voice code. Read it aloud: everyone here should see the same four words.';

export const VOICE_STRANGERS =
	'Someone who is not seated at this table is in the voice group. Your microphone is off until they are gone.';

/** A speaking suspension (P4C.8), with its end as the screen writes a time. */
export const silencedText = (until: string): string =>
	`Other players reported what was said in voice, so nobody hears your microphone until ${until}. You can still listen.`;

export const QUALITY_TEXT: Record<Quality, string> = {
	good: 'Good connection',
	fair: 'Fair connection',
	poor: 'Poor connection'
};

export const BITRATE_TEXT: Record<Bitrate, string> = {
	32000: 'Saver (32 kbps)',
	64000: 'Standard (64 kbps)',
	96000: 'High (96 kbps)'
};

/** What a seat says of its person's place in voice. */
export const SEAT_VOICE_TEXT: Record<SeatVoice['state'], string> = {
	talking: 'In voice',
	muted: 'Muted',
	deafened: 'Deafened',
	listening: 'Listening only',
	out: 'Not in voice'
};

/** A seat's voice, in words: its state, and whether they speak and whether you muted them. */
export const seatVoiceText = (voice: Pick<SeatVoice, 'state' | 'speaking' | 'mutedByMe'>): string =>
	`${SEAT_VOICE_TEXT[voice.state]}${voice.speaking ? ', speaking' : ''}${voice.mutedByMe ? ', muted by you' : ''}`;

/** The input meter's lamps. */
export const LEVEL_SEGMENTS = 12;

/** How many of the lamps a level lights: on a scale of decibels, from -60 dB to 0. */
export const litSegments = (level: number): number =>
	level > 0
		? Math.max(
				0,
				Math.min(LEVEL_SEGMENTS, Math.round(((20 * Math.log10(level) + 60) / 60) * LEVEL_SEGMENTS))
			)
		: 0;
