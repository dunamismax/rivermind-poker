// Deep leak analytics types, filter query helpers, leak metrics and tournament
// history row formatting (P15.2). Kept separate from `analytics.ts` so every
// P11.3 constant and function held by `ios-display.spec.ts` remains unchanged.

import type {
	AnalyticsResponse,
	GraphPoint,
	Position,
	PositionStats,
	StatsStreet,
	StreetStats,
	TournamentResultItem
} from '../protocol-v2.ts';
import { POSITION_NAMES, STREET_NAMES, type PositionRow } from './analytics.ts';
import { ordinal } from './tournament.ts';

export const STATS_WINDOWS = ['all', '24h', '7d', '30d'] as const;
export type StatsWindow = (typeof STATS_WINDOWS)[number];

export const STATS_WINDOW_LABELS: Readonly<Record<StatsWindow, string>> = {
	all: 'All time',
	'24h': '24h',
	'7d': '7d',
	'30d': '30d'
};

export const STATS_SIZES = ['all', 'hu', '6max', '9max'] as const;
export type StatsSize = (typeof STATS_SIZES)[number];

export const STATS_SIZE_LABELS: Readonly<Record<StatsSize, string>> = {
	all: 'All sizes',
	hu: 'HU',
	'6max': '6-max',
	'9max': '9-max'
};

export const STATS_OPPONENTS = ['all', 'humans', 'bots'] as const;
export type StatsOpponents = (typeof STATS_OPPONENTS)[number];

export const STATS_OPPONENT_LABELS: Readonly<Record<StatsOpponents, string>> = {
	all: 'All opponents',
	humans: 'Humans',
	bots: 'Bots'
};

export interface AnalyticsFilters {
	window: StatsWindow;
	/** Empty string for all stakes, or `"small/big"` such as `"50/100"`. */
	stakes: string;
	size: StatsSize;
	opponents: StatsOpponents;
}

export function defaultAnalyticsFilters(): AnalyticsFilters {
	return {
		window: 'all',
		stakes: '',
		size: 'all',
		opponents: 'all'
	};
}

export function hasActiveAnalyticsFilter(filters: Partial<AnalyticsFilters>): boolean {
	return (
		(filters.window !== undefined && filters.window !== 'all') ||
		Boolean(filters.stakes?.trim()) ||
		(filters.size !== undefined && filters.size !== 'all') ||
		(filters.opponents !== undefined && filters.opponents !== 'all')
	);
}

/** Build query string parameters matching `GET /api/stats` and `GET /api/analytics` (P15.2). */
export function analyticsFilterParams(filters: Partial<AnalyticsFilters> = {}): URLSearchParams {
	const params = new URLSearchParams();
	if (filters.window && filters.window !== 'all') params.set('window', filters.window);
	const stakes = filters.stakes?.trim();
	if (stakes) params.set('stakes', stakes);
	if (filters.size && filters.size !== 'all') params.set('size', filters.size);
	if (filters.opponents && filters.opponents !== 'all') params.set('opponents', filters.opponents);
	return params;
}

/** Multi-series graph point served by Wave 4 `GET /api/analytics` (P15.2). */
export interface ExtendedGraphPoint extends GraphPoint {
	ev_net?: number;
	ev_bb?: number;
	showdown_net?: number;
	showdown_bb?: number;
	non_showdown_net?: number;
	non_showdown_bb?: number;
}

/** Street stats extended with fold count and AFq (P15.2). */
export interface ExtendedStreetStats extends StreetStats {
	folds?: number;
	afq?: number | null;
}

/** Full P15.2 response from `GET /api/analytics` (backwards-compatible with `AnalyticsResponse`). */
export interface ExtendedAnalyticsResponse extends AnalyticsResponse {
	streets: ExtendedStreetStats[];
	graph: ExtendedGraphPoint[];
	all_in_ev_net?: number;
	all_in_ev_bb?: number;
	all_in_ev_bb_per_100?: number | null;
	showdown_net?: number;
	showdown_bb?: number;
	non_showdown_net?: number;
	non_showdown_bb?: number;
	cbet?: number | null;
	fold_to_cbet?: number | null;
	fold_to_three_bet?: number | null;
	four_bet?: number | null;
	steal?: number | null;
	fold_to_steal?: number | null;
	wwsf?: number | null;
	limp?: number | null;
	check_raise?: number | null;
	afq?: number | null;
	hu_positions?: PositionStats[];
	ring_positions?: PositionStats[];
}

export interface MetricTile {
	key: string;
	label: string;
	value: string;
	about: string;
	tone?: 'gold' | 'blue' | 'red' | 'green' | 'neutral';
}

const count = (n: number) => n.toLocaleString('en-US');
const signed = (n: number) => (n > 0 ? `+${count(n)}` : count(n));
const rate = (n: number | null | undefined) =>
	n === null || n === undefined ? '–' : `${n.toFixed(1)}%`;
const factor = (n: number | null | undefined) =>
	n === null || n === undefined ? '–' : n.toFixed(2);
const signedDecimal = (n: number | null | undefined) => {
	if (n === null || n === undefined) return '–';
	const rounded = Math.round(n * 10) / 10;
	return rounded > 0 ? `+${count(rounded)}` : count(rounded);
};

export const LEAKS_TITLE = 'Leak metrics';
export const LEAKS_NOTE =
	'Ten core preflop and postflop frequencies from your filtered wallet hands.';
export const NO_FILTERED_STATS =
	'No wallet hands match the current filters. Clear or widen a filter to see results.';
export const TOURNAMENT_HISTORY_TITLE = 'Tournament history';
export const NO_TOURNAMENT_HISTORY = 'No finished tournaments yet.';

/** Summary tiles for All-in EV, Showdown (blue line) and Non-showdown (red line). */
export function evSummaryLines(a: ExtendedAnalyticsResponse): MetricTile[] {
	const evNet = a.all_in_ev_net ?? a.stats.net;
	const evBb100 = a.all_in_ev_bb_per_100 ?? a.stats.bb_per_100;
	const sdNet = a.showdown_net ?? 0;
	const nsdNet = a.non_showdown_net ?? 0;
	return [
		{
			key: 'all_in_ev',
			label: 'All-in EV',
			value: signedDecimal(evNet),
			about: 'Expected net chips adjusted for all-in equity before the river',
			tone: 'gold'
		},
		{
			key: 'ev_bb_per_100',
			label: 'EV BB/100',
			value: signedDecimal(evBb100),
			about: 'All-in EV win rate in big blinds per 100 hands',
			tone: 'gold'
		},
		{
			key: 'showdown_net',
			label: 'Showdown',
			value: signed(sdNet),
			about: 'Blue line: net chips won or lost in hands that reached showdown',
			tone: 'blue'
		},
		{
			key: 'non_showdown_net',
			label: 'Non-showdown',
			value: signed(nsdNet),
			about: 'Red line: net chips won or lost without reaching showdown',
			tone: 'red'
		}
	];
}

/** All 10 expanded leak metrics from `GET /api/analytics` (P15.2). */
export function leakLines(a: ExtendedAnalyticsResponse): MetricTile[] {
	return [
		{
			key: 'cbet',
			label: 'C-bet%',
			value: rate(a.cbet),
			about: 'Continuation bet: how often you bet an unopened flop after raising preflop'
		},
		{
			key: 'fold_to_cbet',
			label: 'Fold to C-bet%',
			value: rate(a.fold_to_cbet),
			about: 'How often you folded to a flop continuation bet'
		},
		{
			key: 'fold_to_three_bet',
			label: 'Fold to 3-bet%',
			value: rate(a.fold_to_three_bet),
			about: 'How often you folded after opening preflop and facing a 3-bet'
		},
		{
			key: 'four_bet',
			label: '4-bet%',
			value: rate(a.four_bet),
			about: 'How often you 4-bet preflop when facing a 3-bet'
		},
		{
			key: 'steal',
			label: 'Steal%',
			value: rate(a.steal),
			about: 'Attempt to steal: how often you raised first in from Cutoff, Button or Small Blind'
		},
		{
			key: 'fold_to_steal',
			label: 'Fold to steal%',
			value: rate(a.fold_to_steal),
			about: 'How often you folded in the blinds facing an unopened late-position steal'
		},
		{
			key: 'wwsf',
			label: 'WWSF%',
			value: rate(a.wwsf),
			about: 'Won when saw flop: share of hands reaching the flop in which you won chips'
		},
		{
			key: 'limp',
			label: 'Limp%',
			value: rate(a.limp),
			about: 'How often you called the big blind preflop in an unraised pot'
		},
		{
			key: 'check_raise',
			label: 'Check-Raise%',
			value: rate(a.check_raise),
			about: 'How often you raised after checking and facing a bet on a postflop street'
		},
		{
			key: 'afq',
			label: 'AFq',
			value: rate(a.afq),
			about:
				'Aggression frequency: postflop bets and raises as a share of bets, raises, calls and folds'
		}
	];
}

const HU_POSITION_NAMES: Readonly<Partial<Record<Position, string>>> = {
	BTN: 'Button (SB)',
	BB: 'Big blind'
};

/** Format any position stats list (used for HU vs 6/9-max split tables). */
export function positionRowsFrom(list: readonly PositionStats[], headsUp = false): PositionRow[] {
	return list.map((p) => ({
		position: p.position,
		name: (headsUp ? HU_POSITION_NAMES[p.position] : undefined) ?? POSITION_NAMES[p.position],
		hands: count(p.hands),
		vpip: rate(p.vpip),
		pfr: rate(p.pfr),
		bb: p.bb_per_100 === null ? '–' : signed(p.bb_per_100)
	}));
}

export interface ExtendedStreetRow {
	street: StatsStreet;
	name: string;
	seen: string;
	af: string;
	afq: string;
}

export function extendedStreetRows(a: ExtendedAnalyticsResponse): ExtendedStreetRow[] {
	return a.streets.map((s) => ({
		street: s.street,
		name: STREET_NAMES[s.street],
		seen: count(s.seen),
		af: factor(s.af),
		afq: rate(s.afq)
	}));
}

export interface TournamentHistoryRow {
	key: string;
	placeLabel: string;
	buyInLabel: string;
	prizeLabel: string;
	net: number;
	netLabel: string;
	dateLabel: string;
	won: boolean;
	cashed: boolean;
}

/** Format one finished tournament row for `/stats` and `/profile` (P15.2). */
export function tournamentHistoryRow(item: TournamentResultItem): TournamentHistoryRow {
	const net = item.prize - item.buy_in;
	return {
		key: `${item.table_id}:${item.at}`,
		placeLabel: `${ordinal(item.place)} of ${count(item.entrants)}`,
		buyInLabel: item.buy_in === 0 ? 'Free' : count(item.buy_in),
		prizeLabel: item.prize > 0 ? count(item.prize) : '–',
		net,
		netLabel: signed(net),
		dateLabel: new Date(item.at * 1000).toLocaleDateString('en-US', {
			month: 'short',
			day: 'numeric'
		}),
		won: item.place === 1,
		cashed: item.prize > 0
	};
}
