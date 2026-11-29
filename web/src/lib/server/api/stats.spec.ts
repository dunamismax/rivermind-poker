import { describe, expect, it } from 'vitest';
import { handRecord } from '../engine/history.ts';
import { handConfig, type HandState } from '../engine/state.ts';
import { checkDown, deal, play } from '../engine/testing.ts';
import type { PlayedHand } from './hands.ts';
import { playerStats } from './stats.ts';

// Heads-up, the button (seat 0) posts the small blind and acts first before the flop.
let next = 1;
function hand(state: HandState, nets: [number, number], practice = false): PlayedHand {
	return {
		handId: String(next++),
		tableId: practice ? 'practice' : 'wallet',
		tableName: 'Test',
		handNo: next,
		at: 0,
		record: handRecord(state),
		seats: [
			{ seat: 0, playerId: 'p_a', name: 'A', bot: null, net: nets[0] },
			{ seat: 1, playerId: 'p_b', name: 'B', bot: null, net: nets[1] }
		],
		practice
	};
}

const raisedAndCalled = hand(
	checkDown(play(deal([10_000, 10_000], 0), 'S0:r300 S1:c')),
	[-300, 300]
);
const limpedAndChecked = hand(checkDown(play(deal([10_000, 10_000], 0), 'S0:c S1:k')), [100, -100]);
const practiceRaise = hand(play(deal([10_000, 10_000], 0), 'S0:r300 S1:f'), [100, -100], true);

describe('playerStats', () => {
	it('counts calls and raises before the flop, and nothing from the big blind checking', () => {
		const played = [raisedAndCalled, limpedAndChecked];
		expect(playerStats(played, 'p_a')).toEqual({
			hands: 2,
			net: -200,
			vpip: 100,
			pfr: 50,
			bb_per_100: -100,
			practice_hands: 0
		});
		expect(playerStats(played, 'p_b')).toEqual({
			hands: 2,
			net: 200,
			vpip: 50,
			pfr: 0,
			bb_per_100: 100,
			practice_hands: 0
		});
	});

	it('leaves practice hands out, so adding them changes nothing but their count', () => {
		const wallet = playerStats([raisedAndCalled, limpedAndChecked], 'p_a');
		const both = playerStats([practiceRaise, raisedAndCalled, limpedAndChecked], 'p_a');
		expect(both).toEqual({ ...wallet, practice_hands: 1 });
	});

	it('counts each hand at its own big blind', () => {
		const small = handConfig(25, 50);
		const cheap = hand(
			checkDown(play(deal([5_000, 5_000], 0, {}, '', small), 'S0:c S1:k')),
			[50, -50]
		);
		// One big blind won at 50/100 (100 chips) and one at 25/50 (50 chips): 2 in 2 hands.
		expect(playerStats([limpedAndChecked, cheap], 'p_a').bb_per_100).toBe(100);
	});

	it('has no rates before the first hand, and ignores hands the player was not in', () => {
		expect(playerStats([raisedAndCalled], 'p_c')).toEqual({
			hands: 0,
			net: 0,
			vpip: null,
			pfr: null,
			bb_per_100: null,
			practice_hands: 0
		});
	});
});
