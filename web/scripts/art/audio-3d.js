// Synthesizes, peak-normalizes (-1.0 dBFS, zero leading silence, mono 48 kHz),
// and encodes all 10 spatial foley audio cues for RiverMind Poker 3D (P11.4).
//
// Outputs:
//   assets-3d/raw/audio/<id>.wav   (mono 48 kHz 16-bit PCM masters)
//   web/static/3d/audio/<id>.ogg   (mono 48 kHz Ogg Opus runtime cues, <= 350 KB total)

import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const REPO = resolve(import.meta.dirname, '../../..');
const RAW_AUDIO = resolve(REPO, 'assets-3d/raw/audio');
const STATIC_AUDIO = resolve(REPO, 'web/static/3d/audio');
const SR = 48000;
const MAX_AUDIO_BYTES = 358400; // 350 KB

function findBin(name) {
	const brew = `/opt/homebrew/bin/${name}`;
	return existsSync(brew) ? brew : name;
}

const SOX = findBin('sox');
const FFMPEG = findBin('ffmpeg');

// Deterministic Mulberry32 PRNG so audio masters are 100% reproducible
function makeRng(seed) {
	let s = seed >>> 0;
	return () => {
		s = (s + 0x6d2b79f5) >>> 0;
		let t = Math.imul(s ^ (s >>> 15), 1 | s);
		t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

function makeGaussian(rng) {
	return () => {
		const u = Math.max(1e-9, rng());
		const v = rng();
		return Math.sqrt(-2.0 * Math.log(u)) * Math.cos(2.0 * Math.PI * v);
	};
}

// Biquad bandpass filter in-place
function bandpass(input, freq, q) {
	const out = new Float64Array(input.length);
	const w0 = (2 * Math.PI * freq) / SR;
	const alpha = Math.sin(w0) / (2 * q);
	const b0 = alpha;
	const b1 = 0;
	const b2 = -alpha;
	const a0 = 1 + alpha;
	const a1 = -2 * Math.cos(w0);
	const a2 = 1 - alpha;
	let x1 = 0;
	let x2 = 0;
	let y1 = 0;
	let y2 = 0;
	for (let i = 0; i < input.length; i++) {
		const x0 = input[i];
		const y0 = (b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
		out[i] = y0;
		x2 = x1;
		x1 = x0;
		y2 = y1;
		y1 = y0;
	}
	return out;
}

function lowpass(input, freq, q = 0.707) {
	const out = new Float64Array(input.length);
	const w0 = (2 * Math.PI * freq) / SR;
	const cosw = Math.cos(w0);
	const alpha = Math.sin(w0) / (2 * q);
	const b0 = (1 - cosw) / 2;
	const b1 = 1 - cosw;
	const b2 = (1 - cosw) / 2;
	const a0 = 1 + alpha;
	const a1 = -2 * cosw;
	const a2 = 1 - alpha;
	let x1 = 0;
	let x2 = 0;
	let y1 = 0;
	let y2 = 0;
	for (let i = 0; i < input.length; i++) {
		const x0 = input[i];
		const y0 = (b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
		out[i] = y0;
		x2 = x1;
		x1 = x0;
		y2 = y1;
		y1 = y0;
	}
	return out;
}

function addClayChip(buf, startSec, pitchScale, amp, gauss) {
	const start = Math.floor(startSec * SR);
	const len = Math.floor(0.115 * SR);
	const modes = [
		[690 * pitchScale, 55, 0.22],
		[2760 * pitchScale, 42, 0.75],
		[4680 * pitchScale, 52, 0.95],
		[6890 * pitchScale, 68, 0.55],
		[9320 * pitchScale, 88, 0.28]
	];
	for (let i = 0; i < len && start + i < buf.length; i++) {
		const t = i / SR;
		// Crisp ceramic/clay contact transient
		const click = t < 0.0028 ? gauss() * Math.exp(-t * 1400) * 1.15 : 0;
		let ring = 0;
		for (const [f, decay, weight] of modes) {
			ring += Math.sin(2 * Math.PI * f * t) * Math.exp(-t * decay) * weight;
		}
		buf[start + i] += (click + ring * 0.42) * amp;
	}
}

function addKnuckleKnock(buf, startSec, pitchScale, amp, gauss) {
	const start = Math.floor(startSec * SR);
	const len = Math.floor(0.125 * SR);
	const modes = [
		[138 * pitchScale, 36, 1.0],
		[278 * pitchScale, 52, 0.62],
		[515 * pitchScale, 78, 0.26]
	];
	for (let i = 0; i < len && start + i < buf.length; i++) {
		const t = i / SR;
		const thump = t < 0.008 ? gauss() * Math.exp(-t * 480) * 0.45 : 0;
		let body = 0;
		for (const [f, decay, weight] of modes) {
			// Pitch drops slightly in first 12ms like a wooden table top
			const fInst = f * (1 + 0.14 * Math.exp(-t * 120));
			body += Math.sin(2 * Math.PI * fInst * t) * Math.exp(-t * decay) * weight;
		}
		buf[start + i] += (thump + body * 0.7) * amp;
	}
}

function synthCardDeal(rng) {
	const gauss = makeGaussian(rng);
	const len = Math.floor(0.145 * SR);
	const noise = new Float64Array(len);
	for (let i = 0; i < len; i++) noise[i] = gauss();
	const hi = bandpass(noise, 3400, 1.8);
	const mid = bandpass(noise, 1450, 1.2);
	const out = new Float64Array(len);
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		// Crisp card edge flick + airy whoosh
		const snapEnv = Math.exp(-t * 260) * (1 - Math.exp(-t * 4000));
		const whooshEnv = Math.pow(Math.sin(Math.min(1, t / 0.135) * Math.PI), 1.4) * Math.exp(-t * 10);
		out[i] = hi[i] * (0.9 * snapEnv + 0.35 * whooshEnv) + mid[i] * (0.75 * whooshEnv);
	}
	return out;
}

function synthCardSlide(rng) {
	const gauss = makeGaussian(rng);
	const len = Math.floor(0.185 * SR);
	const noise = new Float64Array(len);
	for (let i = 0; i < len; i++) noise[i] = gauss();
	const feltLow = bandpass(noise, 820, 1.1);
	const feltHi = bandpass(noise, 2450, 1.6);
	const out = new Float64Array(len);
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		const env = Math.sin(Math.min(1, t / 0.18) * Math.PI) * Math.exp(-t * 4.5);
		out[i] = (feltLow[i] * 0.65 + feltHi[i] * 0.45) * env;
	}
	return out;
}

function synthCardFlip(rng) {
	const gauss = makeGaussian(rng);
	const len = Math.floor(0.135 * SR);
	const noise = new Float64Array(len);
	for (let i = 0; i < len; i++) noise[i] = gauss();
	const snap = bandpass(noise, 4200, 1.7);
	const body = bandpass(noise, 1150, 1.3);
	const out = new Float64Array(len);
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		const e1 = Math.exp(-t * 320);
		const e2 = t > 0.022 ? Math.exp(-(t - 0.022) * 48) * (1 - Math.exp(-(t - 0.022) * 900)) : 0;
		const paperTone = Math.sin(2 * Math.PI * 390 * t) * Math.exp(-t * 110) * 0.18;
		out[i] = snap[i] * (0.95 * e1 + 0.35 * e2) + body[i] * (0.55 * e1 + 0.65 * e2) + paperTone;
	}
	return out;
}

function synthChipSingle(rng) {
	const gauss = makeGaussian(rng);
	const buf = new Float64Array(Math.floor(0.12 * SR));
	addClayChip(buf, 0.0, 1.0, 1.0, gauss);
	return buf;
}

function synthChipStack(rng) {
	const gauss = makeGaussian(rng);
	const buf = new Float64Array(Math.floor(0.245 * SR));
	const hits = [
		[0.0, 0.96, 0.85],
		[0.019, 1.03, 0.95],
		[0.042, 0.98, 0.8],
		[0.071, 1.05, 0.72],
		[0.105, 0.99, 0.6]
	];
	for (const [t, p, a] of hits) {
		addClayChip(buf, t, p, a, gauss);
	}
	return buf;
}

function synthChipShuffle(rng) {
	const gauss = makeGaussian(rng);
	const buf = new Float64Array(Math.floor(0.42 * SR));
	for (let k = 0; k < 12; k++) {
		const t = k * 0.021 + (rng() - 0.5) * 0.004;
		const p = 0.94 + rng() * 0.14;
		const a = 0.45 + 0.45 * Math.sin((k / 11) * Math.PI);
		addClayChip(buf, Math.max(0, t), p, a, gauss);
	}
	// Final crisp settle clack
	addClayChip(buf, 0.295, 1.01, 0.92, gauss);
	return buf;
}

function synthCheckKnock(rng) {
	const gauss = makeGaussian(rng);
	const buf = new Float64Array(Math.floor(0.265 * SR));
	addKnuckleKnock(buf, 0.0, 1.0, 1.0, gauss);
	addKnuckleKnock(buf, 0.118, 1.04, 0.88, gauss);
	return buf;
}

function synthPotSweep(rng) {
	const gauss = makeGaussian(rng);
	const len = Math.floor(0.48 * SR);
	const buf = new Float64Array(len);
	const noise = new Float64Array(len);
	for (let i = 0; i < len; i++) noise[i] = gauss();
	const brush = bandpass(noise, 1180, 0.95);
	const shimmer = bandpass(noise, 3100, 1.5);
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		const env = Math.pow(Math.sin(Math.min(1, t / 0.46) * Math.PI), 1.15);
		buf[i] += (brush[i] * 0.42 + shimmer[i] * 0.18) * env;
	}
	for (let k = 0; k < 9; k++) {
		const t = 0.025 + k * 0.038 + rng() * 0.012;
		const p = 0.92 + rng() * 0.16;
		const a = 0.32 + 0.35 * Math.sin((k / 8) * Math.PI);
		addClayChip(buf, t, p, a, gauss);
	}
	return buf;
}

function synthAllinStinger() {
	const len = Math.floor(0.68 * SR);
	const buf = new Float64Array(len);
	// Warm moody cardroom bass resonance (D2 + A2 + muted brass D4/A4)
	const freqs = [
		[73.42, 4.2, 0.85],
		[110.0, 4.8, 0.55],
		[146.83, 5.5, 0.35],
		[293.66, 6.5, 0.22],
		[440.0, 7.2, 0.14]
	];
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		const attack = 1 - Math.exp(-t * 95);
		let s = 0;
		for (const [f, decay, w] of freqs) {
			s += Math.sin(2 * Math.PI * f * t) * Math.exp(-t * decay) * w;
		}
		buf[i] = s * attack;
	}
	return lowpass(buf, 1800, 0.7);
}

function synthShowdownStinger() {
	const len = Math.floor(0.78 * SR);
	const buf = new Float64Array(len);
	// Warm cardroom Cmaj9 soft arpeggio (C4, E4, G4, B4, D5)
	const notes = [
		[261.63, 0.0, 0.65],
		[329.63, 0.018, 0.55],
		[392.0, 0.036, 0.5],
		[493.88, 0.054, 0.38],
		[587.33, 0.072, 0.32]
	];
	for (let i = 0; i < len; i++) {
		const t = i / SR;
		let s = 0;
		for (const [f, onset, w] of notes) {
			if (t < onset) continue;
			const dt = t - onset;
			const env = (1 - Math.exp(-dt * 120)) * Math.exp(-dt * 3.8);
			// Warm Rhodes-like fundamental + soft 2nd harmonic
			s +=
				(Math.sin(2 * Math.PI * f * dt) +
					0.22 * Math.sin(2 * Math.PI * f * 2 * dt) * Math.exp(-dt * 6)) *
				env *
				w;
		}
		buf[i] = s;
	}
	return lowpass(buf, 3200, 0.7);
}

function writeWav16(samples, outPath) {
	// Pre-normalize raw float buffer to -1.5 dBFS before sox pass to prevent clipping
	let peak = 0;
	for (let i = 0; i < samples.length; i++) {
		const a = Math.abs(samples[i]);
		if (a > peak) peak = a;
	}
	const gain = peak > 1e-9 ? 0.84 / peak : 1.0;

	const dataBytes = samples.length * 2;
	const header = Buffer.alloc(44);
	header.write('RIFF', 0);
	header.writeUInt32LE(36 + dataBytes, 4);
	header.write('WAVE', 8);
	header.write('fmt ', 12);
	header.writeUInt32LE(16, 16); // PCM chunk size
	header.writeUInt16LE(1, 20); // PCM format
	header.writeUInt16LE(1, 22); // mono
	header.writeUInt32LE(SR, 24);
	header.writeUInt32LE(SR * 2, 28); // byte rate
	header.writeUInt16LE(2, 32); // block align
	header.writeUInt16LE(16, 34); // bits per sample
	header.write('data', 36);
	header.writeUInt32LE(dataBytes, 40);

	const pcm = Buffer.alloc(dataBytes);
	for (let i = 0; i < samples.length; i++) {
		const clamped = Math.max(-1, Math.min(1, samples[i] * gain));
		pcm.writeInt16LE(Math.round(clamped * 32767), i * 2);
	}
	writeFileSync(outPath, Buffer.concat([header, pcm]));
}

const CUES = [
	['card-deal', synthCardDeal, 101],
	['card-slide', synthCardSlide, 102],
	['card-flip', synthCardFlip, 103],
	['chip-single', synthChipSingle, 104],
	['chip-stack', synthChipStack, 105],
	['chip-shuffle', synthChipShuffle, 106],
	['check-knock', synthCheckKnock, 107],
	['pot-sweep', synthPotSweep, 108],
	['allin-stinger', synthAllinStinger, 109],
	['showdown-stinger', synthShowdownStinger, 110]
];

function main() {
	mkdirSync(RAW_AUDIO, { recursive: true });
	mkdirSync(STATIC_AUDIO, { recursive: true });

	let totalBytes = 0;
	for (const [id, synthFn, seed] of CUES) {
		const tmpWav = resolve(RAW_AUDIO, `.${id}.tmp.wav`);
		const masterWav = resolve(RAW_AUDIO, `${id}.wav`);
		const outOgg = resolve(STATIC_AUDIO, `${id}.ogg`);

		const samples = synthFn(makeRng(seed));
		writeWav16(samples, tmpWav);

		// Trim leading silence cleanly, add 4ms fade-out, peak-normalize to -1.0 dBFS, mono 48 kHz
		execFileSync(
			SOX,
			[
				tmpWav,
				'-c',
				'1',
				'-r',
				String(SR),
				masterWav,
				'silence',
				'1',
				'0.001',
				'0.2%',
				'reverse',
				'silence',
				'1',
				'0.005',
				'0.1%',
				'fade',
				't',
				'0.006',
				'reverse',
				'gain',
				'-n',
				'-1.0'
			],
			{ stdio: ['ignore', 'ignore', 'inherit'] }
		);
		unlinkSync(tmpWav);

		// Encode to mono 48 kHz Ogg Opus
		execFileSync(
			FFMPEG,
			[
				'-y',
				'-loglevel',
				'error',
				'-i',
				masterWav,
				'-c:a',
				'libopus',
				'-b:a',
				'64k',
				'-vbr',
				'on',
				'-compression_level',
				'10',
				'-application',
				'audio',
				'-ac',
				'1',
				'-ar',
				String(SR),
				outOgg
			],
			{ stdio: ['ignore', 'ignore', 'inherit'] }
		);

		const bytes = statSync(outOgg).size;
		totalBytes += bytes;
		console.log(
			`  ${id.padEnd(18)} ${String(bytes).padStart(6)} B  (${masterWav.split('/').pop()} -> ${id}.ogg)`
		);
	}

	console.log(
		`Total 3D audio payload: ${totalBytes} B (${(totalBytes / 1024).toFixed(1)} KB / 350.0 KB budget)`
	);
	if (totalBytes > MAX_AUDIO_BYTES) {
		throw new Error(`Audio payload ${totalBytes} exceeds ${MAX_AUDIO_BYTES} byte budget`);
	}
}

main();
