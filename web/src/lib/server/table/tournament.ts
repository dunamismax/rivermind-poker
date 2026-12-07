// Play-money tournaments (P11.6, P16.1, P16.2, D-1): a Sit-and-Go at one table of 2 to 9 seats
// and shared TDA-grade rules for multi-table tournaments.
//
// A tournament is a table in tournament mode (table.ts) and this state, which the
// runner keeps with the table's lobby settings, so it is saved with every change and
// survives a restart with the table. It is pure: the runner calls it under its lock.
//
// - **Registering:** people take seats with the tournament's starting stack, paying the
//   buy-in from their wallet (0 for a free one). The host may start once two are
//   seated, filling the empty seats with labelled bots of the kind chosen, or it starts
//   by itself when every seat is taken.
// - **Running:** the blinds go up every `level_seconds` of active play (paused cleanly
//   across breaks and server maintenance restarts, P16.1), applied between hands
//   (`LEVELS`). Supports classic per-seat antes and Big-Blind Ante (`ante_mode: 'bba'`),
//   optional synchronized 5-minute breaks, optional late registration, re-entry, add-on,
//   structure presets (`standard`, `turbo`, `hyper`, `shootout`), and Progressive
//   Knockout (`pko: true`) play-chip bounties (P16.2).
// - **Finished:** once one player has chips, or no person has (bots' order then
//   decided by their chips, so nobody waits on bots playing bots), every place is set
//   and the prize pool is paid: the prize contribution times the entries, bots included
//   (their entries are the house's, as bots' stacks are at cash tables), split by
//   `PAYOUTS`. A place a bot takes pays nothing. Chips are play money only, never
//   anything else (D-1).
//
// The state is JSON with snake_case keys, read back by `tournamentFromJson`, which
// refuses anything malformed rather than guess.

import type { Departure, Table } from './table.ts';

/** The default starting stack, in tournament chips: 75 big blinds at the first level. */
export const START_STACK = 1500;
/** Play-chip buy-ins a host may choose; 0 is a free tournament, which pays no prize. */
export const BUY_INS: readonly number[] = [0, 1000, 5000, 10000];
/** Level lengths advertised in `GET /api/config`, in seconds: turbo and regular. */
export const LEVEL_SECONDS: readonly number[] = [180, 300];
/** All level lengths accepted across structure presets (including 90s hyper-turbo, P16.2). */
export const ALLOWED_LEVEL_SECONDS: readonly number[] = [90, 180, 300];
/** How long a finished tournament's table stays open for its results. */
export const RESULTS_SECONDS = 300;
/** Default synchronized break duration in seconds (5 minutes, P16.1). */
export const DEFAULT_BREAK_SECONDS = 300;
/** Default re-entry/add-on level window when enabled without an explicit `late_reg_levels`. */
export const DEFAULT_REENTRY_LEVELS = 3;

export const TOURNAMENT_STRUCTURES = ['standard', 'turbo', 'hyper', 'shootout'] as const;
export type TournamentStructure = (typeof TOURNAMENT_STRUCTURES)[number];

export const ANTE_MODES = ['classic', 'bba'] as const;
export type AnteMode = (typeof ANTE_MODES)[number];

/** Structure presets defining starting stack and blind speed (P16.2). */
export const STRUCTURE_PRESETS: Readonly<
	Record<
		TournamentStructure,
		{ readonly startStack: number; readonly levelSeconds: number; readonly seats?: number }
	>
> = {
	standard: { startStack: 1500, levelSeconds: 300 },
	turbo: { startStack: 1500, levelSeconds: 180 },
	hyper: { startStack: 500, levelSeconds: 90 },
	shootout: { startStack: 1500, levelSeconds: 180, seats: 2 }
};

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

/** One entry in a tournament's blind schedule preview (`GET /api/tournaments/:id`, P16.1). */
export interface BlindScheduleLevel {
	level: number;
	small_blind: number;
	big_blind: number;
	ante: number;
	ante_mode: AnteMode;
	duration_seconds: number;
	is_break_after: boolean;
}

export interface TournamentClockState {
	status: TournamentStatus;
	level_seconds: number;
	level: number;
	started_at: number | null;
	elapsed_seconds?: number;
	clock_resumed_at?: number | null;
	break_every_levels?: number;
	break_seconds?: number;
	break_until?: number | null;
	last_break_level?: number;
}

export interface TournamentState extends TournamentClockState {
	format: 1;
	kind: 'sng';
	/** Play chips each person paid to enter. */
	buy_in: number;
	start_stack: number;
	/** The person who made it, who may start it early. */
	host: string;
	/** The kind of bot that fills the empty seats at an early start, or null for none. */
	fill: string | null;
	finished_at: number | null;
	/** Everyone dealt in at the start (plus any late registrants), in seat order. */
	entrants: Entrant[];
	/** The places set so far, worst first as they fall, then the rest at the finish. */
	places: Placed[];
	/** The prize pool in play chips, updated on start, late reg, re-entry and add-on. */
	pool: number;
	/** The pool's split in percent, from first place. */
	payouts: number[];
	/**
	 * At a table of a multi-table tournament (P11.6), its id: the tournament's coordinator
	 * (mtt.ts) places, balances and pays, and this copy of its state only follows it.
	 */
	mtt?: string;
	/** Structure preset (`standard`, `turbo`, `hyper`, `shootout`, P16.2). */
	structure?: TournamentStructure;
	/** Ante format: classic per-seat or Big-Blind Ante (`bba`, P16.1). */
	ante_mode?: AnteMode;
	/** Number of opening levels where late registration is allowed (0 = off, P16.2). */
	late_reg_levels?: number;
	/** Whether busted players may re-enter during the re-entry window (P16.2). */
	reentry_allowed?: boolean;
	/** Maximum re-entries per player when `reentry_allowed` is true (default 1). */
	max_reentries?: number;
	/** Re-entries used per player id. */
	reentries?: Record<string, number>;
	/** Whether seated players may buy one play-chip add-on (P16.2). */
	addon_allowed?: boolean;
	/** Tournament chips granted by an add-on (defaults to `start_stack`). */
	addon_chips?: number;
	/** Play-chip wallet cost of an add-on (defaults to `buy_in`). */
	addon_cost?: number;
	/** Player ids who have already taken their add-on. */
	addons?: string[];
	/** Progressive Knockout bounty mode (50% prize pool / 50% starting bounty, P16.2). */
	pko?: boolean;
	/** Current live bounty in play chips per player id (`pko: true`). */
	bounties?: Record<string, number>;
	/** Cumulative direct knockout bounties won in play chips per player id (`pko: true`). */
	bounties_won?: Record<string, number>;
	/** Total entries including re-entries (for accurate prize accounting). */
	total_entries?: number;
}

export interface NewTournamentOptions {
	buyIn: number;
	levelSeconds: number;
	host: string;
	fill: string | null;
	structure?: TournamentStructure;
	anteMode?: AnteMode;
	breakEveryLevels?: number;
	breakSeconds?: number;
	lateRegLevels?: number;
	reentryAllowed?: boolean;
	maxReentries?: number;
	addonAllowed?: boolean;
	addonChips?: number;
	addonCost?: number;
	pko?: boolean;
}

/** Starting play-chip bounty per entrant for PKO (50% of buy-in), or 0 for non-PKO. */
export function startingBountyFor(buyIn: number, pko = false): number {
	return pko && buyIn > 0 ? Math.floor(buyIn / 2) : 0;
}

/** Prize-pool contribution per entry (100% for normal, 50% for PKO). */
export function prizeContributionFor(buyIn: number, pko = false): number {
	return buyIn - startingBountyFor(buyIn, pko);
}

/** Resolve small blind, big blind and ante for 0-based `level`, honoring Big-Blind Ante (P16.1). */
export function levelStakes(
	state: Pick<TournamentState, 'ante_mode'>,
	level: number
): readonly [number, number, number] {
	const idx = Math.max(0, Math.min(LEVELS.length - 1, level));
	const [small, big, rawAnte] = LEVELS[idx];
	if (state.ante_mode === 'bba') {
		return [small, big, rawAnte > 0 ? big : 0];
	}
	return [small, big, rawAnte];
}

/** Build the full blind schedule preview for `GET /api/tournaments/:id` (P16.1). */
export function blindSchedulePreview(
	state: Pick<TournamentState, 'level_seconds' | 'ante_mode' | 'break_every_levels'>
): BlindScheduleLevel[] {
	const anteMode: AnteMode = state.ante_mode === 'bba' ? 'bba' : 'classic';
	const breakEvery = state.break_every_levels ?? 0;
	return LEVELS.map((_, idx) => {
		const [small, big, ante] = levelStakes(state, idx);
		const levelNum = idx + 1;
		return {
			level: levelNum,
			small_blind: small,
			big_blind: big,
			ante,
			ante_mode: anteMode,
			duration_seconds: state.level_seconds,
			is_break_after: breakEvery > 0 && levelNum < LEVELS.length && levelNum % breakEvery === 0
		};
	});
}

export function newTournament(options: NewTournamentOptions): TournamentState {
	if (!BUY_INS.includes(options.buyIn)) throw new RangeError('not a tournament buy-in');
	const structure: TournamentStructure = options.structure ?? 'standard';
	if (!TOURNAMENT_STRUCTURES.includes(structure)) {
		throw new RangeError('not a tournament structure');
	}
	const preset = STRUCTURE_PRESETS[structure];
	const levelSeconds = options.levelSeconds;
	if (!ALLOWED_LEVEL_SECONDS.includes(levelSeconds)) throw new RangeError('not a level length');
	const anteMode: AnteMode = options.anteMode ?? 'classic';
	if (!ANTE_MODES.includes(anteMode)) throw new RangeError('not an ante mode');
	const startStack = preset.startStack;
	const state: TournamentState = {
		format: 1,
		kind: 'sng',
		status: 'registering',
		buy_in: options.buyIn,
		start_stack: startStack,
		level_seconds: levelSeconds,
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
	if (options.structure !== undefined) state.structure = structure;
	if (options.anteMode !== undefined) state.ante_mode = anteMode;
	if (options.breakEveryLevels && options.breakEveryLevels > 0) {
		state.break_every_levels = options.breakEveryLevels;
		state.break_seconds = options.breakSeconds ?? DEFAULT_BREAK_SECONDS;
	}
	if (options.lateRegLevels && options.lateRegLevels > 0) {
		state.late_reg_levels = options.lateRegLevels;
	}
	if (options.reentryAllowed) {
		state.reentry_allowed = true;
		state.max_reentries = options.maxReentries ?? 1;
		state.reentries = {};
	}
	if (options.addonAllowed) {
		state.addon_allowed = true;
		state.addon_chips = options.addonChips ?? startStack;
		state.addon_cost = options.addonCost ?? options.buyIn;
		state.addons = [];
	}
	if (options.pko) {
		state.pko = true;
		state.bounties = {};
		state.bounties_won = {};
	}
	return state;
}

/** Whether the tournament is currently in a synchronized break at `now`. */
export function isOnBreak(state: Pick<TournamentClockState, 'break_until'>, now: number): boolean {
	return typeof state.break_until === 'number' && now < state.break_until;
}

/**
 * Total active play seconds elapsed on the blind clock at `now` (P16.1):
 * excludes breaks and server maintenance downtime while paused.
 */
export function activeElapsedSeconds(
	state: Pick<
		TournamentClockState,
		'started_at' | 'elapsed_seconds' | 'clock_resumed_at' | 'break_until'
	>,
	now: number
): number {
	if (state.started_at === null) return 0;
	if (state.elapsed_seconds !== undefined) {
		if (
			state.clock_resumed_at !== null &&
			state.clock_resumed_at !== undefined &&
			!isOnBreak(state, now)
		) {
			return state.elapsed_seconds + Math.max(0, now - state.clock_resumed_at);
		}
		return state.elapsed_seconds;
	}
	return Math.max(0, now - state.started_at);
}

/** Freeze the blind clock at `now` (used for synchronized breaks and server shutdown, P16.1). */
export function pauseBlindClock(state: TournamentClockState, now: number): void {
	if (state.status !== 'running' || state.started_at === null) return;
	state.elapsed_seconds = activeElapsedSeconds(state, now);
	state.clock_resumed_at = null;
}

/** Resume a paused blind clock at `now` (after a break or restart, P16.1). */
export function resumeBlindClock(state: TournamentClockState, now: number): void {
	if (state.status !== 'running' || state.started_at === null) return;
	if (state.elapsed_seconds === undefined) {
		state.elapsed_seconds = Math.max(0, now - state.started_at);
	}
	state.clock_resumed_at = now;
}

/** The level a tournament is at by `now`, honoring the restart-paused clock. */
export function levelAt(
	state: Pick<
		TournamentClockState,
		'started_at' | 'level_seconds' | 'elapsed_seconds' | 'clock_resumed_at' | 'break_until'
	>,
	now: number
): number {
	if (state.started_at === null) return 0;
	const elapsed = activeElapsedSeconds(state, now);
	return Math.min(LEVELS.length - 1, Math.floor(elapsed / state.level_seconds));
}

/** When the level after the current one begins, or null at the last level, before start, or while paused. */
export function nextLevelAt(
	state: Pick<
		TournamentClockState,
		| 'started_at'
		| 'level'
		| 'level_seconds'
		| 'elapsed_seconds'
		| 'clock_resumed_at'
		| 'break_until'
	>,
	now?: number
): number | null {
	if (state.started_at === null || state.level >= LEVELS.length - 1) return null;
	if (typeof state.break_until === 'number' && (now === undefined || now < state.break_until)) {
		return null;
	}
	if (state.elapsed_seconds !== undefined) {
		if (state.clock_resumed_at === null || state.clock_resumed_at === undefined) return null;
		const remainingInLevel = (state.level + 1) * state.level_seconds - state.elapsed_seconds;
		return state.clock_resumed_at + remainingInLevel;
	}
	return state.started_at + (state.level + 1) * state.level_seconds;
}

/**
 * Advance or start a synchronized break if `break_every_levels` is configured (P16.1).
 * Returns true while the tournament should pause dealing for an active break.
 */
export function syncBreak(state: TournamentClockState, now: number): boolean {
	if (state.status !== 'running' || state.started_at === null) return false;
	if (typeof state.break_until === 'number') {
		if (now < state.break_until) return true;
		state.break_until = null;
		resumeBlindClock(state, now);
		return false;
	}
	const every = state.break_every_levels ?? 0;
	if (every <= 0) return false;
	const dueLevel = levelAt(state, now);
	const boundary = Math.floor(dueLevel / every) * every;
	if (boundary > 0 && boundary > (state.last_break_level ?? 0)) {
		state.elapsed_seconds = boundary * state.level_seconds;
		state.clock_resumed_at = null;
		state.level = boundary;
		state.last_break_level = boundary;
		state.break_until = now + (state.break_seconds ?? DEFAULT_BREAK_SECONDS);
		return true;
	}
	return false;
}

/** Put the table's blinds at the level due by `now`. Call between hands. */
export function applyLevel(state: TournamentState, table: Table, now: number): void {
	if (state.status !== 'running') return;
	state.level = levelAt(state, now);
	const [small, big, ante] = levelStakes(state, state.level);
	table.bigBlindAnte = state.ante_mode === 'bba';
	table.setStakes(small, big, ante);
}

/** Start: everyone seated is an entrant; the pool, bounties and split are set now. */
export function startTournament(state: TournamentState, table: Table, now: number): void {
	if (state.status !== 'registering') throw new RangeError('the tournament is not registering');
	const seated = table.players();
	if (seated.length < 2) throw new RangeError('a tournament needs two players');
	state.status = 'running';
	state.started_at = now;
	state.elapsed_seconds = 0;
	state.clock_resumed_at = now;
	state.entrants = seated.map(([, p]) => ({ player_id: p.playerId, name: p.name, bot: p.bot }));
	state.total_entries = state.entrants.length;
	const prizeEach = prizeContributionFor(state.buy_in, state.pko === true);
	state.pool = prizeEach * state.entrants.length;
	state.payouts = payoutsFor(state.entrants.length);
	if (state.pko) {
		const startBounty = startingBountyFor(state.buy_in, true);
		state.bounties = {};
		state.bounties_won = {};
		for (const e of state.entrants) {
			state.bounties[e.player_id] = startBounty;
			state.bounties_won[e.player_id] = 0;
		}
	}
	table.tournament = true;
	table.bigBlindAnte = state.ante_mode === 'bba';
	applyLevel(state, table, now);
}

/** Whether late registration is currently open for this tournament (P16.2). */
export function isLateRegOpen(
	state: Pick<
		TournamentState,
		| 'status'
		| 'started_at'
		| 'level_seconds'
		| 'elapsed_seconds'
		| 'clock_resumed_at'
		| 'break_until'
		| 'late_reg_levels'
		| 'entrants'
		| 'places'
	>,
	now: number
): boolean {
	const levels = state.late_reg_levels ?? 0;
	if (state.status !== 'running' || levels <= 0) return false;
	if (remaining(state).length < 2) return false;
	return levelAt(state, now) < levels;
}

/** Whether re-entry is currently open for busted players (P16.2). */
export function isReentryOpen(
	state: Pick<
		TournamentState,
		| 'status'
		| 'started_at'
		| 'level_seconds'
		| 'elapsed_seconds'
		| 'clock_resumed_at'
		| 'break_until'
		| 'late_reg_levels'
		| 'reentry_allowed'
		| 'entrants'
		| 'places'
	>,
	now: number
): boolean {
	if (state.status !== 'running' || !state.reentry_allowed) return false;
	if (remaining(state).length < 2) return false;
	const maxLevels =
		(state.late_reg_levels ?? 0) > 0 ? (state.late_reg_levels as number) : DEFAULT_REENTRY_LEVELS;
	return levelAt(state, now) < maxLevels;
}

/** Whether add-ons are currently open for alive players (P16.2). */
export function isAddonOpen(
	state: Pick<
		TournamentState,
		| 'status'
		| 'started_at'
		| 'level_seconds'
		| 'elapsed_seconds'
		| 'clock_resumed_at'
		| 'break_until'
		| 'late_reg_levels'
		| 'addon_allowed'
		| 'entrants'
		| 'places'
	>,
	now: number
): boolean {
	if (state.status !== 'running' || !state.addon_allowed) return false;
	if (remaining(state).length < 2) return false;
	if (isOnBreak(state, now)) return true;
	const maxLevels =
		(state.late_reg_levels ?? 0) > 0 ? (state.late_reg_levels as number) : DEFAULT_REENTRY_LEVELS;
	return levelAt(state, now) <= maxLevels;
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

/** Direct play-chip bounty award from eliminating a player in a PKO tournament (P16.2). */
export interface BountyAward {
	playerId: string;
	amount: number;
	addedToBounty: number;
	bot: boolean;
}

/**
 * Award a Progressive Knockout bounty when `victimId` is eliminated by `eliminators` (P16.2):
 * 50% of the victim's bounty goes directly to the eliminator's wallet (`tourney_bounty`),
 * and 50% is added to the eliminator's own live bounty.
 */
export function settlePkoKnockout(
	state: Pick<TournamentState, 'pko' | 'bounties' | 'bounties_won' | 'entrants'>,
	victimId: string,
	eliminators: readonly string[]
): BountyAward[] {
	if (!state.pko || !state.bounties) return [];
	const bounty = state.bounties[victimId] ?? 0;
	if (bounty <= 0 || eliminators.length === 0) return [];
	const valid = eliminators.filter((id) => id !== victimId);
	if (valid.length === 0) return [];
	state.bounties[victimId] = 0;
	if (!state.bounties_won) state.bounties_won = {};
	const cashTotal = Math.floor(bounty / 2);
	const addTotal = bounty - cashTotal;
	const n = valid.length;
	const awards: BountyAward[] = [];
	for (let i = 0; i < n; i++) {
		const elimId = valid[i];
		const cashShare = Math.floor(cashTotal / n) + (i < cashTotal % n ? 1 : 0);
		const addShare = Math.floor(addTotal / n) + (i < addTotal % n ? 1 : 0);
		state.bounties[elimId] = (state.bounties[elimId] ?? 0) + addShare;
		state.bounties_won[elimId] = (state.bounties_won[elimId] ?? 0) + cashShare;
		const entrant = state.entrants.find((e) => e.player_id === elimId);
		awards.push({
			playerId: elimId,
			amount: cashShare,
			addedToBounty: addShare,
			bot: entrant ? entrant.bot !== null : elimId.startsWith('bot:')
		});
	}
	return awards;
}

/**
 * At tournament finish in PKO mode, the 1st-place winner collects their own remaining bounty.
 */
export function settlePkoWinnerBounty(
	state: Pick<TournamentState, 'pko' | 'bounties' | 'bounties_won'>,
	winner: Entrant
): BountyAward | null {
	if (!state.pko || !state.bounties) return null;
	const own = state.bounties[winner.player_id] ?? 0;
	if (own <= 0) return null;
	state.bounties[winner.player_id] = 0;
	if (!state.bounties_won) state.bounties_won = {};
	state.bounties_won[winner.player_id] = (state.bounties_won[winner.player_id] ?? 0) + own;
	return {
		playerId: winner.player_id,
		amount: own,
		addedToBounty: 0,
		bot: winner.bot !== null
	};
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
	state.break_until = null;
	state.clock_resumed_at = null;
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

function intRecord(value: unknown, what: string): Record<string, number> {
	if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new Bad(what);
	const out: Record<string, number> = {};
	for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
		out[k] = int(v, `${what}.${k}`);
	}
	return out;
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
		const out: TournamentState = {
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
		if (t.structure !== undefined) {
			if (!TOURNAMENT_STRUCTURES.includes(t.structure as TournamentStructure)) {
				throw new Bad('structure');
			}
			out.structure = t.structure as TournamentStructure;
		}
		if (t.ante_mode !== undefined) {
			if (!ANTE_MODES.includes(t.ante_mode as AnteMode)) throw new Bad('ante_mode');
			out.ante_mode = t.ante_mode as AnteMode;
		}
		if (t.elapsed_seconds !== undefined) {
			const e = num(t.elapsed_seconds, 'elapsed_seconds');
			if (e === null || e < 0) throw new Bad('elapsed_seconds');
			out.elapsed_seconds = e;
		}
		if (t.clock_resumed_at !== undefined) {
			out.clock_resumed_at = num(t.clock_resumed_at, 'clock_resumed_at');
		}
		if (t.break_every_levels !== undefined) {
			out.break_every_levels = int(t.break_every_levels, 'break_every_levels');
		}
		if (t.break_seconds !== undefined) {
			out.break_seconds = int(t.break_seconds, 'break_seconds', 1);
		}
		if (t.break_until !== undefined) {
			out.break_until = num(t.break_until, 'break_until');
		}
		if (t.last_break_level !== undefined) {
			out.last_break_level = int(t.last_break_level, 'last_break_level');
		}
		if (t.late_reg_levels !== undefined) {
			out.late_reg_levels = int(t.late_reg_levels, 'late_reg_levels');
		}
		if (t.reentry_allowed !== undefined) {
			if (typeof t.reentry_allowed !== 'boolean') throw new Bad('reentry_allowed');
			out.reentry_allowed = t.reentry_allowed;
		}
		if (t.max_reentries !== undefined) {
			out.max_reentries = int(t.max_reentries, 'max_reentries');
		}
		if (t.reentries !== undefined) {
			out.reentries = intRecord(t.reentries, 'reentries');
		}
		if (t.addon_allowed !== undefined) {
			if (typeof t.addon_allowed !== 'boolean') throw new Bad('addon_allowed');
			out.addon_allowed = t.addon_allowed;
		}
		if (t.addon_chips !== undefined) {
			out.addon_chips = int(t.addon_chips, 'addon_chips', 1);
		}
		if (t.addon_cost !== undefined) {
			out.addon_cost = int(t.addon_cost, 'addon_cost');
		}
		if (t.addons !== undefined) {
			if (!Array.isArray(t.addons) || !t.addons.every((x) => typeof x === 'string')) {
				throw new Bad('addons');
			}
			out.addons = [...t.addons];
		}
		if (t.pko !== undefined) {
			if (typeof t.pko !== 'boolean') throw new Bad('pko');
			out.pko = t.pko;
		}
		if (t.bounties !== undefined) {
			out.bounties = intRecord(t.bounties, 'bounties');
		}
		if (t.bounties_won !== undefined) {
			out.bounties_won = intRecord(t.bounties_won, 'bounties_won');
		}
		if (t.total_entries !== undefined) {
			out.total_entries = int(t.total_entries, 'total_entries', 1);
		}
		return out;
	} catch (error) {
		if (error instanceof Bad) {
			throw new RangeError(`bad tournament: ${error.message}`, { cause: error });
		}
		throw error;
	}
}
