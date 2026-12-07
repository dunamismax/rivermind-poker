import { describe, expect, it } from 'vitest';
import { boardBeforeRunout, RUNOUT_BEAT, runoutSteps } from '../../engine/runout.ts';
import { PythonRandom } from '../bots/rng.ts';
import { Action, apply } from '../engine/state.ts';
import { checkDown, deal, play } from '../engine/testing.ts';
import {
	botSpan,
	botWaitFor,
	decisionEntropy,
	entropyBotSpan,
	handPauseFor,
	MAX_NATURAL_WAIT,
	MIN_NATURAL_WAIT,
	NATURAL_BOT_PACE,
	NATURAL_HAND_PAUSE,
	normalizedEntropy,
	streetComplexity,
	type BotPace
} from './pace.ts';

const heads = () => deal([10_000, 10_000], 0);

describe('runout steps', () => {
	it('names the streets a runout dealt, by the street of the last action', () => {
		expect(runoutSteps(0, 5)).toEqual([3, 4, 5]);
		expect(runoutSteps('pre-flop', 5)).toEqual([3, 4, 5]);
		expect(runoutSteps('flop', 5)).toEqual([4, 5]);
		expect(runoutSteps(2, 5)).toEqual([5]);
		expect(runoutSteps('river', 5)).toEqual([]);
		expect(runoutSteps(null, 5)).toEqual([3, 4, 5]);
		// A hand that ended by a fold has only the board its betting reached.
		expect(runoutSteps('flop', 3)).toEqual([]);
		expect(runoutSteps('pre-flop', 0)).toEqual([]);
		expect(runoutSteps('showdown', 5)).toEqual([]);
		expect(boardBeforeRunout('pre-flop', 5)).toBe(0);
		expect(boardBeforeRunout('flop', 5)).toBe(3);
		expect(boardBeforeRunout('turn', 5)).toBe(4);
		expect(boardBeforeRunout('river', 5)).toBe(5);
	});
});

describe('the pause between hands', () => {
	it('is flat when given a number', () => {
		expect(handPauseFor(0.4, checkDown(heads()))).toBe(0.4);
		expect(handPauseFor(0, checkDown(heads()))).toBe(0);
	});

	it('is short after a fold and long enough to read after a showdown', () => {
		const folded = play(heads(), 'S0:f');
		expect(folded.result?.showdown).toBe(false);
		expect(handPauseFor(NATURAL_HAND_PAUSE, folded)).toBe(3);
		const shown = checkDown(heads());
		expect(shown.result?.showdown).toBe(true);
		expect(handPauseFor(NATURAL_HAND_PAUSE, shown)).toBe(6.5);
	});

	it('grows with the hands shown, up to a limit', () => {
		let six = deal([10_000, 10_000, 10_000, 10_000, 10_000, 10_000], 0);
		six = checkDown(six);
		const shown = six.result?.shown.length ?? 0;
		expect(shown).toBeGreaterThan(2);
		expect(handPauseFor(NATURAL_HAND_PAUSE, six)).toBe(Math.min(9, 6.5 + 0.75 * (shown - 2)));
		expect(handPauseFor({ ...NATURAL_HAND_PAUSE, perShown: 5 }, six)).toBe(9);
	});

	it('waits out a beat per street of an all-in runout', () => {
		const preflop = play(heads(), 'S0:a S1:c');
		expect(preflop.board).toHaveLength(5);
		expect(handPauseFor(NATURAL_HAND_PAUSE, preflop)).toBeCloseTo(6.5 + 3 * RUNOUT_BEAT);
		let turn = play(heads(), 'S0:c S1:k');
		turn = play(turn, 'S1:k S0:k S1:k S0:a S1:c');
		expect(turn.board).toHaveLength(5);
		expect(handPauseFor(NATURAL_HAND_PAUSE, turn)).toBeCloseTo(6.5 + RUNOUT_BEAT);
	});
});

describe('a bot’s wait', () => {
	const pace: BotPace = {
		quick: [1, 2],
		call: [3, 4],
		bigCall: [5, 6],
		bet: [7, 8],
		allIn: [9, 10]
	};

	it('takes its span from what the bot does', () => {
		const start = heads(); // the button faces 50 more into a pot of 150
		expect(botSpan(pace, start, Action.fold())).toEqual([1, 2]);
		expect(botSpan(pace, start, Action.call())).toEqual([3, 4]);
		expect(botSpan(pace, start, Action.raiseTo(300))).toEqual([7, 8]);
		expect(botSpan(pace, start, Action.raiseTo(10_000))).toEqual([9, 10]);
		const facing = apply(start, Action.raiseTo(1_000)); // 900 more into a pot of 1,100
		expect(botSpan(pace, facing, Action.call())).toEqual([5, 6]);
		const checked = play(start, 'S0:c');
		expect(botSpan(pace, checked, Action.check())).toEqual([1, 2]);
		const shove = play(heads(), 'S0:a');
		expect(botSpan(pace, shove, Action.call())).toEqual([9, 10]);
	});

	it('is drawn within its span, fixed when given a number, and quick for no answer', () => {
		const start = heads();
		expect(botWaitFor(0.05, start, Action.fold(), () => 0.5)).toBe(0.05);
		expect(botWaitFor(pace, start, Action.call(), () => 0)).toBe(3);
		expect(botWaitFor(pace, start, Action.call(), () => 1)).toBe(4);
		expect(botWaitFor(pace, start, Action.call(), () => 0.5)).toBe(3.5);
		expect(botWaitFor(pace, start, null, () => 0)).toBe(1);
	});

	it('keeps the natural pace within a few seconds', () => {
		const spans = Object.values(NATURAL_BOT_PACE) as [number, number][];
		for (const [low, high] of spans) {
			expect(low).toBeGreaterThanOrEqual(0.5);
			expect(high).toBeLessThanOrEqual(3);
			expect(low).toBeLessThan(high);
		}
		expect(NATURAL_BOT_PACE.quick[1]).toBeLessThanOrEqual(1.5);
	});
});

describe('decision-entropy-calibrated pacing (P10.3)', () => {
	it('computes Shannon entropy and normalized entropy cleanly', () => {
		expect(decisionEntropy([])).toBe(0);
		expect(decisionEntropy([1])).toBe(0);
		expect(decisionEntropy([1, 0, 0])).toBe(0);
		expect(decisionEntropy([0.5, 0.5])).toBeCloseTo(Math.LN2, 6);
		expect(decisionEntropy([2, 2, 2])).toBeCloseTo(Math.log(3), 6); // normalizes weights

		expect(normalizedEntropy([1])).toBe(0);
		expect(normalizedEntropy([1, 0, 0])).toBe(0);
		expect(normalizedEntropy([0.5, 0.5])).toBeCloseTo(1, 6);
		expect(normalizedEntropy([1 / 3, 1 / 3, 1 / 3])).toBeCloseTo(1, 6);
		expect(normalizedEntropy([0.99, 0.01])).toBeLessThan(0.1);
	});

	it('increases public streetComplexity across streets and pot size without touching hole cards', () => {
		const pfA = deal([10_000, 10_000], 0, { 0: 'As Ah', 1: '7c 2d' });
		const pfB = deal([10_000, 10_000], 0, { 0: '3d 2s', 1: 'Ks Kh' });
		expect(streetComplexity(pfA)).toBe(streetComplexity(pfB));

		const flop = play(pfA, 'S0:c S1:k');
		const turn = play(flop, 'S1:k S0:k');
		const river = play(turn, 'S1:k S0:k');
		expect(streetComplexity(pfA)).toBeLessThan(streetComplexity(flop));
		expect(streetComplexity(flop)).toBeLessThan(streetComplexity(turn));
		expect(streetComplexity(turn)).toBeLessThan(streetComplexity(river));

		const bigRiver = play(
			deal([10_000, 10_000], 0),
			'S0:r600 S1:c S1:k S0:b900 S1:c S1:k S0:b2000 S1:c'
		);
		expect(streetComplexity(bigRiver)).toBeGreaterThan(streetComplexity(river));
	});

	it('snaps off low-entropy preflop folds quickly and pauses thoughtfully on close river spots', () => {
		const preflop = deal([10_000, 10_000], 0);
		const river = play(
			deal([10_000, 10_000], 0),
			'S0:r300 S1:c S1:k S0:b400 S1:c S1:k S0:b900 S1:c S1:b3200'
		);

		const snapFoldSpan = entropyBotSpan(NATURAL_BOT_PACE, preflop, Action.fold(), {
			probabilities: [0.99, 0.01]
		});
		const closeRiverSpan = entropyBotSpan(NATURAL_BOT_PACE, river, Action.call(), {
			probabilities: [0.34, 0.33, 0.33]
		});

		expect(snapFoldSpan[0]).toBeGreaterThanOrEqual(MIN_NATURAL_WAIT);
		expect(snapFoldSpan[1]).toBeLessThan(1.25);
		expect(closeRiverSpan[0]).toBeGreaterThan(snapFoldSpan[1]);
		expect(closeRiverSpan[1]).toBeLessThanOrEqual(MAX_NATURAL_WAIT);

		// Sample across many draws from thinkRandom: averages separate cleanly while staying clamped.
		const rng = new PythonRandom(123);
		const draw = () => rng.random();
		const mean = (fn: () => number, n = 400) => {
			let sum = 0;
			let min = Infinity;
			let max = -Infinity;
			for (let i = 0; i < n; i++) {
				const v = fn();
				sum += v;
				if (v < min) min = v;
				if (v > max) max = v;
			}
			return { avg: sum / n, min, max };
		};

		const quickFolds = mean(() =>
			botWaitFor(NATURAL_BOT_PACE, preflop, Action.fold(), draw, { probabilities: [0.99, 0.01] })
		);
		const toughRiver = mean(() =>
			botWaitFor(NATURAL_BOT_PACE, river, Action.call(), draw, {
				probabilities: [0.34, 0.33, 0.33]
			})
		);

		expect(quickFolds.min).toBeGreaterThanOrEqual(MIN_NATURAL_WAIT);
		expect(toughRiver.max).toBeLessThanOrEqual(MAX_NATURAL_WAIT);
		expect(quickFolds.avg).toBeLessThan(0.95);
		expect(toughRiver.avg).toBeGreaterThan(2.2);
	});

	it('maintains anti-tell span overlap across entropy levels and preserves numeric/legacy compatibility', () => {
		const flop = play(deal([10_000, 10_000], 0), 'S0:r300 S1:c S1:b400');
		const lowH = entropyBotSpan(NATURAL_BOT_PACE, flop, Action.call(), { normalizedEntropy: 0.05 });
		const midH = entropyBotSpan(NATURAL_BOT_PACE, flop, Action.call(), { normalizedEntropy: 0.5 });
		const highH = entropyBotSpan(NATURAL_BOT_PACE, flop, Action.call(), {
			normalizedEntropy: 0.95
		});

		// Adjacent spans overlap meaningfully so single-hand timing never leaks exact hole cards.
		expect(lowH[1]).toBeGreaterThan(midH[0]);
		expect(midH[1]).toBeGreaterThan(highH[0]);
		// Numeric pace always returns the exact flat number (test servers).
		expect(botWaitFor(0.1, flop, Action.call(), () => 0.5, { normalizedEntropy: 1 })).toBe(0.1);
		// Missing / empty context falls back identically to the base botSpan formula.
		expect(botWaitFor(NATURAL_BOT_PACE, flop, Action.call(), () => 0.5, {})).toBe(
			botWaitFor(NATURAL_BOT_PACE, flop, Action.call(), () => 0.5)
		);
	});
});
