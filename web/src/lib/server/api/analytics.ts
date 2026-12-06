/**
 * A guest's deeper figures (P11.3): 3-bets, how often they see the flop and reach and win
 * a showdown, aggression by street, the figures by position, the largest pots won, runs
 * of won and lost hands, play-money milestones and a graph of what play has won them.
 *
 * Worked out from the same wallet hands as the stats (`stats.ts`), newest
 * {@link STATS_HANDS} first, and from what the table store keeps on each seat's
 * `hand_players` row (`seatStats`), so the database only reads rows. A server without
 * a database replays its hands into the same rows; `analytics.db.spec.ts` holds the two
 * to each other. Practice hands never count, and free chips (P11.2) never could: these
 * are hands' results alone.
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
import { POSITIONS, seatStats, STATS_HANDS, type SeatStats } from './stats.ts';

/** One wallet hand of the player's, as the analytics read it. */
export interface AnalyticsHand {
	handId: string;
	/** When it ended, in seconds since the epoch. */
	at: number;
	net: number;
	stats: SeatStats;
}

/** The most points the graph sends: enough for a smooth line at any width. */
export const GRAPH_POINTS = 300;
/** The largest pots won that are listed. */
export const BIG_POTS = 5;

const STREETS = ['flop', 'turn', 'river'] as const;

/** A share of `count` in `of`, as a percentage to one decimal place. */
function percent(count: number, of: number): number | null {
	return of === 0 ? null : Math.round((count / of) * 1000) / 10;
}

/** Bets and raises for each call, to two decimal places. */
function factor(bets: number, calls: number): number | null {
	return calls === 0 ? null : Math.round((bets / calls) * 100) / 100;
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

/** The analytics of `newestFirst`, the player's wallet hands; `stats` is `GET /api/stats` over them. */
export function analyticsOf(
	newestFirst: readonly AnalyticsHand[],
	stats: StatsResponse
): AnalyticsResponse {
	const oldestFirst = [...newestFirst].reverse();
	let bbWon = 0;
	let threeBetChances = 0;
	let threeBets = 0;
	let sawFlop = 0;
	let showdowns = 0;
	let showdownsWon = 0;
	const bets = [0, 0, 0];
	const calls = [0, 0, 0];
	const seen = [0, 0, 0];
	const byPosition = new Map(
		POSITIONS.map((position) => [position, { hands: 0, vpip: 0, pfr: 0, net: 0, bb: 0 }])
	);
	let longestWon = 0;
	let longestLost = 0;
	let run = 0;
	let biggestPotBb = 0;
	for (const hand of oldestFirst) {
		const s = hand.stats;
		const bb = hand.net / s.bigBlind;
		bbWon += bb;
		if (s.threeBetChance) threeBetChances += 1;
		if (s.threeBet) threeBets += 1;
		if (s.streetSeen >= 1) sawFlop += 1;
		if (s.showdown) showdowns += 1;
		if (s.showdownWon) showdownsWon += 1;
		for (let street = 0; street < 3; street++) {
			bets[street] += s.bets[street];
			calls[street] += s.calls[street];
			if (s.streetSeen > street) seen[street] += 1;
		}
		const place = byPosition.get(s.position)!;
		place.hands += 1;
		if (s.vpip) place.vpip += 1;
		if (s.pfr) place.pfr += 1;
		place.net += hand.net;
		place.bb += bb;
		run = hand.net > 0 ? Math.max(run, 0) + 1 : hand.net < 0 ? Math.min(run, 0) - 1 : 0;
		longestWon = Math.max(longestWon, run);
		longestLost = Math.max(longestLost, -run);
		if (hand.net > 0) biggestPotBb = Math.max(biggestPotBb, s.pot / s.bigBlind);
	}
	const positions: PositionStats[] = POSITIONS.map((position) => {
		const p = byPosition.get(position)!;
		return {
			position,
			hands: p.hands,
			vpip: percent(p.vpip, p.hands),
			pfr: percent(p.pfr, p.hands),
			net: p.net,
			bb_per_100: p.hands === 0 ? null : tenth((p.bb / p.hands) * 100)
		};
	});
	const streets: StreetStats[] = STREETS.map((street, i) => ({
		street,
		seen: seen[i],
		bets: bets[i],
		calls: calls[i],
		af: factor(bets[i], calls[i])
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
	return {
		stats,
		bb_won: tenth(bbWon),
		three_bet: percent(threeBets, threeBetChances),
		saw_flop: percent(sawFlop, newestFirst.length),
		wtsd: percent(showdowns, sawFlop),
		wsd: percent(showdownsWon, showdowns),
		af: factor(allBets, allCalls),
		positions,
		streets,
		biggest_pots: biggest,
		streaks: { longest_won: longestWon, longest_lost: longestLost, current: run },
		badges: badgesOf({
			hands: newestFirst.length,
			showdownsWon,
			threeBets,
			biggestPotBb,
			longestWon,
			bbWon,
			positions: positions.filter((p) => p.hands > 0).length
		}),
		graph: graphOf(oldestFirst)
	};
}

/**
 * The analytics from hands replayed through the engine, `played` newest first, as a
 * server without a database works them out: the newest `limit` wallet hands.
 */
export function playerAnalytics(
	played: readonly PlayedHand[],
	playerId: string,
	stats: StatsResponse,
	limit = STATS_HANDS
): AnalyticsResponse {
	const rows: AnalyticsHand[] = [];
	for (const hand of played) {
		if (hand.practice || hand.tournament || rows.length === limit) continue;
		const mine = hand.seats.find((s) => s.playerId === playerId);
		if (!mine) continue;
		rows.push({
			handId: hand.handId,
			at: hand.at,
			net: mine.net,
			stats: seatStats(replayRecord(hand.record), mine.seat)
		});
	}
	return analyticsOf(rows, stats);
}
