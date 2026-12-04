import { describe, expect, it } from 'vitest';
import { Action, apply, type HandState } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { deal, play } from '../engine/testing.ts';
import {
	FORMAT_PRIORS,
	HMM_SHOVE_PRIOR,
	TableSessionTracker,
	hmmShoveStep,
	serializeSessionSnapshot,
	sessionFormatForSeats,
	type ObservedFinishedHand
} from './session-tracker.ts';

function finish(
	handNo: number,
	state: HandState,
	ids?: readonly (string | null)[]
): ObservedFinishedHand {
	const n = state.dealtIn.length;
	const seats = Array.from({ length: n }, (_, s) => {
		if (!state.dealtIn[s]) return null;
		const playerId = ids?.[s] ?? `p_${s}`;
		return playerId === null ? null : { playerId };
	});
	return { handNo, state, seats };
}

function headsUpHand(button = 0): HandState {
	return deal([10_000, 10_000], button);
}

function sixMaxHand(button = 0): HandState {
	return deal([10_000, 10_000, 10_000, 10_000, 10_000, 10_000], button);
}

describe('TableSessionTracker', () => {
	it('starts at format-specific PHH macro priors with zero confidence', () => {
		expect(sessionFormatForSeats(2)).toBe('hu');
		expect(sessionFormatForSeats(6)).toBe('6max');
		expect(sessionFormatForSeats(9)).toBe('9max');

		for (const [seats, fmt] of [
			[2, 'hu'],
			[6, '6max'],
			[9, '9max']
		] as const) {
			const tracker = TableSessionTracker.forTable(seats);
			expect(tracker.format).toBe(fmt);
			const read = tracker.seatRead(0);
			expect(read.handsObserved).toBe(0);
			expect(read.vpip.estimate).toBeCloseTo(FORMAT_PRIORS[fmt].vpip, 6);
			expect(read.pfr.estimate).toBeCloseTo(FORMAT_PRIORS[fmt].pfr, 6);
			expect(read.openShove.estimate).toBeCloseTo(FORMAT_PRIORS[fmt].openShove, 6);
			expect(read.vpip.confidence).toBe(0);
			expect(read.flags.repeatedOpenShover).toBe(false);
		}
	});

	it('catches repeated open-shoves within 2-3 shoves (#45611-#45697)', () => {
		const tracker = TableSessionTracker.forTable(2);
		// Hand 1: S0 open-shoves, S1 folds.
		const h1 = play(headsUpHand(0), 'S0:a S1:f');
		tracker.observeHand(finish(1, h1));
		expect(tracker.seatRead(0).consecutiveOpenShoves).toBe(1);
		expect(tracker.seatRead(0).openShove.estimate).toBeGreaterThan(0.2);
		expect(tracker.seatRead(0).flags.repeatedOpenShover).toBe(false);

		// Hand 2 (in-progress live projection): S0 open-shoves again; S1 is deciding now!
		const h2Live = apply(headsUpHand(0), Action.raiseTo(10_000));
		const viewForS1 = seatView(h2Live, 1);
		const liveRead = tracker.readWithCurrentHand(0, viewForS1);
		expect(liveRead.consecutiveOpenShoves).toBe(2);
		expect(liveRead.flags.repeatedOpenShover).toBe(true);
		// Tracker state itself was not mutated by the pure projection.
		expect(tracker.seatRead(0).consecutiveOpenShoves).toBe(1);

		// Commit hand 2 and hand 3: S0 is firmly flagged with rising Bayesian posterior.
		const h2 = apply(h2Live, Action.fold());
		tracker.observeHand(finish(2, h2));
		expect(tracker.seatRead(0).consecutiveOpenShoves).toBe(2);
		expect(tracker.seatRead(0).flags.repeatedOpenShover).toBe(true);

		const h3 = play(headsUpHand(0), 'S0:a S1:f');
		tracker.observeHand(finish(3, h3));
		const after3 = tracker.seatRead(0);
		expect(after3.consecutiveOpenShoves).toBe(3);
		expect(after3.rollingOpenShoves).toBe(3);
		expect(after3.openShove.estimate).toBeGreaterThan(0.42);
		expect(after3.flags.repeatedOpenShover).toBe(true);
	});

	it('decays smoothly when a trap-switcher shoves wide for 15 hands then tightens up (P9.15)', () => {
		const tracker = TableSessionTracker.forTable(2);
		// Phase 1: 15 consecutive open-shoves by S0.
		for (let i = 1; i <= 15; i++) {
			const h = play(headsUpHand(0), 'S0:a S1:f');
			tracker.observeHand(finish(i, h));
		}
		const peak = tracker.seatRead(0);
		expect(peak.consecutiveOpenShoves).toBe(15);
		expect(peak.openShove.estimate).toBeGreaterThan(0.6);
		expect(peak.flags.repeatedOpenShover).toBe(true);

		// Phase 2: S0 switches to tight play (15 folds/standard opens, zero shoves).
		const firstTight = play(headsUpHand(0), 'S0:f');
		tracker.observeHand(finish(16, firstTight));
		// Streak resets immediately on the first non-shove opportunity.
		expect(tracker.seatRead(0).consecutiveOpenShoves).toBe(0);

		for (let i = 17; i <= 30; i++) {
			const h = play(headsUpHand(0), 'S0:f');
			tracker.observeHand(finish(i, h));
		}
		const cooled = tracker.seatRead(0);
		expect(cooled.consecutiveOpenShoves).toBe(0);
		expect(cooled.rollingOpenShoves).toBe(0);
		expect(cooled.openShove.estimate).toBeLessThan(0.1);
		expect(cooled.flags.repeatedOpenShover).toBe(false);
	});

	it('tracks VPIP, PFR, limp, 3-bet, fold-to-3bet, c-bet, fold-to-cbet and river aggression', () => {
		const tracker = TableSessionTracker.forTable(6);

		// Hand 1 (button=0, SB=1, BB=2, UTG=3, HJ=4, CO=5):
		// S3 limps, S4 folds, S5 folds, S0 raises to 400 (opener), S1 folds, S2 3-bets to 1200,
		// S3 folds, S0 folds to 3-bet.
		const h1 = play(sixMaxHand(0), 'S3:c S4:f S5:f S0:r400 S1:f S2:r1200 S3:f S0:f');
		tracker.observeHand(finish(1, h1));

		expect(tracker.seatRead(3).limp.rawHits).toBe(1);
		expect(tracker.seatRead(3).limp.rawTrials).toBe(1);
		expect(tracker.seatRead(3).vpip.rawHits).toBe(1);
		expect(tracker.seatRead(3).pfr.rawHits).toBe(0);

		expect(tracker.seatRead(0).pfr.rawHits).toBe(1);
		expect(tracker.seatRead(0).foldToThreeBet.rawTrials).toBe(1);
		expect(tracker.seatRead(0).foldToThreeBet.rawHits).toBe(1);

		expect(tracker.seatRead(2).threeBet.rawTrials).toBe(1);
		expect(tracker.seatRead(2).threeBet.rawHits).toBe(1);

		// Hand 2: S3 opens to 300, S4/S5/S0/S1 fold, S2 calls -> Flop: S2 checks, S3 c-bets 300, S2 folds to c-bet.
		const h2 = play(sixMaxHand(0), 'S3:r300 S4:f S5:f S0:f S1:f S2:c S2:k S3:b300 S2:f');
		tracker.observeHand(finish(2, h2));

		expect(tracker.seatRead(3).cbet.rawTrials).toBe(1);
		expect(tracker.seatRead(3).cbet.rawHits).toBe(1);
		expect(tracker.seatRead(2).foldToCbet.rawTrials).toBe(1);
		expect(tracker.seatRead(2).foldToCbet.rawHits).toBe(1);

		// Hand 3: HU checked to river, S0 bets river, S1 calls.
		const hu = TableSessionTracker.forTable(2);
		const h3 = play(headsUpHand(0), 'S0:c S1:k S1:k S0:k S1:k S0:k S1:k S0:b200 S1:c');
		hu.observeHand(finish(1, h3));
		expect(hu.seatRead(0).riverAggression.rawHits).toBe(1);
		expect(hu.seatRead(0).riverAggression.rawTrials).toBe(1);
		expect(hu.seatRead(1).riverAggression.rawHits).toBe(0);
		expect(hu.seatRead(1).riverAggression.rawTrials).toBe(2); // check + call
		expect(hu.seatRead(0).riverAggFactor).toBeGreaterThan(hu.seatRead(1).riverAggFactor);
	});

	it('never reads hidden or mucked hole cards, and records only publicly shown showdowns/bluffs', () => {
		// Build two hands with identical public actions but completely different unshown hole cards for S0.
		// Hand A vs Hand B: S0 raises and S1 folds (no showdown).
		const handA = play(deal([10_000, 10_000], 0, { 0: 'As Ah', 1: '7c 2d' }), 'S0:r300 S1:f');
		const handB = play(deal([10_000, 10_000], 0, { 0: '3c 2s', 1: 'Ks Kh' }), 'S0:r300 S1:f');

		const trackerA = TableSessionTracker.forTable(2);
		const trackerB = TableSessionTracker.forTable(2);
		trackerA.observeHand(finish(1, handA));
		trackerB.observeHand(finish(1, handB));
		expect(trackerA.snapshot()).toEqual(trackerB.snapshot());
		expect(trackerA.seatRead(0).recentShowdowns).toHaveLength(0);

		// Public showdown where S0 bets river with 7-high air (shown because S0 is river aggressor)
		// and S1 calls with Ace-high (also shown because S1 wins).
		const bluffHand = play(
			deal([10_000, 10_000], 0, { 0: '7c 2d', 1: 'As Qh' }, 'Kd Js 9h 5c 3s'),
			'S0:c S1:k S1:k S0:k S1:k S0:k S1:k S0:b500 S1:c'
		);
		expect(bluffHand.result?.shown).toEqual([0, 1]);
		trackerA.observeHand(finish(2, bluffHand));
		const read0 = trackerA.seatRead(0);
		expect(read0.recentShowdowns).toHaveLength(1);
		expect(read0.recentShowdowns[0].shownBluff).toBe(true);
		expect(read0.recentShowdowns[0].wasRiverAggressor).toBe(true);
		expect(read0.flags.recentBluffer).toBe(true);
		expect(trackerA.seatRead(1).recentShowdowns[0].shownBluff).toBe(false);
	});

	it('resets a seat on departure or re-seating, deduplicates hand numbers, and clears on reset()', () => {
		const tracker = TableSessionTracker.forTable(2);
		const h1 = play(headsUpHand(0), 'S0:a S1:f');
		const f1 = finish(1, h1, ['alice', 'bob']);
		tracker.observeHand(f1);
		// Duplicate handNo is ignored.
		tracker.observeHand(f1);
		expect(tracker.handsObserved).toBe(1);
		expect(tracker.seatRead(0).handsObserved).toBe(1);
		expect(tracker.seatRead(0).playerId).toBe('alice');

		// Seat 0 changes occupant from alice to charlie -> resets seat 0 while preserving seat 1 (bob).
		tracker.syncSeats([{ playerId: 'charlie' }, { playerId: 'bob' }]);
		expect(tracker.seatRead(0).playerId).toBe('charlie');
		expect(tracker.seatRead(0).handsObserved).toBe(0);
		expect(tracker.seatRead(0).consecutiveOpenShoves).toBe(0);
		expect(tracker.seatRead(1).playerId).toBe('bob');
		expect(tracker.seatRead(1).handsObserved).toBe(1);

		// Table close wipes all in-memory state.
		tracker.reset();
		expect(tracker.handsObserved).toBe(0);
		expect(tracker.seatRead(1).handsObserved).toBe(0);
		expect(tracker.seatRead(1).playerId).toBeNull();
	});

	it('updates Bayesian HMM shove posterior and serializes full P9.15 session snapshots', () => {
		expect(hmmShoveStep(HMM_SHOVE_PRIOR, true)).toBeLessThan(0.35);
		const after2 = hmmShoveStep(hmmShoveStep(HMM_SHOVE_PRIOR, true), true);
		expect(after2).toBeGreaterThan(0.75);

		const tracker = TableSessionTracker.forTable(2);
		for (let i = 1; i <= 4; i++) {
			tracker.observeHand(finish(i, play(headsUpHand(0), 'S0:a S1:f')));
		}
		expect(tracker.seatRead(0).hmmShoveProb).toBeGreaterThan(0.95);
		expect(tracker.seatRead(0).consecutiveNonShoves).toBe(0);

		// Two non-shoves collapse HMM below 0.25 (trap-switcher defense).
		tracker.observeHand(finish(5, play(headsUpHand(0), 'S0:f')));
		tracker.observeHand(finish(6, play(headsUpHand(0), 'S0:f')));
		expect(tracker.seatRead(0).consecutiveNonShoves).toBe(2);
		expect(tracker.seatRead(0).hmmShoveProb).toBeLessThan(0.25);

		const view = seatView(headsUpHand(0), 0);
		const snap = serializeSessionSnapshot(tracker, view);
		expect(snap.seat_count).toBe(2);
		expect(snap.seats[0]).toMatchObject({
			seat: 0,
			hands_observed: 6,
			consecutive_open_shoves: 0,
			consecutive_non_shoves: 2
		});
		expect(typeof snap.seats[0].fold_to_three_bet).toBe('number');
		expect(typeof snap.seats[0].cbet).toBe('number');
		expect(typeof snap.seats[0].river_aggression).toBe('number');
		expect(typeof snap.seats[0].hmm_shove_prob).toBe('number');
	});
});
