// The table's sounds (P6.5, expanded in P13.2): synthesized Web Audio cues with zero
// external audio assets. Turn and win keep the iPhone app's (`TableSounds.swift`) notes
// note for note; P13.2 adds distinct cues for deal, check, chip/bet, fold, all-in,
// low-clock tick and blind level-up, scaled by a continuous volume slider (0..1).
//
// A browser lets a page make sound only after a person has touched it, so the context
// is made on the first press or key and resumed on each; a cue before that is silent.

import type { TableEvent } from '../protocol-v2.ts';

export type Cue =
	'turn' | 'win' | 'deal' | 'check' | 'chip' | 'fold' | 'all_in' | 'tick' | 'level_up';

export interface CueSpec {
	/** Notes in [frequency Hz, duration seconds], played one after another. */
	notes: [number, number][];
	/** Base gain level at full volume (1.0). */
	level: number;
	/** Oscillator waveform (defaults to 'sine'). */
	wave?: OscillatorType;
}

/** Each cue's notes, in hertz and seconds, played one after another, and its base level. */
export const CUES: Record<Cue, CueSpec> = {
	turn: {
		notes: [
			[659.26, 0.09],
			[987.77, 0.16]
		],
		level: 0.22
	},
	win: {
		notes: [
			[523.25, 0.08],
			[659.26, 0.08],
			[783.99, 0.2]
		],
		level: 0.2
	},
	deal: {
		notes: [
			[260, 0.035],
			[340, 0.03]
		],
		level: 0.11,
		wave: 'triangle'
	},
	check: {
		notes: [
			[175, 0.04],
			[150, 0.045]
		],
		level: 0.16,
		wave: 'triangle'
	},
	chip: {
		notes: [
			[1680, 0.035],
			[2320, 0.045]
		],
		level: 0.13
	},
	fold: {
		notes: [
			[310, 0.05],
			[210, 0.07]
		],
		level: 0.11
	},
	all_in: {
		notes: [
			[392, 0.07],
			[523.25, 0.07],
			[659.26, 0.09],
			[783.99, 0.18]
		],
		level: 0.22,
		wave: 'triangle'
	},
	tick: {
		notes: [[1046.5, 0.035]],
		level: 0.14
	},
	level_up: {
		notes: [
			[587.33, 0.08],
			[739.99, 0.08],
			[880, 0.18]
		],
		level: 0.2
	}
};

const RISE = 0.006;

let context: AudioContext | null = null;
let listening = false;

function wake(): void {
	try {
		context ??= new AudioContext();
		if (context.state === 'suspended') void context.resume().catch(() => {});
	} catch {
		// No Web Audio here: the table plays on in silence.
	}
}

/** Make sound possible from the next press or key on; call once the page is up. */
export function prepareSounds(): void {
	if (listening || typeof window === 'undefined' || typeof AudioContext === 'undefined') return;
	listening = true;
	window.addEventListener('pointerdown', wake, { capture: true, passive: true });
	window.addEventListener('keydown', wake, { capture: true });
}

/** Clamp a sound volume into [0, 1]. */
export function clampVolume(volume: number): number {
	return Number.isFinite(volume) ? Math.max(0, Math.min(1, volume)) : 1;
}

/**
 * Pick at most one salient sound cue from a batch of newly received table events so
 * rapid multi-bot turns never overlap into noise (P13.2).
 */
export function cueForEvents(events: readonly TableEvent[]): Cue | null {
	const PRIORITY: Record<Cue, number> = {
		level_up: 6,
		all_in: 5,
		deal: 4,
		chip: 3,
		check: 2,
		fold: 1,
		turn: 0,
		win: 0,
		tick: 0
	};
	let best: Cue | null = null;
	const consider = (cue: Cue) => {
		if (best === null || PRIORITY[cue] > PRIORITY[best]) best = cue;
	};
	for (const event of events) {
		if (event.kind === 'level') {
			consider('level_up');
		} else if (event.kind === 'hand_started' || event.kind === 'board') {
			consider('deal');
		} else if (event.kind === 'action') {
			if (event.all_in) consider('all_in');
			else if (event.action === 'check') consider('check');
			else if (event.action === 'fold') consider('fold');
			else if (event.action === 'call' || event.action === 'bet' || event.action === 'raise') {
				consider('chip');
			}
		}
	}
	return best;
}

/** Play a cue if `on`, volume > 0, and the page may make sound yet. */
export function play(cue: Cue, on: boolean, volume = 1): void {
	const gainScale = clampVolume(volume);
	if (!on || gainScale <= 0 || !context || context.state !== 'running') return;
	const { notes, level, wave } = CUES[cue];
	const peak = level * gainScale;
	let at = context.currentTime + 0.01;
	for (const [hz, seconds] of notes) {
		const tone = context.createOscillator();
		const gain = context.createGain();
		if (wave) tone.type = wave;
		tone.frequency.value = hz;
		gain.gain.setValueAtTime(0, at);
		gain.gain.linearRampToValueAtTime(peak, at + RISE);
		// The app's fall, e^(-3.5 t / length), as a time constant.
		gain.gain.setTargetAtTime(0, at + RISE, seconds / 3.5);
		tone.connect(gain).connect(context.destination);
		tone.start(at);
		tone.stop(at + seconds + 0.02);
		at += seconds;
	}
}
