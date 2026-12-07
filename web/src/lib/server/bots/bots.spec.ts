// Shared RNG (`PythonRandom`), `chenScore`, native addon discovery (`native.ts`),
// and Rust-backed simple bot wrappers (`P17.1`, D-32(4)).

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { cards } from '../../engine/cards.ts';
import { Action, apply, handConfig, startHand, type HandState } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import {
	CallingStationPolicy,
	HeuristicPolicy,
	HeuristicV1Policy,
	MinBetPolicy,
	RandomPolicy,
	ShovePolicy
} from './champions.ts';
import { nativeBot, nativeCoach, nativeMap, resolveNativePath } from './native.ts';
import { chenScore, PythonRandom } from './rng.ts';

const DECK = Array.from({ length: 52 }, (_, c) => c);

function hand(stack = 10_000, blinds: [number, number] = [50, 100], button = 0): HandState {
	return startHand(handConfig(...blinds), [stack, stack], button, { deck: DECK });
}

describe("Python's random.Random", () => {
	it('matches CPython for a seed', () => {
		const r = new PythonRandom(5);
		expect([r.random(), r.random()]).toEqual([0.6229016948897019, 0.7417869892607294]);
		expect([r.randint(1, 10 ** 12), r.randint(1, 10 ** 12)]).toEqual([759329574456, 927465761771]);
		expect(r.getrandbits(53)).toBe(5872980113096233);
	});

	it('seeds with 64-bit values and repeats', () => {
		const a = new PythonRandom(2n ** 64n - 1n);
		const b = new PythonRandom(2n ** 64n - 1n);
		const draws = Array.from({ length: 500 }, () => a.below(7));
		expect(draws).toEqual(Array.from({ length: 500 }, () => b.below(7)));
		expect(new Set(draws)).toEqual(new Set([0, 1, 2, 3, 4, 5, 6]));
		expect(() => a.below(0)).toThrow(RangeError);
		expect(() => new PythonRandom(0.5)).toThrow(RangeError);
	});
});

describe('native addon discovery & Rust-backed simple bots (P17.1)', () => {
	let dir: string;
	beforeAll(() => {
		dir = mkdtempSync(join(tmpdir(), 'rivermind-bots-'));
	});
	afterAll(() => rmSync(dir, { recursive: true, force: true }));

	it('auto-discovers rivermind.node and honors explicit RIVERMIND_NATIVE overrides', () => {
		expect(resolveNativePath()).not.toBeNull();
		expect(nativeMap()).not.toBeNull();
		expect(nativeBot()).not.toBeNull();
		expect(nativeCoach()).not.toBeNull();
		// Explicit empty string disables lookup; invalid path fails loudly.
		expect(nativeMap({ RIVERMIND_NATIVE: '' })).toBeNull();
		expect(() => nativeMap({ RIVERMIND_NATIVE: join(dir, 'no-addon.node') })).toThrow(
			/RIVERMIND_NATIVE/
		);
		// Synthetic env objects without RIVERMIND_NATIVE inherit process.env.RIVERMIND_NATIVE
		// (e.g. CI downloading rivermind.node to $RUNNER_TEMP), while explicit "" still disables it.
		const saved = process.env.RIVERMIND_NATIVE;
		try {
			process.env.RIVERMIND_NATIVE = '/tmp/synthetic-rivermind.node';
			expect(resolveNativePath({})).toBe('/tmp/synthetic-rivermind.node');
			expect(resolveNativePath({ RIVERMIND_NATIVE: '' })).toBeNull();
		} finally {
			if (saved === undefined) delete process.env.RIVERMIND_NATIVE;
			else process.env.RIVERMIND_NATIVE = saved;
		}
	});

	it('scores preflop hands as Chen does', () => {
		const scores = ['AsAh', '7c2d', 'KsQs', 'Td9d', '5h4h', 'Ac2c', 'JcTd', '2s2h'].map((h) =>
			chenScore(cards(h) as [number, number])
		);
		expect(scores).toEqual([20, -1, 10, 8, 6, 7, 7, 5]);
	});

	it('serves all six simple bots cleanly through Rust ServedBot', async () => {
		const rng = new PythonRandom(3);
		const called = apply(hand(), Action.call());

		const random = new RandomPolicy();
		for (let i = 0; i < 40; i++) {
			const action = await random.act(seatView(called, 1), rng);
			expect(action.kind).not.toBe('fold');
			apply(called, action);
		}

		expect(await new CallingStationPolicy().act(seatView(hand(), 0))).toEqual(Action.call());
		expect((await new MinBetPolicy().act(seatView(hand(), 0))).kind).toBe('raise');
		expect((await new ShovePolicy().act(seatView(hand(), 0))).amount).toBe(10_000);
		expect(['fold', 'call', 'raise']).toContain(
			(await new HeuristicPolicy().act(seatView(hand(), 0), rng)).kind
		);
		expect(['fold', 'call', 'raise']).toContain(
			(await new HeuristicV1Policy().act(seatView(hand(), 0), rng)).kind
		);
	});
});
