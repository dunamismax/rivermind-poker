/**
 * A guest's deeper figures (P11.3, P15.2): 3-bets, C-bets, fold-to-C-bet, fold-to-3-bet,
 * 4-bet, steal, fold-to-steal, WWSF, limp, check-raise, AF & AFq, showdown vs non-showdown
 * (blue/red line), exact all-in EV, HU vs ring position splits, biggest pots, streaks,
 * play-money milestones and multi-series results graph.
 *
 * Worked out from the same wallet hands as the stats (`stats.ts`), newest
 * {@link STATS_HANDS} first, and from what the table store keeps on each seat's
 * `hand_players` row (`seatStats`), so the database only reads rows once. A server without
 * a database replays its hands into the same rows; `analytics.db.spec.ts` holds the two
 * to each other. Practice hands and tournament hands never count toward cash analytics, and
 * free chips (P11.2) never could: these are hands' results alone.
 */
import type {
	AnalyticsResponse,
	Badge,
	BigPot,
	GraphPoint,
	PositionStats,
	StatsResponse,
	StreetStats
} from '../../protocol-v2.ts';
import { replayRecord } from '../engine/history.ts';
import type { PlayedHand } from './hands.ts';
import {
	playedHandMatchesFilter,
	POSITIONS,
	seatStats,
	STATS_HANDS,
	statsFromGroups,
	type Position,
	type SeatStats,
	type StatsFilter,
	type StatsGroup
} from './stats.ts';

/** Backwards-compatible extension of `GraphPoint` with All-in EV and blue/red line series (P15.2). */
export interface ExtendedGraphPoint extends GraphPoint {
	ev_net: number;
	ev_bb: number;
	showdown_net: number;
	showdown_bb: number;
	non_showdown_net: number;
	non_showdown_bb: number;
}

/** Backwards-compatible extension of `StreetStats` with folds and AFq (P15.2). */
export interface ExtendedStreetStats extends StreetStats {
	folds: number;
	afq: number | null;
}

/** Backwards-compatible extension of `AnalyticsResponse` with deep leak metrics & EV/blue/red lines (P15.2). */
export interface ExtendedAnalyticsResponse extends AnalyticsResponse {
	streets: ExtendedStreetStats[];
	graph: ExtendedGraphPoint[];
	/** Cumulative all-in EV net chips and BB (P15.2). */
	all_in_ev_net: number;
	all_in_ev_bb: number;
	all_in_ev_bb_per_100: number | null;
	/** Cumulative showdown (blue line) net chips and BB (P15.2). */
	showdown_net: number;
	showdown_bb: number;
	/** Cumulative non-showdown (red line) net chips and BB (P15.2). */
	non_showdown_net: number;
	non_showdown_bb: number;
	/** Core leak percentages (0..100 to one decimal place, or null before any chance). */
	cbet: number | null;
	fold_to_cbet: number | null;
	fold_to_three_bet: number | null;
	four_bet: number | null;
	steal: number | null;
	fold_to_steal: number | null;
	wwsf: number | null;
	limp: number | null;
	check_raise: number | null;
	afq: number | null;
	/** Heads-up (2-player dealt) positions (`BTN`, `BB`), splitting HU BTN from 6/9-max BTN. */
	hu_positions: PositionStats[];
	/** Multiway (3..9 dealt) positions (`EP`..`BB`), separate from HU BTN. */
	ring_positions: PositionStats[];
}

/** Seat stats accepted by `analyticsOf` (base P11.3 fields required; P15.2 fields optional for legacy fixtures). */
export type AnalyticsSeatStats = Pick<
	SeatStats,
	| 'bigBlind'
	| 'vpip'
	| 'pfr'
	| 'position'
	| 'threeBetChance'
	| 'threeBet'
	| 'streetSeen'
	| 'showdown'
	| 'showdownWon'
	| 'pot'
	| 'bets'
	| 'calls'
> &
	Partial<
		Omit<
			SeatStats,
			| 'bigBlind'
			| 'vpip'
			| 'pfr'
			| 'position'
			| 'threeBetChance'
			| 'threeBet'
			| 'streetSeen'
			| 'showdown'
			| 'showdownWon'
			| 'pot'
			| 'bets'
			| 'calls'
		>
	>;

/** One wallet hand of the player's, as the analytics read it. */
export interface AnalyticsHand {
	handId: string;
	/** When it ended, in seconds since the epoch. */
	at: number;
	net: number;
	stats: AnalyticsSeatStats;
}

/** The most points the graph sends: enough for a smooth line at any width. */
export const GRAPH_POINTS = 300;
/** The largest pots won that are listed. */
export const BIG_POTS = 5;

const STREETS = ['flop', 'turn', 'river'] as const;
const HU_POSITIONS: readonly Position[] = ['BTN', 'BB'];

/** A share of `count` in `of`, as a percentage to one decimal place. */
function percent(count: number, of: number): number | null {
	return of === 0 ? null : Math.round((count / of) * 1000) / 10;
}

/** Bets and raises for each call, to two decimal places. */
function factor(bets: number, calls: number): number | null {
	return calls === 0 ? null : Math.round((bets / calls) * 100) / 100;
}

/** Aggression frequency: bets & raises over (bets + raises + calls + folds), as %. */
function aggFreq(bets: number, calls: number, folds: number): number | null {
	const total = bets + calls + folds;
	return total === 0 ? null : Math.round((bets / total) * 1000) / 10;
}

const tenth = (n: number) => Math.round(n * 10) / 10;

/**
 * The milestones (P11.3), in the order they are shown. Play money only (D-1): a badge
 * is a word on a profile, and nothing else.
 */
export const BADGES: readonly {
	key: string;
	title: string;
	about: string;
	earned: (facts: BadgeFacts) => boolean;
}[] = [
	{
		key: 'first-hand',
		title: 'Dealt in',
		about: 'Play a hand at a wallet table.',
		earned: (f) => f.hands >= 1
	},
	{
		key: 'hands-100',
		title: 'Regular',
		about: 'Play 100 hands at wallet tables.',
		earned: (f) => f.hands >= 100
	},
	{
		key: 'hands-1000',
		title: 'Grinder',
		about: 'Play 1,000 hands at wallet tables.',
		earned: (f) => f.hands >= 1000
	},
	{
		key: 'hands-10000',
		title: 'Iron seat',
		about: 'Play 10,000 hands at wallet tables.',
		earned: (f) => f.hands >= 10_000
	},
	{
		key: 'showdown',
		title: 'Shown down',
		about: 'Win chips at a showdown.',
		earned: (f) => f.showdownsWon >= 1
	},
	{
		key: 'three-bet',
		title: 'Three-bettor',
		about: 'Re-raise a raise before the flop.',
		earned: (f) => f.threeBets >= 1
	},
	{
		key: 'big-pot',
		title: 'Big pot',
		about: 'Win a pot of 100 big blinds or more.',
		earned: (f) => f.biggestPotBb >= 100
	},
	{
		key: 'streak-5',
		title: 'Heater',
		about: 'Win five hands in a row.',
		earned: (f) => f.longestWon >= 5
	},
	{
		key: 'up-100bb',
		title: 'In the black',
		about: 'Be 100 big blinds up from play.',
		earned: (f) => f.bbWon >= 100
	},
	{
		key: 'every-seat',
		title: 'Every seat',
		about: 'Play a hand from every position: early, middle, cutoff, button and both blinds.',
		earned: (f) => f.positions === POSITIONS.length
	}
];

/** What the badges are judged on. */
export interface BadgeFacts {
	hands: number;
	showdownsWon: number;
	threeBets: number;
	biggestPotBb: number;
	longestWon: number;
	bbWon: number;
	/** Positions played from. */
	positions: number;
}

/** Every badge, earned or not. */
export function badgesOf(facts: BadgeFacts): Badge[] {
	return BADGES.map(({ key, title, about, earned }) => ({
		key,
		title,
		about,
		earned: earned(facts)
	}));
}

/** Compute `StatsResponse` directly from already-loaded `AnalyticsHand` rows (zero extra SQL scan, P15.2). */
export function statsFromAnalyticsHands(
	rows: readonly AnalyticsHand[],
	practice: number
): StatsResponse {
	const groups = new Map<number, StatsGroup>();
	for (const row of rows) {
		const bb = row.stats.bigBlind;
		let group = groups.get(bb);
		if (!group) groups.set(bb, (group = { bigBlind: bb, hands: 0, net: 0, vpip: 0, pfr: 0 }));
		group.hands += 1;
		group.net += row.net;
		if (row.stats.vpip) group.vpip += 1;
		if (row.stats.pfr) group.pfr += 1;
	}
	return statsFromGroups([...groups.values()], practice);
}

/** The points of the graph: every hand while they are few, otherwise evenly spread, ending at the last. */
export function graphOf(oldestFirst: readonly AnalyticsHand[]): GraphPoint[] {
	const points: GraphPoint[] = [{ hand: 0, net: 0, bb: 0 }];
	const total = oldestFirst.length;
	const every = Math.max(1, Math.ceil(total / GRAPH_POINTS));
	let net = 0;
	let bb = 0;
	oldestFirst.forEach((hand, i) => {
		net += hand.net;
		bb += hand.net / hand.stats.bigBlind;
		const n = i + 1;
		if (n % every === 0 || n === total) points.push({ hand: n, net, bb: tenth(bb) });
	});
	return points;
}

/** Multi-series graph with Net, All-in EV, Showdown (blue) and Non-showdown (red) curves (P15.2). */
export function deepGraphOf(oldestFirst: readonly AnalyticsHand[]): ExtendedGraphPoint[] {
	const points: ExtendedGraphPoint[] = [
		{
			hand: 0,
			net: 0,
			bb: 0,
			ev_net: 0,
			ev_bb: 0,
			showdown_net: 0,
			showdown_bb: 0,
			non_showdown_net: 0,
			non_showdown_bb: 0
		}
	];
	const total = oldestFirst.length;
	const every = Math.max(1, Math.ceil(total / GRAPH_POINTS));
	let net = 0;
	let bb = 0;
	let evNet = 0;
	let evBb = 0;
	let sdNet = 0;
	let sdBb = 0;
	let nsdNet = 0;
	let nsdBb = 0;
	oldestFirst.forEach((hand, i) => {
		const s = hand.stats;
		const handEv = s.allInEvNet ?? hand.net;
		const handSd = s.showdownNet ?? (s.showdown ? hand.net : 0);
		const handNsd = s.nonShowdownNet ?? (s.showdown ? 0 : hand.net);
		net += hand.net;
		bb += hand.net / s.bigBlind;
		evNet += handEv;
		evBb += handEv / s.bigBlind;
		sdNet += handSd;
		sdBb += handSd / s.bigBlind;
		nsdNet += handNsd;
		nsdBb += handNsd / s.bigBlind;
		const n = i + 1;
		if (n % every === 0 || n === total) {
			points.push({
				hand: n,
				net,
				bb: tenth(bb),
				ev_net: tenth(evNet),
				ev_bb: tenth(evBb),
				showdown_net: sdNet,
				showdown_bb: tenth(sdBb),
				non_showdown_net: nsdNet,
				non_showdown_bb: tenth(nsdBb)
			});
		}
	});
	return points;
}

interface PosAccum {
	hands: number;
	vpip: number;
	pfr: number;
	net: number;
	bb: number;
}

function emptyPositions(list: readonly Position[]): Map<Position, PosAccum> {
	return new Map(list.map((position) => [position, { hands: 0, vpip: 0, pfr: 0, net: 0, bb: 0 }]));
}

function finalizePositions(
	list: readonly Position[],
	map: Map<Position, PosAccum>
): PositionStats[] {
	return list.map((position) => {
		const p = map.get(position)!;
		return {
			position,
			hands: p.hands,
			vpip: percent(p.vpip, p.hands),
			pfr: percent(p.pfr, p.hands),
			net: p.net,
			bb_per_100: p.hands === 0 ? null : tenth((p.bb / p.hands) * 100)
		};
	});
}

/**
 * Deep leak analytics of `newestFirst` (P15.2): all base P11.3 fields plus All-in EV,
 * showdown/non-showdown (blue/red line), expanded leak metrics (C-bet, Fold-to-C-bet,
 * Fold-to-3-bet, 4-bet, Steal, Fold-to-steal, WWSF, Limp, Check-Raise, AFq), and HU vs
 * ring position splits. Served by `GET /api/analytics`.
 */
export function deepAnalyticsOf(
	newestFirst: readonly AnalyticsHand[],
	stats: StatsResponse
): ExtendedAnalyticsResponse {
	const oldestFirst = [...newestFirst].reverse();
	let bbWon = 0;
	let evNetTotal = 0;
	let evBbTotal = 0;
	let sdNetTotal = 0;
	let sdBbTotal = 0;
	let nsdNetTotal = 0;
	let nsdBbTotal = 0;
	let threeBetChances = 0;
	let threeBets = 0;
	let sawFlop = 0;
	let wwsfWon = 0;
	let showdowns = 0;
	let showdownsWon = 0;
	let cbetChances = 0;
	let cbets = 0;
	let foldToCbetChances = 0;
	let foldToCbets = 0;
	let foldToThreeBetChances = 0;
	let foldToThreeBets = 0;
	let fourBetChances = 0;
	let fourBets = 0;
	let stealChances = 0;
	let steals = 0;
	let foldToStealChances = 0;
	let foldToSteals = 0;
	let limpChances = 0;
	let limps = 0;
	let checkRaiseChances = 0;
	let checkRaises = 0;
	const bets = [0, 0, 0];
	const calls = [0, 0, 0];
	const folds = [0, 0, 0];
	const seen = [0, 0, 0];
	const byPosition = emptyPositions(POSITIONS);
	const byHuPosition = emptyPositions(HU_POSITIONS);
	const byRingPosition = emptyPositions(POSITIONS);
	let longestWon = 0;
	let longestLost = 0;
	let run = 0;
	let biggestPotBb = 0;

	for (const hand of oldestFirst) {
		const s = hand.stats;
		const bb = hand.net / s.bigBlind;
		const handEv = s.allInEvNet ?? hand.net;
		const handSd = s.showdownNet ?? (s.showdown ? hand.net : 0);
		const handNsd = s.nonShowdownNet ?? (s.showdown ? 0 : hand.net);
		bbWon += bb;
		evNetTotal += handEv;
		evBbTotal += handEv / s.bigBlind;
		sdNetTotal += handSd;
		sdBbTotal += handSd / s.bigBlind;
		nsdNetTotal += handNsd;
		nsdBbTotal += handNsd / s.bigBlind;

		if (s.threeBetChance) threeBetChances += 1;
		if (s.threeBet) threeBets += 1;
		if (s.streetSeen >= 1) sawFlop += 1;
		if (s.wwsfWon ?? (s.streetSeen >= 1 && hand.net > 0)) wwsfWon += 1;
		if (s.showdown) showdowns += 1;
		if (s.showdownWon) showdownsWon += 1;
		if (s.cbetChance) cbetChances += 1;
		if (s.cbet) cbets += 1;
		if (s.foldToCbetChance) foldToCbetChances += 1;
		if (s.foldToCbet) foldToCbets += 1;
		if (s.foldToThreeBetChance) foldToThreeBetChances += 1;
		if (s.foldToThreeBet) foldToThreeBets += 1;
		if (s.fourBetChance) fourBetChances += 1;
		if (s.fourBet) fourBets += 1;
		if (s.stealChance) stealChances += 1;
		if (s.steal) steals += 1;
		if (s.foldToStealChance) foldToStealChances += 1;
		if (s.foldToSteal) foldToSteals += 1;
		if (s.limpChance) limpChances += 1;
		if (s.limp) limps += 1;
		checkRaiseChances += s.checkRaiseChances ?? 0;
		checkRaises += s.checkRaises ?? 0;

		for (let street = 0; street < 3; street++) {
			bets[street] += s.bets[street];
			calls[street] += s.calls[street];
			if (s.streetSeen > street) seen[street] += 1;
		}
		if (
			s.foldedStreet !== undefined &&
			s.foldedStreet !== null &&
			s.foldedStreet >= 1 &&
			s.foldedStreet <= 3
		) {
			folds[s.foldedStreet - 1] += 1;
		}

		const recordPos = (target: PosAccum | undefined) => {
			if (!target) return;
			target.hands += 1;
			if (s.vpip) target.vpip += 1;
			if (s.pfr) target.pfr += 1;
			target.net += hand.net;
			target.bb += bb;
		};
		recordPos(byPosition.get(s.position));
		if (s.dealtCount === 2) recordPos(byHuPosition.get(s.position));
		else recordPos(byRingPosition.get(s.position));

		run = hand.net > 0 ? Math.max(run, 0) + 1 : hand.net < 0 ? Math.min(run, 0) - 1 : 0;
		longestWon = Math.max(longestWon, run);
		longestLost = Math.max(longestLost, -run);
		if (hand.net > 0) biggestPotBb = Math.max(biggestPotBb, s.pot / s.bigBlind);
	}

	const positions = finalizePositions(POSITIONS, byPosition);
	const hu_positions = finalizePositions(HU_POSITIONS, byHuPosition);
	const ring_positions = finalizePositions(POSITIONS, byRingPosition);

	const streets: ExtendedStreetStats[] = STREETS.map((street, i) => ({
		street,
		seen: seen[i],
		bets: bets[i],
		calls: calls[i],
		folds: folds[i],
		af: factor(bets[i], calls[i]),
		afq: aggFreq(bets[i], calls[i], folds[i])
	}));

	const won = newestFirst.filter((hand) => hand.net > 0);
	const biggest: BigPot[] = [...won]
		.sort((a, b) => b.stats.pot - a.stats.pot || Number(b.handId) - Number(a.handId))
		.slice(0, BIG_POTS)
		.map((hand) => ({
			hand_id: hand.handId,
			pot: hand.stats.pot,
			net: hand.net,
			big_blind: hand.stats.bigBlind,
			at: hand.at
		}));

	const allBets = bets.reduce((a, b) => a + b, 0);
	const allCalls = calls.reduce((a, b) => a + b, 0);
	const allFolds = folds.reduce((a, b) => a + b, 0);
	const totalHands = newestFirst.length;

	return {
		stats,
		bb_won: tenth(bbWon),
		three_bet: percent(threeBets, threeBetChances),
		saw_flop: percent(sawFlop, totalHands),
		wtsd: percent(showdowns, sawFlop),
		wsd: percent(showdownsWon, showdowns),
		af: factor(allBets, allCalls),
		positions,
		hu_positions,
		ring_positions,
		streets,
		biggest_pots: biggest,
		streaks: { longest_won: longestWon, longest_lost: longestLost, current: run },
		badges: badgesOf({
			hands: totalHands,
			showdownsWon,
			threeBets,
			biggestPotBb,
			longestWon,
			bbWon,
			positions: positions.filter((p) => p.hands > 0).length
		}),
		graph: deepGraphOf(oldestFirst),
		all_in_ev_net: tenth(evNetTotal),
		all_in_ev_bb: tenth(evBbTotal),
		all_in_ev_bb_per_100: totalHands === 0 ? null : tenth((evBbTotal / totalHands) * 100),
		showdown_net: sdNetTotal,
		showdown_bb: tenth(sdBbTotal),
		non_showdown_net: nsdNetTotal,
		non_showdown_bb: tenth(nsdBbTotal),
		cbet: percent(cbets, cbetChances),
		fold_to_cbet: percent(foldToCbets, foldToCbetChances),
		fold_to_three_bet: percent(foldToThreeBets, foldToThreeBetChances),
		four_bet: percent(fourBets, fourBetChances),
		steal: percent(steals, stealChances),
		fold_to_steal: percent(foldToSteals, foldToStealChances),
		wwsf: percent(wwsfWon, sawFlop),
		limp: percent(limps, limpChances),
		check_raise: percent(checkRaises, checkRaiseChances),
		afq: aggFreq(allBets, allCalls, allFolds)
	};
}

/**
 * The base P11.3 analytics shape of `newestFirst` (kept exact for legacy fixtures such as
 * `ios-display.spec.ts`). Live `/api/analytics` uses {@link deepAnalyticsOf}.
 */
export function analyticsOf(
	newestFirst: readonly AnalyticsHand[],
	stats: StatsResponse
): AnalyticsResponse {
	const full = deepAnalyticsOf(newestFirst, stats);
	return {
		stats: full.stats,
		bb_won: full.bb_won,
		three_bet: full.three_bet,
		saw_flop: full.saw_flop,
		wtsd: full.wtsd,
		wsd: full.wsd,
		af: full.af,
		positions: full.positions,
		streets: full.streets.map(({ street, seen, bets, calls, af }) => ({
			street,
			seen,
			bets,
			calls,
			af
		})),
		biggest_pots: full.biggest_pots,
		streaks: full.streaks,
		badges: full.badges,
		graph: graphOf([...newestFirst].reverse())
	};
}

/**
 * The analytics from hands replayed through the engine, `played` newest first, as a
 * server without a database works them out: the newest `limit` wallet hands matching `filter`.
 */
export function playerAnalytics(
	played: readonly PlayedHand[],
	playerId: string,
	stats: StatsResponse,
	limit = STATS_HANDS,
	filter?: StatsFilter
): ExtendedAnalyticsResponse {
	const rows: AnalyticsHand[] = [];
	for (const hand of played) {
		if (hand.practice || hand.tournament || rows.length === limit) continue;
		const mine = hand.seats.find((s) => s.playerId === playerId);
		if (!mine) continue;
		const computed = seatStats(replayRecord(hand.record), mine.seat);
		if (!playedHandMatchesFilter(hand, mine.seat, computed.dealtCount, filter)) continue;
		rows.push({
			handId: hand.handId,
			at: hand.at,
			net: mine.net,
			stats: computed
		});
	}
	return deepAnalyticsOf(rows, stats);
}
