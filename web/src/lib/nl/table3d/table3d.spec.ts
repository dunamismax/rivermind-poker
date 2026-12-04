import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { CARD_BACKS } from '../../card-assets.ts';
import type { Suit } from '../../protocol-v2.ts';
import { FOLEY_CUES, foleyPitchRate, playSpatialFoley } from '../sounds.ts';
import {
	dampScalar,
	dampVec3,
	isSoftwareRendererName,
	slowFrameCooldownMs,
	stepCardTween,
	stepChipArc,
	stepSpring,
	type CardPose,
	type CardTween
} from './animator3d.ts';
import { backUvFor, cardAtlasKey, faceUvFor, type CardsAtlasJson } from './atlas3d.ts';
import { CHIP_PALETTE, decomposeAmountToTiers, layoutChipCluster } from './chips3d.ts';
import {
	BOARD_POSITIONS,
	CAMERA_PRESETS,
	POT_POSITIONS,
	autoCameraPreset,
	framedCameraForAspect,
	seatAnchorFor,
	seatAnchors3D,
	seatAudioPosition
} from './layout3d.ts';

const ATLAS_PATH = resolve(import.meta.dirname, '../../../../static/3d/textures/cards-atlas.json');
const ATLAS = JSON.parse(readFileSync(ATLAS_PATH, 'utf8')) as CardsAtlasJson;

describe('3D table layout (P12.2)', () => {
	it('places Hero at Place 0 (0, +0.55) for every table size 2..9 and rotates via placeOf', () => {
		for (let count = 2; count <= 9; count++) {
			const anchors = seatAnchors3D(count);
			expect(anchors).toHaveLength(count);
			expect(anchors[0].railPos[0]).toBeCloseTo(0, 5);
			expect(anchors[0].railPos[2]).toBeCloseTo(0.55, 5);
			expect(anchors[0].yaw).toBeCloseTo(0, 5);

			// Rotating seat `anchor` puts that seat at Place 0
			const rotated = seatAnchorFor(count - 1, count - 1, count);
			expect(rotated.place).toBe(0);
			expect(rotated.railPos[2]).toBeCloseTo(0.55, 5);

			// Every card and bet anchor rests cleanly on the felt surface (Y >= 0, inside betting oval)
			for (const a of anchors) {
				expect(Math.abs(a.cardsPos[0])).toBeLessThanOrEqual(0.95);
				expect(Math.abs(a.cardsPos[2])).toBeLessThanOrEqual(0.38);
				expect(Math.abs(a.betPos[0])).toBeLessThanOrEqual(0.76);
				expect(Math.abs(a.betPos[2])).toBeLessThanOrEqual(0.265);
			}
		}
		expect(() => seatAnchors3D(1)).toThrow(RangeError);
		expect(() => seatAnchors3D(10)).toThrow(RangeError);
	});

	it('matches canonical board and pot anchors and camera preset priority', () => {
		expect(BOARD_POSITIONS).toHaveLength(5);
		expect(BOARD_POSITIONS[2]).toEqual([0, 0.0008, -0.025]);
		expect(POT_POSITIONS[0]).toEqual([0, 0, -0.145]);

		expect(
			autoCameraPreset({
				seatCount: 6,
				street: 'pre-flop',
				isRunout: false,
				isShowdown: false,
				isPeeking: true
			})
		).toBe('peek');
		expect(
			autoCameraPreset({
				seatCount: 9,
				street: 'turn',
				isRunout: true,
				isShowdown: false,
				isPeeking: false
			})
		).toBe('showdown');
		expect(
			autoCameraPreset({
				seatCount: 9,
				street: 'flop',
				isRunout: false,
				isShowdown: false,
				isPeeking: false
			})
		).toBe('wide9');
		expect(
			autoCameraPreset({
				seatCount: 6,
				street: 'river',
				isRunout: false,
				isShowdown: false,
				isPeeking: false
			})
		).toBe('river');

		// Portrait mobile pulls camera back cleanly
		const wide = framedCameraForAspect(CAMERA_PRESETS.hero, 1.6);
		const tall = framedCameraForAspect(CAMERA_PRESETS.hero, 0.6);
		expect(tall.position[2]).toBeGreaterThan(wide.position[2]);
		expect(tall.fov).toBeGreaterThan(wide.fov);

		// Spatial audio coordinate matches seat rail
		expect(seatAudioPosition(0, 0, 2)).toEqual(seatAnchors3D(2)[0].railPos);
	});
});

describe('3D FeltPrep card atlas lookup (P12.2)', () => {
	it('maps all 52 cards and 3 lattice backs to valid KTX2 UV rects', () => {
		const suits: Suit[] = ['spades', 'hearts', 'diamonds', 'clubs'];
		const seen = new Set<string>();
		for (const suit of suits) {
			for (let rank = 2; rank <= 14; rank++) {
				const card = { rank, suit };
				const key = cardAtlasKey(card);
				expect(ATLAS.faces.cards[key]).toBeDefined();
				const [u0, v0, us, vs] = faceUvFor(ATLAS, card);
				expect(u0).toBeGreaterThanOrEqual(0);
				expect(v0).toBeGreaterThanOrEqual(0);
				expect(u0 + us).toBeLessThanOrEqual(1.0001);
				expect(v0 + vs).toBeLessThanOrEqual(1.0001);
				expect(us).toBeGreaterThan(0.05);
				expect(vs).toBeGreaterThan(0.1);
				seen.add(`${u0.toFixed(4)},${v0.toFixed(4)}`);
			}
		}
		expect(seen.size).toBe(52);

		for (const back of CARD_BACKS) {
			const [u0, v0, us, vs] = backUvFor(ATLAS, back);
			expect(us).toBeGreaterThan(0.15);
			expect(vs).toBeGreaterThan(0.4);
			expect(u0 + us).toBeLessThanOrEqual(1.0001);
			expect(v0 + vs).toBeLessThanOrEqual(1.0001);
		}
	});
});

describe('3D clay chip decomposition and stack layout (P12.2)', () => {
	it('defines all 7 casino tiers and decomposes stacks cleanly within capacity', () => {
		expect(Object.keys(CHIP_PALETTE)).toHaveLength(7);
		expect(decomposeAmountToTiers(0, 100, 20)).toEqual([]);
		expect(decomposeAmountToTiers(1, 100, 20)).toEqual(['white']);
		const bigStack = decomposeAmountToTiers(25_000, 100, 24);
		expect(bigStack.length).toBeGreaterThan(0);
		expect(bigStack.length).toBeLessThanOrEqual(24);
		expect(bigStack[0]).toBe('gold');

		const placements = layoutChipCluster({
			amount: 5400,
			bigBlind: 100,
			originX: 0.12,
			originZ: 0.35,
			yaw: 0,
			maxChips: 24,
			maxPerColumn: 10,
			seed: 42
		});
		expect(placements.length).toBeGreaterThan(0);
		expect(placements[0].y).toBe(0);
		for (const p of placements) {
			expect(p.y).toBeGreaterThanOrEqual(0);
			expect(Math.hypot(p.x - 0.12, p.z - 0.35)).toBeLessThan(0.08);
		}
	});
});

describe('3D spline & spring animator (P12.3)', () => {
	const from: CardPose = {
		x: 0,
		y: 0.04,
		z: -0.32,
		rx: Math.PI,
		ry: 0,
		rz: 0,
		dealBend: 0,
		peekLift: 0
	};
	const to: CardPose = { x: 0, y: 0.001, z: 0.35, rx: 0, ry: 0.1, rz: 0, dealBend: 0, peekLift: 0 };

	it('honors normal, fast (2x), and off (instant snap) motion factors', () => {
		const instant: CardTween = {
			from,
			to,
			elapsed: 0,
			delay: 0.2,
			duration: 0.4,
			arcHeight: 0.06,
			peakBend: 0.7,
			flipFlip: true
		};
		const snapped = stepCardTween(instant, 0.016, 0);
		expect(snapped.done).toBe(true);
		expect(snapped.pose).toEqual(to);

		// Step in realistic 50ms frames (dt is clamped to 50ms per frame to guard tab switches)
		const normal: CardTween = { ...instant, elapsed: 0, delay: 0 };
		let mid = stepCardTween(normal, 0.05, 1);
		for (let i = 0; i < 3; i++) mid = stepCardTween(normal, 0.05, 1);
		expect(mid.done).toBe(false);
		expect(mid.pose.y).toBeGreaterThan(to.y + 0.05);
		expect(mid.pose.dealBend).toBeCloseTo(0.7, 2);

		const fast: CardTween = { ...instant, elapsed: 0, delay: 0 };
		let doneFast = stepCardTween(fast, 0.05, 0.5);
		for (let i = 0; i < 3; i++) doneFast = stepCardTween(fast, 0.05, 0.5);
		expect(doneFast.done).toBe(true);
	});

	it('steps critically damped springs, chip arcs, and camera dampeners safely', () => {
		const sp = { value: 0, velocity: 0, target: 1 };
		expect(stepSpring(sp, 0.016, 16, 0)).toBe(1);
		sp.value = 0;
		for (let i = 0; i < 40; i++) stepSpring(sp, 0.016, 16, 1);
		expect(sp.value).toBeCloseTo(1, 2);

		const arc = {
			from: [0, 0, 0] as const,
			to: [0.3, 0, -0.2] as const,
			elapsed: 0,
			delay: 0,
			duration: 0.3,
			arcHeight: 0.05,
			tier: 'red' as const,
			spin: Math.PI
		};
		let midArc = stepChipArc(arc, 0.05, 1);
		for (let i = 0; i < 2; i++) midArc = stepChipArc(arc, 0.05, 1);
		expect(midArc.active).toBe(true);
		expect(midArc.pos[1]).toBeGreaterThan(0.045);
		let endArc = stepChipArc(arc, 0.05, 1);
		for (let i = 0; i < 4; i++) endArc = stepChipArc(arc, 0.05, 1);
		expect(endArc.done).toBe(true);

		const vec: [number, number, number] = [0, 0, 0];
		dampVec3(vec, [1, 2, 3], 6, 0.016, 0);
		expect(vec).toEqual([1, 2, 3]);
		expect(dampScalar(0, 10, 6, 0.016, 0)).toBe(10);
	});
});

describe('3D spatial foley helpers (P12.5)', () => {
	it('covers all 10 Phase 11 cues with subtle pitch randomization and safe Node no-op', () => {
		expect(FOLEY_CUES).toHaveLength(10);
		for (const cue of FOLEY_CUES) {
			const low = foleyPitchRate(cue, () => 0);
			const high = foleyPitchRate(cue, () => 1);
			expect(low).toBeGreaterThanOrEqual(0.93);
			expect(high).toBeLessThanOrEqual(1.07);
			expect(high).toBeGreaterThan(low);
		}
		// Safe no-op in Node (no AudioContext) and when muted
		expect(() => playSpatialFoley('card-deal', false, [0, 0, 0])).not.toThrow();
		expect(() => playSpatialFoley('chip-stack', true, [0.5, 0, -0.2])).not.toThrow();
	});

	it('detects software WebGL rasterizers and computes non-starving cooldowns for slow frames', () => {
		expect(isSoftwareRendererName('ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device))')).toBe(true);
		expect(isSoftwareRendererName('llvmpipe (LLVM 15.0.7, 256 bits)')).toBe(true);
		expect(isSoftwareRendererName('Apple M4 Max')).toBe(false);
		expect(isSoftwareRendererName(null)).toBe(false);

		expect(slowFrameCooldownMs(8, 16.6)).toBe(0);
		expect(slowFrameCooldownMs(31.9, 33.3)).toBe(0);
		expect(slowFrameCooldownMs(40, 40)).toBe(80);
		expect(slowFrameCooldownMs(10, 120)).toBe(120);
		expect(slowFrameCooldownMs(8, 16.6, true)).toBe(120);
		expect(slowFrameCooldownMs(1200, 1200)).toBe(400);
	});
});
