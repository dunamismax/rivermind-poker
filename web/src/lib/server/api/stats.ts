/**
 * A guest's competitive stats (P6.2): hands played, net chips, VPIP, PFR and win rate
 * in big blinds per 100 hands, from the hands they were dealt into. Practice hands
 * (P6.0b) never count, so playing them leaves these figures as they were.
 *
 * A stored record holds the actions in order without their seats, so each hand is
 * replayed through the engine to tell whose action each was and on which street.
 */
import type { StatsResponse } from '../../protocol-v2.ts';
import { replayRecord } from '../engine/history.ts';
import { PREFLOP } from '../engine/state.ts';
import { seatOf, type PlayedHand } from './hands.ts';

/** The most hands the stats read, newest first: about a month of steady play. */
export const STATS_HANDS = 10_000;

/** A share of `count` in `of`, as a percentage to one decimal place. */
function percent(count: number, of: number): number | null {
	return of === 0 ? null : Math.round((count / of) * 1000) / 10;
}

export function playerStats(played: readonly PlayedHand[], playerId: string): StatsResponse {
	let hands = 0;
	let net = 0;
	let voluntary = 0;
	let raised = 0;
	let bigBlinds = 0;
	let practice = 0;
	for (const hand of played) {
		const seat = seatOf(hand, playerId);
		if (seat === null) continue;
		if (hand.practice) {
			practice += 1;
			continue;
		}
		const won = hand.seats.find((s) => s.seat === seat)?.net ?? 0;
		const state = replayRecord(hand.record);
		const preflop = state.actions.filter((a) => a.seat === seat && a.street === PREFLOP);
		hands += 1;
		net += won;
		bigBlinds += won / state.config.bigBlind;
		if (preflop.some((a) => a.kind === 'call' || a.kind === 'bet' || a.kind === 'raise')) {
			voluntary += 1;
		}
		if (preflop.some((a) => a.kind === 'bet' || a.kind === 'raise')) raised += 1;
	}
	return {
		hands,
		net,
		vpip: percent(voluntary, hands),
		pfr: percent(raised, hands),
		bb_per_100: hands === 0 ? null : Math.round((bigBlinds / hands) * 100 * 10) / 10,
		practice_hands: practice
	};
}
