// The table's sounds (P6.5): a soft chime when the guest's turn comes and a brighter
// one when they win a pot, the iPhone app's (`TableSounds.swift`) note for note. They
// are drawn with Web Audio, a few sine notes with a short rise and an exponential fall,
// so the site ships no recording. The settings' “Sounds” is their mute.
//
// A browser lets a page make sound only after a person has touched it, so the context
// is made on the first press or key and resumed on each; a cue before that is silent.

export type Cue = 'turn' | 'win';

/** Each cue's notes, in hertz and seconds, played one after another, and its level. */
export const CUES: Record<Cue, { notes: [number, number][]; level: number }> = {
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

/** Play a cue if `on`, and if the page may make sound yet. */
export function play(cue: Cue, on: boolean): void {
	if (!on || !context || context.state !== 'running') return;
	const { notes, level } = CUES[cue];
	let at = context.currentTime + 0.01;
	for (const [hz, seconds] of notes) {
		const tone = context.createOscillator();
		const gain = context.createGain();
		tone.frequency.value = hz;
		gain.gain.setValueAtTime(0, at);
		gain.gain.linearRampToValueAtTime(level, at + RISE);
		// The app's fall, e^(-3.5 t / length), as a time constant.
		gain.gain.setTargetAtTime(0, at + RISE, seconds / 3.5);
		tone.connect(gain).connect(context.destination);
		tone.start(at);
		tone.stop(at + seconds + 0.02);
		at += seconds;
	}
}
