/**
 * A guest's competitive stats (P6.2): hands played, net chips, VPIP, PFR and win rate
 * in big blinds per 100 hands, from their newest {@link STATS_HANDS} hands at wallet
 * tables. Practice hands (P6.0b) never count and never take a wallet hand's place, so
 * playing them leaves these figures as they were.
 *
 * Since P6A.4 what a seat did before the flop is worked out once, when the hand is
 * stored ({@link seatStats}), and kept on its `hand_players` row, so the database
 * answers with one aggregate ({@link statsFromGroups} finishes it) instead of the
 * server replaying every hand on each request. {@link playerStats} still replays, for
 * a server without a database, and is what the database's answer is tested against.
 */
import type { StatsResponse } from '../../protocol-v2.ts';
import { replayRecord } from '../engine/history.ts';
import { PREFLOP, type HandState } from '../engine/state.ts';
import type { PlayedHand } from './hands.ts';

/** The most wallet hands the stats read, newest first: about a month of steady play. */
export const STATS_HANDS = 10_000;

/** What the stats need from one seat of one hand, stored with it (P6A.4). */
export interface SeatStats {
	/** The hand's big blind. */
	bigBlind: number;
	/** The seat put chips in by choice before the flop: a call, bet or raise. */
	vpip: boolean;
	/** The seat bet or raised before the flop. */
	pfr: boolean;
}

export function seatStats(state: HandState, seat: number): SeatStats {
	let vpip = false;
	let pfr = false;
	for (const action of state.actions) {
		if (action.seat !== seat || action.street !== PREFLOP) continue;
		if (action.kind === 'call' || action.kind === 'bet' || action.kind === 'raise') vpip = true;
		if (action.kind === 'bet' || action.kind === 'raise') pfr = true;
	}
	return { bigBlind: state.config.bigBlind, vpip, pfr };
}

/** The wallet hands played at one big blind, summed. */
export interface StatsGroup {
	bigBlind: number;
	hands: number;
	net: number;
	vpip: number;
	pfr: number;
}

/** A share of `count` in `of`, as a percentage to one decimal place. */
function percent(count: number, of: number): number | null {
	return of === 0 ? null : Math.round((count / of) * 1000) / 10;
}

function gcd(a: bigint, b: bigint): bigint {
	while (b !== 0n) [a, b] = [b, a % b];
	return a;
}

/** `n / d` rounded down, for a positive `d`. */
function floorDiv(n: bigint, d: bigint): bigint {
	const q = n / d;
	return n % d !== 0n && n < 0n ? q - 1n : q;
}

/**
 * Big blinds won per 100 hands, to one decimal place, rounded as `Math.round` does
 * (a half upwards). Worked in whole numbers over the blinds' least common multiple,
 * so it does not depend on the order the hands are added up in.
 */
function bbPer100(groups: readonly StatsGroup[], hands: number): number | null {
	if (hands === 0) return null;
	let common = 1n;
	for (const { bigBlind } of groups) {
		const bb = BigInt(bigBlind);
		common = (common / gcd(common, bb)) * bb;
	}
	let won = 0n; // in units of 1/common big blinds
	for (const group of groups) won += BigInt(group.net) * (common / BigInt(group.bigBlind));
	// Tenths of a big blind per 100 hands: won * 1000 / (common * hands), to the nearest.
	const denominator = common * BigInt(hands);
	const tenths = floorDiv(won * 2000n + denominator, 2n * denominator);
	return Number(tenths) / 10;
}

export function statsFromGroups(groups: readonly StatsGroup[], practice: number): StatsResponse {
	let hands = 0;
	let net = 0;
	let vpip = 0;
	let pfr = 0;
	for (const group of groups) {
		hands += group.hands;
		net += group.net;
		vpip += group.vpip;
		pfr += group.pfr;
	}
	return {
		hands,
		net,
		vpip: percent(vpip, hands),
		pfr: percent(pfr, hands),
		bb_per_100: bbPer100(groups, hands),
		practice_hands: practice
	};
}

/**
 * The stats from hands replayed through the engine, `played` newest first: the newest
 * `limit` wallet hands count, and practice hands, up to as many, are only counted as such.
 */
export function playerStats(
	played: readonly PlayedHand[],
	playerId: string,
	limit = STATS_HANDS
): StatsResponse {
	const groups = new Map<number, StatsGroup>();
	let counted = 0;
	let practice = 0;
	for (const hand of played) {
		const mine = hand.seats.find((s) => s.playerId === playerId);
		if (!mine) continue;
		const seat = mine.seat;
		if (hand.practice) {
			if (practice < limit) practice += 1;
			continue;
		}
		if (counted === limit) continue;
		counted += 1;
		const won = mine.net;
		const { bigBlind, vpip, pfr } = seatStats(replayRecord(hand.record), seat);
		let group = groups.get(bigBlind);
		if (!group) groups.set(bigBlind, (group = { bigBlind, hands: 0, net: 0, vpip: 0, pfr: 0 }));
		group.hands += 1;
		group.net += won;
		if (vpip) group.vpip += 1;
		if (pfr) group.pfr += 1;
	}
	return statsFromGroups([...groups.values()], practice);
}
