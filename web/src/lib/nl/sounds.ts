// The table's sounds (P6.5) and spatialized 3D cardroom foley (P12.5):
// - In 2D mode: a soft sine chime when the guest's turn comes and a brighter one when
//   they win a pot, matching the iPhone app (`TableSounds.swift`) note for note with zero
//   downloaded audio files.
// - In 3D mode: lazily fetches and decodes Phase 11's mono 48 kHz Ogg Opus foley cues
//   from `/3d/audio/<cue>.ogg` (0 bytes downloaded in 2D mode) and routes them through a
//   Web Audio `PannerNode` positioned at each seat's 3D world coordinates with subtle pitch
//   randomization. Both modes strictly honor `preferences.sound`.
//
// A browser lets a page make sound only after a person has touched it, so the context
// is made on the first press or key and resumed on each; a cue before that is silent.

export type Cue = 'turn' | 'win';

export const FOLEY_CUES = [
	'card-deal',
	'card-slide',
	'card-flip',
	'chip-single',
	'chip-stack',
	'chip-shuffle',
	'check-knock',
	'pot-sweep',
	'allin-stinger',
	'showdown-stinger'
] as const;

export type FoleyCue = (typeof FOLEY_CUES)[number];

export type AudioVec3 = readonly [number, number, number];

/** Each 2D cue's notes, in hertz and seconds, played one after another, and its level. */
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

/** Default playback levels for each normalized (-1.0 dBFS) mono foley cue. */
const FOLEY_GAIN: Record<FoleyCue, number> = {
	'card-deal': 0.34,
	'card-slide': 0.28,
	'card-flip': 0.36,
	'chip-single': 0.38,
	'chip-stack': 0.42,
	'chip-shuffle': 0.28,
	'check-knock': 0.42,
	'pot-sweep': 0.4,
	'allin-stinger': 0.44,
	'showdown-stinger': 0.44
};

const RISE = 0.006;

let context: AudioContext | null = null;
let listening = false;
let foleyPrimed = false;
const foleyBuffers = new Map<FoleyCue, AudioBuffer>();
const foleyPending = new Map<FoleyCue, Promise<AudioBuffer | null>>();

function configureListener(ctx: AudioContext): void {
	const listener = ctx.listener;
	if (!listener) return;
	// Hero head position overlooking the table from Place 0 (matches docs/design-3d.md).
	try {
		if ('positionX' in listener) {
			listener.positionX.value = 0;
			listener.positionY.value = 0.72;
			listener.positionZ.value = 1.05;
			listener.forwardX.value = 0;
			listener.forwardY.value = -0.38;
			listener.forwardZ.value = -0.925;
			listener.upX.value = 0;
			listener.upY.value = 1;
			listener.upZ.value = 0;
		} else {
			const legacy = listener as AudioListener & {
				setPosition?: (x: number, y: number, z: number) => void;
				setOrientation?: (
					fx: number,
					fy: number,
					fz: number,
					ux: number,
					uy: number,
					uz: number
				) => void;
			};
			legacy.setPosition?.(0, 0.72, 1.05);
			legacy.setOrientation?.(0, -0.38, -0.925, 0, 1, 0);
		}
	} catch {
		// Some headless audio contexts omit listener setters.
	}
}

function wake(): void {
	try {
		if (!context) {
			context = new AudioContext();
			configureListener(context);
		}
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

/** Play a 2D/chime cue if `on`, and if the page may make sound yet. */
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

async function loadFoleyCue(cue: FoleyCue): Promise<AudioBuffer | null> {
	const cached = foleyBuffers.get(cue);
	if (cached) return cached;
	const existing = foleyPending.get(cue);
	if (existing) return existing;
	if (!context || typeof fetch === 'undefined') return null;

	const ctx = context;
	const task = fetch(`/3d/audio/${cue}.ogg`)
		.then((res) => (res.ok ? res.arrayBuffer() : null))
		.then((buf) => (buf ? ctx.decodeAudioData(buf) : null))
		.then((decoded) => {
			if (decoded) foleyBuffers.set(cue, decoded);
			return decoded;
		})
		.catch(() => null)
		.finally(() => foleyPending.delete(cue));

	foleyPending.set(cue, task);
	return task;
}

/**
 * Lazily warm all 10 spatial 3D foley cues (`35.1 KB` total) — called only when 3D mode mounts.
 */
export function prepareFoley3D(): void {
	if (foleyPrimed || typeof window === 'undefined') return;
	foleyPrimed = true;
	if (!context) wake();
	if (!context) return;
	for (const cue of FOLEY_CUES) void loadFoleyCue(cue);
}

/** Subtle pitch multiplier in [0.95, 1.05] for organic foley variation. */
export function foleyPitchRate(cue: FoleyCue, rand: () => number = Math.random): number {
	// Stingers stay near musical pitch; cards/chips vary naturally.
	if (cue === 'allin-stinger' || cue === 'showdown-stinger') {
		return 0.985 + rand() * 0.03;
	}
	return 0.94 + rand() * 0.12;
}

/**
 * Play a spatialized 3D foley cue at world coordinates `position` (meters, Y-up)
 * through a Web Audio `PannerNode`, honoring `preferences.sound`.
 */
export function playSpatialFoley(
	cue: FoleyCue,
	on: boolean,
	position: AudioVec3 = [0, 0.02, 0],
	gainScale = 1
): void {
	if (!on || !context || context.state !== 'running') return;
	const ctx = context;
	const playBuffer = (buffer: AudioBuffer) => {
		if (ctx.state !== 'running') return;
		const src = ctx.createBufferSource();
		src.buffer = buffer;
		src.playbackRate.value = foleyPitchRate(cue);

		const gain = ctx.createGain();
		gain.gain.value = FOLEY_GAIN[cue] * gainScale;

		if (typeof PannerNode !== 'undefined') {
			const panner = new PannerNode(ctx, {
				panningModel: 'HRTF',
				distanceModel: 'inverse',
				refDistance: 0.95,
				maxDistance: 8,
				rolloffFactor: 0.85,
				positionX: position[0],
				positionY: position[1],
				positionZ: position[2]
			});
			src.connect(gain).connect(panner).connect(ctx.destination);
		} else {
			src.connect(gain).connect(ctx.destination);
		}
		src.start();
	};

	const cached = foleyBuffers.get(cue);
	if (cached) {
		playBuffer(cached);
		return;
	}
	void loadFoleyCue(cue).then((buf) => {
		if (buf && on) playBuffer(buf);
	});
}
