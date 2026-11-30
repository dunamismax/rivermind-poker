import { describe, expect, it } from 'vitest';
import { boardBeforeRunout, RUNOUT_BEAT, runoutSteps } from '../../engine/runout.ts';
import { Action, apply } from '../engine/state.ts';
import { checkDown, deal, play } from '../engine/testing.ts';
import {
	botSpan,
	botWaitFor,
	handPauseFor,
	NATURAL_BOT_PACE,
	NATURAL_HAND_PAUSE,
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
