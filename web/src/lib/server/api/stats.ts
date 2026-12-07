/**
 * A guest's competitive stats (P6.2, P11.3, P15.2): hands played, net chips, VPIP, PFR,
 * win rate in big blinds per 100 hands, all-in EV, showdown/non-showdown split, and core
 * leak metrics from their newest {@link STATS_HANDS} hands at wallet tables. Practice hands
 * (P6.0b) and tournament hands (P11.6, P12.1) never count toward cash stats.
 *
 * Since P6A.4 what a seat did is worked out once when the hand is stored ({@link seatStats}),
 * and kept on its `hand_players` row, so the database answers with fast queries instead of
 * replaying every hand on each request. {@link playerStats} still replays, for a server
 * without a database, and is what the database's answer is tested against.
 */
import type { StatsResponse } from '../../protocol-v2.ts';
import { replayRecord, type JsonObject } from '../engine/history.ts';
import { FLOP, PREFLOP, type HandState } from '../engine/state.ts';
import { allInEvWinnings } from './allin-ev.ts';
import type { PlayedHand } from './hands.ts';

/** The most wallet hands the stats read, newest first: about a month of steady play. */
export const STATS_HANDS = 10_000;

/** A seat's place at the table for one hand (P11.3), counted from the button. */
export const POSITIONS = ['EP', 'MP', 'CO', 'BTN', 'SB', 'BB'] as const;
export type Position = (typeof POSITIONS)[number];

/** Query filter options for `/api/stats` and `/api/analytics` (P15.2). */
export const STATS_WINDOWS = ['24h', '7d', '30d', 'all'] as const;
export type StatsWindow = (typeof STATS_WINDOWS)[number];

export const STATS_WINDOW_SECONDS: Readonly<Record<StatsWindow, number | null>> = {
	'24h': 24 * 3600,
	'7d': 7 * 24 * 3600,
	'30d': 30 * 24 * 3600,
	all: null
};

export const STATS_SIZES = ['all', 'hu', '6max', '9max'] as const;
export type StatsSize = (typeof STATS_SIZES)[number];

export const STATS_OPPONENTS = ['all', 'humans', 'bots'] as const;
export type StatsOpponents = (typeof STATS_OPPONENTS)[number];

export interface StatsFilter {
	window?: StatsWindow;
	/** Resolved lower bound in epoch seconds, derived from `window` and `site.clock()`. */
	since?: number | null;
	stakesSmall?: number | null;
	stakesBig?: number | null;
	size?: StatsSize;
	opponents?: StatsOpponents;
}

/** Whether `dealtCount` (2..9) falls in table size bucket `size`. */
export function matchesTableSize(dealtCount: number, size: StatsSize | undefined): boolean {
	if (!size || size === 'all') return true;
	if (size === 'hu') return dealtCount === 2;
	if (size === '6max') return dealtCount >= 3 && dealtCount <= 6;
	return dealtCount >= 7;
}

/** Whether a filter has any active constraint (besides default `'all'`). */
export function hasActiveStatsFilter(filter: StatsFilter | undefined): boolean {
	if (!filter) return false;
	return (
		(filter.since != null && filter.window !== 'all') ||
		filter.stakesSmall != null ||
		filter.stakesBig != null ||
		(filter.size !== undefined && filter.size !== 'all') ||
		(filter.opponents !== undefined && filter.opponents !== 'all')
	);
}

/** What the stats and analytics need from one seat of one hand, stored with it (P6A.4, P11.3, P15.2). */
export interface SeatStats {
	/** The hand's big blind. */
	bigBlind: number;
	/** The seat put chips in by choice before the flop: a call, bet or raise. */
	vpip: boolean;
	/** The seat bet or raised before the flop. */
	pfr: boolean;
	/** Where the seat sat (P11.3): the button, the blinds, the cutoff, middle or early. */
	position: Position;
	/** The seat acted before the flop facing one raise by someone else: a chance to 3-bet. */
	threeBetChance: boolean;
	/** The seat raised that one raise. */
	threeBet: boolean;
	/** The last street the seat saw without folding: 0 before the flop to 3 the river. */
	streetSeen: number;
	/** The seat reached a showdown, and whether it won chips there. */
	showdown: boolean;
	showdownWon: boolean;
	/** Every chip in the hand's pots. */
	pot: number;
	/** Bets and raises, and calls, the seat made on the flop, the turn and the river. */
	bets: readonly [number, number, number];
	calls: readonly [number, number, number];
	/** Exact all-in EV net chips (P15.2): equals actual net unless all-in runout occurred pre-river. */
	allInEvNet: number;
	/** Chips won/lost when reaching showdown (`net` if `showdown`, else `0`). */
	showdownNet: number;
	/** Chips won/lost without reaching showdown (`0` if `showdown`, else `net`). */
	nonShowdownNet: number;
	/** Number of seats dealt into this hand (2..9), splitting HU BTN from 6/9-max BTN. */
	dealtCount: number;
	/** Preflop aggressor had the chance to c-bet an unopened flop, and whether they bet. */
	cbetChance: boolean;
	cbet: boolean;
	/** Faced a flop c-bet before any flop raise, and whether they folded. */
	foldToCbetChance: boolean;
	foldToCbet: boolean;
	/** Opened preflop and faced a 3-bet (before any 4-bet), and whether they folded. */
	foldToThreeBetChance: boolean;
	foldToThreeBet: boolean;
	/** Acted preflop facing a 3-bet by someone else, and whether they 4-bet. */
	fourBetChance: boolean;
	fourBet: boolean;
	/** Acted first in an unopened pot from CO, BTN or SB, and whether they raised. */
	stealChance: boolean;
	steal: boolean;
	/** Acted in SB or BB facing an unopened CO/BTN/SB steal with no callers, and whether they folded. */
	foldToStealChance: boolean;
	foldToSteal: boolean;
	/** Saw the flop and won chips from a pot (WWSF numerator). */
	wwsfWon: boolean;
	/** Acted preflop in an unraised pot (not BB), and whether they limped (called). */
	limpChance: boolean;
	limp: boolean;
	/** Postflop check-raise opportunities (checked, then faced a bet on same street) and raises made. */
	checkRaiseChances: number;
	checkRaises: number;
	/** Street the seat folded on (0=pre, 1=flop, 2=turn, 3=river), or null if never folded. */
	foldedStreet: number | null;
}

/** The seat's position: BTN, SB and BB, then counting back from the button, CO, MP and EP. */
export function positionOf(state: HandState, seat: number): Position {
	if (seat === state.button) return 'BTN';
	if (seat === state.smallBlindSeat) return 'SB';
	if (seat === state.bigBlindSeat) return 'BB';
	const n = state.startingStacks.length;
	let back = 0;
	for (let s = (state.button + n - 1) % n; s !== state.button; s = (s + n - 1) % n) {
		if (s === seat) break;
		if (state.dealtIn[s] && s !== state.smallBlindSeat && s !== state.bigBlindSeat) back += 1;
	}
	return back === 0 ? 'CO' : back === 1 ? 'MP' : 'EP';
}

/** The street the board shows: 0 with no cards, 1 the flop, 2 the turn, 3 the river. */
function boardStreet(cards: number): number {
	return cards >= 5 ? 3 : cards === 4 ? 2 : cards === 3 ? 1 : 0;
}

const isStealPos = (pos: Position): boolean => pos === 'CO' || pos === 'BTN' || pos === 'SB';

export function seatStats(
	state: HandState,
	seat: number,
	evWinnings?: readonly number[]
): SeatStats {
	const pos = positionOf(state, seat);
	let dealtCount = 0;
	for (const flag of state.dealtIn) if (flag) dealtCount += 1;

	let vpip = false;
	let pfr = false;
	let raises = 0;
	let raiser: number | null = null;
	let openRaiser: number | null = null;
	let openWasSteal = false;
	let callsAfterOpen = 0;
	let preflopVoluntary = 0;

	let threeBetChance = false;
	let threeBet = false;
	let foldToThreeBetChance = false;
	let foldToThreeBet = false;
	let fourBetChance = false;
	let fourBet = false;
	let stealChance = false;
	let steal = false;
	let foldToStealChance = false;
	let foldToSteal = false;
	let limpChance = false;
	let limp = false;

	let pfa: number | null = null;
	let preflopDone = false;
	let flopAggActions = 0;
	let cbetMade = false;
	let flopRaisedAfterCbet = false;
	let cbetChance = false;
	let cbet = false;
	let foldToCbetChance = false;
	let foldToCbet = false;

	const checkedOnStreet: [boolean, boolean, boolean] = [false, false, false];
	const betAfterMyCheck: [boolean, boolean, boolean] = [false, false, false];
	const crCountedOnStreet: [boolean, boolean, boolean] = [false, false, false];
	let checkRaiseChances = 0;
	let checkRaises = 0;

	let foldedOn: number | null = null;
	const bets: [number, number, number] = [0, 0, 0];
	const calls: [number, number, number] = [0, 0, 0];

	for (const action of state.actions) {
		const raising = action.kind === 'bet' || action.kind === 'raise';
		if (action.street === PREFLOP) {
			if (action.seat === seat) {
				if (action.kind === 'call' || raising) vpip = true;
				if (raising) pfr = true;
				if (raises === 0 && seat !== state.bigBlindSeat && !limpChance) {
					limpChance = true;
					limp = action.kind === 'call';
				}
				if (preflopVoluntary === 0 && isStealPos(pos) && !stealChance) {
					stealChance = true;
					steal = raising;
				}
				if (raises === 1 && raiser !== seat && !threeBetChance) {
					threeBetChance = true;
					threeBet = raising;
				}
				if (
					openWasSteal &&
					raises === 1 &&
					callsAfterOpen === 0 &&
					seat !== openRaiser &&
					(pos === 'SB' || pos === 'BB') &&
					!foldToStealChance
				) {
					foldToStealChance = true;
					foldToSteal = action.kind === 'fold';
				}
				if (raises === 2 && openRaiser === seat && !foldToThreeBetChance) {
					foldToThreeBetChance = true;
					foldToThreeBet = action.kind === 'fold';
				}
				if (raises === 2 && raiser !== seat && !fourBetChance) {
					fourBetChance = true;
					fourBet = raising;
				}
			}
			if (raising) {
				if (raises === 0) {
					openRaiser = action.seat;
					openWasSteal = preflopVoluntary === 0 && isStealPos(positionOf(state, action.seat));
				}
				raises += 1;
				raiser = action.seat;
				preflopVoluntary += 1;
			} else if (action.kind === 'call') {
				if (raises === 1) callsAfterOpen += 1;
				preflopVoluntary += 1;
			}
		} else {
			if (!preflopDone) {
				preflopDone = true;
				pfa = raiser;
			}
			const sIdx = action.street - 1;
			if (action.street === FLOP) {
				if (action.seat === seat) {
					if (pfa === seat && flopAggActions === 0 && !cbetChance) {
						cbetChance = true;
						cbet = action.kind === 'bet';
					}
					if (cbetMade && !flopRaisedAfterCbet && action.seat !== pfa && !foldToCbetChance) {
						foldToCbetChance = true;
						foldToCbet = action.kind === 'fold';
					}
				}
				if (raising) {
					if (flopAggActions === 0 && action.seat === pfa) cbetMade = true;
					else if (cbetMade) flopRaisedAfterCbet = true;
					flopAggActions += 1;
				}
			}
			if (action.seat === seat) {
				if (checkedOnStreet[sIdx] && betAfterMyCheck[sIdx] && !crCountedOnStreet[sIdx]) {
					crCountedOnStreet[sIdx] = true;
					checkRaiseChances += 1;
					if (action.kind === 'raise') checkRaises += 1;
				}
				if (action.kind === 'check') checkedOnStreet[sIdx] = true;
				if (raising) bets[sIdx] += 1;
				else if (action.kind === 'call') calls[sIdx] += 1;
			} else if (checkedOnStreet[sIdx] && raising) {
				betAfterMyCheck[sIdx] = true;
			}
		}
		if (action.seat === seat && action.kind === 'fold') foldedOn = action.street;
	}

	const result = state.result;
	const showdown = !!result?.showdown && !state.folded[seat];
	const streetSeen = foldedOn ?? boardStreet(state.board.length);
	const actualWinnings = result?.winnings[seat] ?? 0;
	const net = state.stacks[seat] - (state.startingStacks[seat] ?? 0);
	const expectedWinnings = evWinnings ? evWinnings[seat] : allInEvWinnings(state)[seat];
	const allInEvNet = net + (expectedWinnings - actualWinnings);

	return {
		bigBlind: state.config.bigBlind,
		vpip,
		pfr,
		position: pos,
		threeBetChance,
		threeBet,
		streetSeen,
		showdown,
		showdownWon: showdown && actualWinnings > 0,
		pot: result ? result.winnings.reduce((sum, won) => sum + won, 0) : 0,
		bets,
		calls,
		allInEvNet,
		showdownNet: showdown ? net : 0,
		nonShowdownNet: showdown ? 0 : net,
		dealtCount,
		cbetChance,
		cbet,
		foldToCbetChance,
		foldToCbet,
		foldToThreeBetChance,
		foldToThreeBet,
		fourBetChance,
		fourBet,
		stealChance,
		steal,
		foldToStealChance,
		foldToSteal,
		wwsfWon: streetSeen >= 1 && actualWinnings > 0,
		limpChance,
		limp,
		checkRaiseChances,
		checkRaises,
		foldedStreet: foldedOn
	};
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

/** Whether a played hand matches `filter` for `seat` (used by `MemoryHands` & replay parity). */
export function playedHandMatchesFilter(
	hand: PlayedHand,
	seat: number,
	dealtCount: number,
	filter?: StatsFilter
): boolean {
	if (!filter) return true;
	if (filter.since != null && hand.at < filter.since) return false;
	const cfg = hand.record.config as JsonObject | undefined;
	const sb = Number(cfg?.small_blind ?? 0);
	const bb = Number(cfg?.big_blind ?? 0);
	if (filter.stakesSmall != null && sb !== filter.stakesSmall) return false;
	if (filter.stakesBig != null && bb !== filter.stakesBig) return false;
	if (!matchesTableSize(dealtCount, filter.size)) return false;
	if (filter.opponents && filter.opponents !== 'all') {
		const hasHumanOpp = hand.seats.some((s) => s.seat !== seat && s.playerId !== null);
		if (filter.opponents === 'humans' && !hasHumanOpp) return false;
		if (filter.opponents === 'bots' && hasHumanOpp) return false;
	}
	return true;
}

/**
 * The stats from hands replayed through the engine, `played` newest first: the newest
 * `limit` wallet hands matching `filter` count, and practice hands, up to as many, are
 * only counted as such.
 */
export function playerStats(
	played: readonly PlayedHand[],
	playerId: string,
	limit = STATS_HANDS,
	filter?: StatsFilter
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
		if (hand.tournament) continue;
		if (counted === limit) continue;
		const state = replayRecord(hand.record);
		const computed = seatStats(state, seat);
		if (!playedHandMatchesFilter(hand, seat, computed.dealtCount, filter)) continue;
		counted += 1;
		const won = mine.net;
		const { bigBlind, vpip, pfr } = computed;
		let group = groups.get(bigBlind);
		if (!group) groups.set(bigBlind, (group = { bigBlind, hands: 0, net: 0, vpip: 0, pfr: 0 }));
		group.hands += 1;
		group.net += won;
		if (vpip) group.vpip += 1;
		if (pfr) group.pfr += 1;
	}
	return statsFromGroups([...groups.values()], practice);
}
