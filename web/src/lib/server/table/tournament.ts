// Play-money tournaments (P11.6, D-1): a Sit-and-Go at one table of 2 to 9 seats.
//
// A tournament is a table in tournament mode (table.ts) and this state, which the
// runner keeps with the table's lobby settings, so it is saved with every change and
// survives a restart with the table. It is pure: the runner calls it under its lock.
//
// - **Registering:** people take seats with the tournament's starting stack, paying the
//   buy-in from their wallet (0 for a free one). The host may start once two are
//   seated, filling the empty seats with labelled bots of the kind chosen, or it starts
//   by itself when every seat is taken.
// - **Running:** the blinds go up every `level_seconds` from the start, applied
//   between hands (`LEVELS`). A player out of chips is eliminated when the hand ends and
//   takes the lowest place left; a player who leaves forfeits the same way.
// - **Finished:** once one player has chips, or no person has (bots' order then
//   decided by their chips, so nobody waits on bots playing bots), every place is set
//   and the prize pool is paid: the buy-in times the entrants, bots included (their
//   entries are the house's, as bots' stacks are at cash tables), split by `PAYOUTS`.
//   A place a bot takes pays nothing. Chips are play money only, never anything else.
//
// The state is JSON with snake_case keys, read back by `tournamentFromJson`, which
// refuses anything malformed rather than guess.

import type { Departure, Table } from './table.ts';

/** The starting stack, in tournament chips: 75 big blinds at the first level. */
export const START_STACK = 1500;
/** Play-chip buy-ins a host may choose; 0 is a free tournament, which pays no prize. */
export const BUY_INS: readonly number[] = [0, 1000, 5000, 10000];
/** Level lengths a host may choose, in seconds: turbo and regular. */
export const LEVEL_SECONDS: readonly number[] = [180, 300];
/** How long a finished tournament's table stays open for its results. */
export const RESULTS_SECONDS = 300;

/** Small blind, big blind and ante of each level; the last one stays. */
export const LEVELS: readonly (readonly [number, number, number])[] = [
	[10, 20, 0],
	[15, 30, 0],
	[25, 50, 0],
	[50, 100, 0],
	[75, 150, 10],
	[100, 200, 20],
	[150, 300, 30],
	[200, 400, 50],
	[300, 600, 75],
	[400, 800, 100],
	[600, 1200, 150],
	[800, 1600, 200],
	[1000, 2000, 250],
	[1500, 3000, 400],
	[2000, 4000, 500],
	[3000, 6000, 750],
	[4000, 8000, 1000],
	[6000, 12000, 1500],
	[8000, 16000, 2000],
	[10000, 20000, 2500]
];

/** The prize pool's split by entrants, in percent from first place. */
export function payoutsFor(entrants: number): number[] {
	if (entrants <= 3) return [100];
	if (entrants <= 6) return [65, 35];
	if (entrants <= 9) return [50, 30, 20];
	if (entrants <= 18) return [40, 25, 15, 12, 8];
	return [35, 22, 15, 11, 9, 8];
}

export type TournamentStatus = 'registering' | 'running' | 'finished' | 'cancelled';

/** Someone who played: a person, or a bot by its kind. */
export interface Entrant {
	player_id: string;
	name: string;
	bot: string | null;
}

export interface Placed extends Entrant {
	/** 1 for the winner. */
	place: number;
	/** Play chips won; 0 out of the money, and always 0 for a bot. */
	prize: number;
}

export interface TournamentState {
	format: 1;
	kind: 'sng';
	status: TournamentStatus;
	/** Play chips each person paid to enter. */
	buy_in: number;
	start_stack: number;
	level_seconds: number;
	/** The level the table's blinds are at, from 0. */
	level: number;
	/** The person who made it, who may start it early. */
	host: string;
	/** The kind of bot that fills the empty seats at an early start, or null for none. */
	fill: string | null;
	/** Seconds since the epoch; null until it starts. */
	started_at: number | null;
	finished_at: number | null;
	/** Everyone dealt in at the start, in seat order. */
	entrants: Entrant[];
	/** The places set so far, worst first as they fall, then the rest at the finish. */
	places: Placed[];
	/** The prize pool in play chips, set at the start. */
	pool: number;
	/** The pool's split in percent, from first place. */
	payouts: number[];
	/**
	 * At a table of a multi-table tournament (P11.6), its id: the tournament's coordinator
	 * (mtt.ts) places, balances and pays, and this copy of its state only follows it.
	 */
	mtt?: string;
}

export function newTournament(options: {
	buyIn: number;
	levelSeconds: number;
	host: string;
	fill: string | null;
}): TournamentState {
	if (!BUY_INS.includes(options.buyIn)) throw new RangeError('not a tournament buy-in');
	if (!LEVEL_SECONDS.includes(options.levelSeconds)) throw new RangeError('not a level length');
	return {
		format: 1,
		kind: 'sng',
		status: 'registering',
		buy_in: options.buyIn,
		start_stack: START_STACK,
		level_seconds: options.levelSeconds,
		level: 0,
		host: options.host,
		fill: options.fill,
		started_at: null,
		finished_at: null,
		entrants: [],
		places: [],
		pool: 0,
		payouts: []
	};
}

/** The level a tournament started at `started` is at by `now`. */
export function levelAt(state: TournamentState, now: number): number {
	if (state.started_at === null) return 0;
	const elapsed = Math.max(0, now - state.started_at);
	return Math.min(LEVELS.length - 1, Math.floor(elapsed / state.level_seconds));
}

/** When the level after the current one begins, or null at the last level or before the start. */
export function nextLevelAt(state: TournamentState): number | null {
	if (state.started_at === null || state.level >= LEVELS.length - 1) return null;
	return state.started_at + (state.level + 1) * state.level_seconds;
}

/** Put the table's blinds at the level due by `now`. Call between hands. */
export function applyLevel(state: TournamentState, table: Table, now: number): void {
	if (state.status !== 'running') return;
	state.level = levelAt(state, now);
	const [small, big, ante] = LEVELS[state.level];
	table.setStakes(small, big, ante);
}

/** Start: everyone seated is an entrant; the pool and its split are fixed now. */
export function startTournament(state: TournamentState, table: Table, now: number): void {
	if (state.status !== 'registering') throw new RangeError('the tournament is not registering');
	const seated = table.players();
	if (seated.length < 2) throw new RangeError('a tournament needs two players');
	state.status = 'running';
	state.started_at = now;
	state.entrants = seated.map(([, p]) => ({ player_id: p.playerId, name: p.name, bot: p.bot }));
	state.pool = state.buy_in * state.entrants.length;
	state.payouts = payoutsFor(state.entrants.length);
	table.tournament = true;
	applyLevel(state, table, now);
}

/** The prize for a place, the pool's remainder going to first. */
export function prizeFor(state: Pick<TournamentState, 'payouts' | 'pool'>, place: number): number {
	const share = state.payouts[place - 1];
	if (share === undefined || state.pool === 0) return 0;
	let prize = Math.floor((state.pool * share) / 100);
	if (place === 1) {
		const paid = state.payouts.reduce((sum, s) => sum + Math.floor((state.pool * s) / 100), 0);
		prize += state.pool - paid;
	}
	return prize;
}

export function placed(
	state: Pick<TournamentState, 'payouts' | 'pool'>,
	entrant: Entrant,
	place: number
): Placed {
	const prize = entrant.bot === null ? prizeFor(state, place) : 0;
	return { ...entrant, place, prize };
}

/** The entrants still in: not yet placed. */
export function remaining(state: Pick<TournamentState, 'entrants' | 'places'>): Entrant[] {
	const out = new Set(state.places.map((p) => p.player_id));
	return state.entrants.filter((e) => !out.has(e.player_id));
}

/**
 * Give each entrant who left the table (busted or forfeited) the lowest place left,
 * in the order they left. Returns the places set.
 */
export function eliminate(state: TournamentState, departures: readonly Departure[]): Placed[] {
	if (state.status !== 'running') return [];
	const set: Placed[] = [];
	for (const departure of departures) {
		const entrant = remaining(state).find((e) => e.player_id === departure.playerId);
		if (entrant === undefined) continue;
		const result = placed(state, entrant, remaining(state).length);
		state.places.push(result);
		set.push(result);
	}
	return set;
}

/** Whether play is over: one entrant left, or no person among those left. */
export function decided(state: TournamentState): boolean {
	if (state.status !== 'running') return false;
	const left = remaining(state);
	return left.length <= 1 || left.every((e) => e.bot !== null);
}

/**
 * Finish: the entrants still in take the top places by the chips they hold at `table`
 * (the most first; a tie by seat order). Returns the places set now.
 */
export function finishTournament(state: TournamentState, table: Table, now: number): Placed[] {
	const left = remaining(state);
	const chips = (playerId: string): number => {
		const seat = table.seatOf(playerId);
		return seat === null ? 0 : table.stackOf(seat) + table.inPotOf(seat);
	};
	const order = [...left].sort((a, b) => chips(b.player_id) - chips(a.player_id));
	const set = order.map((entrant, i) => placed(state, entrant, i + 1));
	state.places.push(...[...set].reverse());
	state.status = 'finished';
	state.finished_at = now;
	return set;
}

/** The places in order, first place first. */
export function standings(state: TournamentState): Placed[] {
	return [...state.places].sort((a, b) => a.place - b.place);
}

class Bad extends Error {}

function int(value: unknown, what: string, min = 0): number {
	if (!Number.isSafeInteger(value) || (value as number) < min) throw new Bad(what);
	return value as number;
}

function num(value: unknown, what: string): number | null {
	if (value === null) return null;
	if (typeof value !== 'number' || !Number.isFinite(value)) throw new Bad(what);
	return value;
}

function entrant(value: unknown): Entrant {
	if (typeof value !== 'object' || value === null) throw new Bad('an entrant');
	const e = value as Record<string, unknown>;
	if (typeof e.player_id !== 'string' || typeof e.name !== 'string') throw new Bad('an entrant');
	if (e.bot !== null && typeof e.bot !== 'string') throw new Bad("an entrant's bot");
	return { player_id: e.player_id, name: e.name, bot: e.bot };
}

/** Read a saved tournament; throws `RangeError` for a malformed one. */
export function tournamentFromJson(value: unknown): TournamentState {
	try {
		if (typeof value !== 'object' || value === null) throw new Bad('not an object');
		const t = value as Record<string, unknown>;
		if (t.format !== 1 || t.kind !== 'sng') throw new Bad('an unknown format');
		const statuses: readonly TournamentStatus[] = [
			'registering',
			'running',
			'finished',
			'cancelled'
		];
		if (!statuses.includes(t.status as TournamentStatus)) throw new Bad('status');
		if (typeof t.host !== 'string') throw new Bad('host');
		if (t.fill !== null && typeof t.fill !== 'string') throw new Bad('fill');
		if (!Array.isArray(t.entrants) || !Array.isArray(t.places) || !Array.isArray(t.payouts)) {
			throw new Bad('lists');
		}
		const levelSeconds = int(t.level_seconds, 'level_seconds', 1);
		return {
			format: 1,
			kind: 'sng',
			status: t.status as TournamentStatus,
			buy_in: int(t.buy_in, 'buy_in'),
			start_stack: int(t.start_stack, 'start_stack', 1),
			level_seconds: levelSeconds,
			level: Math.min(LEVELS.length - 1, int(t.level, 'level')),
			host: t.host,
			fill: t.fill as string | null,
			started_at: num(t.started_at, 'started_at'),
			finished_at: num(t.finished_at, 'finished_at'),
			entrants: t.entrants.map(entrant),
			places: t.places.map((p) => {
				const base = entrant(p);
				const r = p as Record<string, unknown>;
				return { ...base, place: int(r.place, 'place', 1), prize: int(r.prize, 'prize') };
			}),
			pool: int(t.pool, 'pool'),
			payouts: t.payouts.map((p) => int(p, 'payouts')),
			...(typeof t.mtt === 'string' ? { mtt: t.mtt } : {})
		};
	} catch (error) {
		if (error instanceof Bad) {
			throw new RangeError(`bad tournament: ${error.message}`, { cause: error });
		}
		throw error;
	}
}
