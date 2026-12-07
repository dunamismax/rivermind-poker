/**
 * Multi-table tournaments (P11.6, P16.1, P16.2, P17.2, D-1 play money only): a coordinator
 * over several tables in tournament mode. People register (paying a play-chip buy-in, or
 * nothing), and at the start the field is made up to its size with labelled bots (including
 * `RiverMind Lifelike` cardroom personas) and dealt at tables of `seats`. The coordinator
 * places players as they go out at any table, balances tables with BB-relative seat matching,
 * runs hand-for-hand bubble play, optional synchronized 5-minute breaks, Big-Blind Ante (BBA),
 * restart-paused blind clocks, late registration, re-entries, add-ons, structure presets
 * (standard, turbo, hyper, heads-up shootout), Progressive Knockout (PKO) play-chip bounties,
 * and live cross-table `TournamentContext` for ICM bots.
 *
 * Restart-safe: its state is saved (`tournaments`, or in memory without a database),
 * and a player who moves leaves their table into its `movedOut` list, with the chips
 * they carry, in the same save that takes them out; they leave it only once seated at
 * another table, so a restart finishes a move that was cut short.
 */
import { randomBytes, randomInt } from 'node:crypto';
import type * as p from '../../protocol-v2.ts';
import { LIFELIKE } from '../bots/lifelike.ts';
import type { TournamentContext } from '../bots/native.ts';
import { ARCHETYPES } from '../bots/personas.ts';
import {
	BOT_LABELS,
	botName,
	Lock,
	type Log,
	type TableRunner,
	type TournamentCredit,
	type TournamentResult
} from '../table/runner.ts';
import { blindSeats } from '../engine/seating.ts';
import { tableConfig, type Departure, type Table } from '../table/table.ts';
import {
	ALLOWED_LEVEL_SECONDS,
	ANTE_MODES,
	blindSchedulePreview,
	BUY_INS,
	DEFAULT_BREAK_SECONDS,
	isAddonOpen,
	isLateRegOpen,
	isOnBreak,
	isReentryOpen,
	LEVEL_SECONDS,
	levelAt,
	LEVELS,
	levelStakes,
	nextLevelAt,
	pauseBlindClock,
	payoutsFor,
	placed,
	prizeContributionFor,
	prizeFor,
	remaining,
	RESULTS_SECONDS,
	resumeBlindClock,
	settlePkoKnockout,
	settlePkoWinnerBounty,
	startingBountyFor,
	STRUCTURE_PRESETS,
	syncBreak,
	TOURNAMENT_STRUCTURES,
	type AnteMode,
	type BlindScheduleLevel,
	type Entrant,
	type Placed,
	type TournamentState,
	type TournamentStructure
} from '../table/tournament.ts';
import { publicRef, sameText } from './auth.ts';
import { HttpError, RequestError } from './errors.ts';
import type { PlayerRecord } from './players.ts';
import { mttTableMoveNotice } from './push.ts';
import { ACCOUNT_SUSPENDED, type Tables } from './tables.ts';

/** Field sizes a host may choose: two, three or four tables of nine, or more of six. */
export const MTT_FIELDS: readonly number[] = [12, 18, 27, 36];
/** Additional field sizes allowed for Heads-Up Shootout MTTs (P16.2). */
export const SHOOTOUT_FIELDS: readonly number[] = [4, 8, 12, 16, 18, 27, 36];
/** Seats at each table for regular MTTs (2 is also allowed for `structure: 'shootout'`). */
export const MTT_SEATS: readonly number[] = [6, 9];
/** Bots that may fill an MTT's field, including `RiverMind Lifelike` personas (P16.1). */
export const MTT_BOTS: readonly string[] = [
	'heuristic',
	'medium',
	'hard',
	'lifelike',
	'random',
	'calling_station'
];
export const MTT_PREFIX = 'mtt_';
/** What seated players are told when the owner cancels a multi-table tournament (P12.3). */
export const OWNER_MTT_CANCELLED =
	'The owner cancelled this tournament; entries have been refunded.';

export type MttStatus = 'registering' | 'running' | 'finished' | 'cancelled';

export interface MttState {
	format: 1;
	kind: 'mtt';
	id: string;
	name: string;
	status: MttStatus;
	buy_in: number;
	start_stack: number;
	level_seconds: number;
	level: number;
	host: string;
	fill: string | null;
	private: boolean;
	invite: string | null;
	/** Seats at each table. */
	seats: number;
	/** The field the bots make it up to at the start. */
	field: number;
	started_at: number | null;
	finished_at: number | null;
	/** When someone last registered or changed this MTT, for idle eviction while registering (P12.1). */
	active_at?: number;
	/** People registered before the start. */
	registered: Entrant[];
	/** Everyone dealt in at the start (plus any late registrants). */
	entrants: Entrant[];
	places: Placed[];
	pool: number;
	payouts: number[];
	/** The open tables, by id. */
	tables: string[];
	/** Optional Home-Game Club owning this private tournament (P14.3). */
	club_id?: string | null;
	/** Structure preset (`standard`, `turbo`, `hyper`, `shootout`, P16.2). */
	structure?: TournamentStructure;
	/** Ante format: classic per-seat or Big-Blind Ante (`bba`, P16.1). */
	ante_mode?: AnteMode;
	/** Accumulated active play seconds excluding breaks and server downtime (P16.1). */
	elapsed_seconds?: number;
	/** Epoch seconds when the blind clock was last resumed, or null while paused (P16.1). */
	clock_resumed_at?: number | null;
	/** Synchronized break interval in levels (0 = disabled, P16.1). */
	break_every_levels?: number;
	/** Synchronized break duration in seconds (default 300, P16.1). */
	break_seconds?: number;
	/** Epoch seconds when the current synchronized break ends, or null (P16.1). */
	break_until?: number | null;
	/** Last level boundary that triggered a break (P16.1). */
	last_break_level?: number;
	/** True while tables are synchronized hand-for-hand on the money bubble (P16.1). */
	hand_for_hand?: boolean;
	/** Number of opening levels allowing late registration (0 = disabled, P16.2). */
	late_reg_levels?: number;
	/** Whether busted players may re-enter during the re-entry window (P16.2). */
	reentry_allowed?: boolean;
	/** Maximum re-entries per player (default 1, P16.2). */
	max_reentries?: number;
	/** Re-entries used per player id (P16.2). */
	reentries?: Record<string, number>;
	/** Whether alive players may buy a single play-chip add-on (P16.2). */
	addon_allowed?: boolean;
	/** Tournament chips granted by an add-on (defaults to `start_stack`). */
	addon_chips?: number;
	/** Play-chip wallet cost of an add-on (defaults to `buy_in`). */
	addon_cost?: number;
	/** Player ids who already took their add-on. */
	addons?: string[];
	/** Progressive Knockout bounty mode (50% prize pool / 50% starting bounty, P16.2). */
	pko?: boolean;
	/** Current live play-chip bounty per player id (`pko: true`). */
	bounties?: Record<string, number>;
	/** Cumulative direct knockout bounties won per player id (`pko: true`). */
	bounties_won?: Record<string, number>;
	/** Total entries including re-entries. */
	total_entries?: number;
	/** Optional scheduled tournament id that spawned this MTT (P16.2). */
	scheduled_id?: string | null;
}

/** Extended creation options accepted by `Mtts.create` (backwards-compatible with `NewTournamentRequest`). */
export interface CreateMttRequest extends Required<p.NewTournamentRequest> {
	club_id?: string | null;
	structure?: TournamentStructure;
	ante_mode?: AnteMode;
	break_every_levels?: number;
	break_seconds?: number;
	late_reg_levels?: number;
	reentry_allowed?: boolean;
	max_reentries?: number;
	addon_allowed?: boolean;
	addon_chips?: number;
	addon_cost?: number;
	pko?: boolean;
	name?: string | null;
	scheduled_id?: string | null;
	/** When spawned by the scheduler before any player registers, do not auto-register a host. */
	system_spawn?: boolean;
}

/** Live tournament leaderboard row returned by `GET /api/tournaments/:id` (P16.1, P16.2). */
export interface TournamentLeaderboardEntry {
	rank: number;
	name: string;
	ref: string;
	bot: boolean;
	chips: number;
	chips_bb: number;
	table_id: string | null;
	seat: number | null;
	bounty: number | null;
	bounties_won: number;
	you: boolean;
}

/** Live tournament lobby detail returned by `GET /api/tournaments/:id` (P16.1, P16.2). */
export interface TournamentDetailResponse {
	id: string;
	name: string;
	kind: 'sng' | 'mtt';
	status: MttStatus;
	private: boolean;
	club_id: string | null;
	structure: TournamentStructure;
	ante_mode: AnteMode;
	starting_stack: number;
	buy_in: number;
	level_seconds: number;
	break_every_levels: number;
	break_seconds: number;
	on_break: boolean;
	break_ends_at: number | null;
	late_reg_levels: number;
	late_reg_open: boolean;
	reentry_allowed: boolean;
	max_reentries: number;
	addon_allowed: boolean;
	addon_chips: number;
	addon_cost: number;
	pko: boolean;
	starting_bounty: number;
	hand_for_hand: boolean;
	bubble: boolean;
	remaining_count: number;
	paid_places: number;
	average_stack: number;
	average_stack_bb: number;
	blind_schedule: BlindScheduleLevel[];
	payout_tiers: { place: number; percent: number; prize: number }[];
	leaderboard: TournamentLeaderboardEntry[];
	table_ids: string[];
	tables: {
		table_id: string;
		name: string;
		players: number;
		avg_stack: number;
		min_stack: number;
		max_stack: number;
		hand_in_progress: boolean;
	}[];
	places: {
		place: number;
		name: string;
		bot: boolean;
		prize: number;
		bounties_won: number;
		you: boolean;
	}[];
	viewer: {
		registered: boolean;
		seated: boolean;
		eliminated: boolean;
		rank: number | null;
		place: number | null;
		chips: number | null;
		bounty: number | null;
		bounties_won: number;
		table_id: string | null;
		status: 'none' | 'registered' | 'playing' | 'bubble' | 'itm' | 'eliminated';
		reentries_used: number;
		can_reentry: boolean;
		can_addon: boolean;
	};
	tournament: p.TournamentInfo;
}

/** Store for MTT states; `TableStore` keeps them in PostgreSQL, paying with the save. */
export interface MttStorage {
	saveTournament(
		state: MttState,
		credits: readonly TournamentCredit[],
		results: readonly TournamentResult[]
	): Promise<void>;
	loadTournaments(): Promise<unknown[]>;
}

export function isMttStorage(store: unknown): store is MttStorage {
	return (
		typeof store === 'object' &&
		store !== null &&
		typeof (store as MttStorage).saveTournament === 'function' &&
		typeof (store as MttStorage).loadTournaments === 'function'
	);
}

function shuffle<T>(items: T[]): T[] {
	for (let i = items.length - 1; i > 0; i--) {
		const j = randomInt(i + 1);
		[items[i], items[j]] = [items[j], items[i]];
	}
	return items;
}

function mttInviteMatches(state: MttState, invite: string | null): boolean {
	return state.invite !== null && invite !== null && sameText(state.invite, invite);
}

/** Pick distinct cardroom display names for Lifelike bots across a multi-table field (P16.1). */
function lifelikeMttName(index: number): string {
	// Spread evenly across all 6 archetypes first so every table gets archetype diversity.
	const archetype = ARCHETYPES[index % ARCHETYPES.length];
	const tier = Math.floor(index / ARCHETYPES.length);
	const base = archetype.names[tier % archetype.names.length];
	return tier < archetype.names.length
		? base
		: `${base}${Math.floor(tier / archetype.names.length) + 1}`;
}

/** Split `count` players over the fewest tables of `seats`, as evenly as can be. */
export function tableSizes(count: number, seats: number): number[] {
	const tables = Math.max(1, Math.ceil(count / seats));
	return Array.from(
		{ length: tables },
		(_, i) => Math.floor(count / tables) + (i < count % tables ? 1 : 0)
	);
}

/**
 * What to do about the tables' sizes: break the smallest table when the others can seat
 * its players, or move one player from the largest to the smallest when they differ by
 * two or more; otherwise nothing.
 */
export function balancePlan(
	counts: ReadonlyMap<string, number>,
	seats: number
): { kind: 'break'; table: string } | { kind: 'move'; from: string; to: string } | null {
	if (counts.size <= 1) return null;
	const total = [...counts.values()].reduce((a, b) => a + b, 0);
	const sorted = [...counts].sort((a, b) => a[1] - b[1] || (a[0] < b[0] ? -1 : 1));
	if (Math.ceil(total / seats) < counts.size) return { kind: 'break', table: sorted[0][0] };
	const [small, big] = [sorted[0], sorted[sorted.length - 1]];
	if (big[1] - small[1] >= 2) return { kind: 'move', from: big[0], to: small[0] };
	return null;
}

/** Current (or most recent) Big Blind seat at `table` for TDA BB-relative balancing (P16.1). */
export function currentBigBlindSeat(table: Table): number {
	if (table.hand !== null) return table.hand.bigBlindSeat;
	const occupied = table.players().map(([s]) => s);
	if (occupied.length < 2) return occupied[0] ?? 0;
	const btn = table.button !== null && occupied.includes(table.button) ? table.button : occupied[0];
	const [, bb] = blindSeats(btn, new Set(occupied), table.config.seatCount);
	return bb;
}

/**
 * Clockwise occupied-seat distance from `bbSeat` to `seat` (0 = BB, 1 = next BB / UTG,
 * 2 = UTG+1, ..., k-1 = SB). Used by TDA BB-relative balancing (P16.1).
 */
export function bbRelativeDistance(
	table: Table,
	seat: number,
	bbSeat = currentBigBlindSeat(table)
): number {
	const n = table.config.seatCount;
	let dist = 0;
	for (let step = 1; step <= n; step++) {
		const s = (bbSeat + step) % n;
		if (s === seat) return dist + 1;
		if (table.seats[s] !== null) dist += 1;
	}
	return dist;
}

/** Pick the open seat on `target` closest clockwise after its Big Blind (TDA worst-position rule, P16.1). */
export function pickBbRelativeFreeSeat(target: Table): number {
	const free = target.freeSeats();
	if (free.length === 0) throw new RangeError('no free seats');
	const bb = currentBigBlindSeat(target);
	const n = target.config.seatCount;
	let bestSeat = free[0];
	let bestSteps = n + 1;
	for (const seat of free) {
		const steps = (seat - bb + n) % n || n;
		if (steps < bestSteps) {
			bestSteps = steps;
			bestSeat = seat;
		}
	}
	return bestSeat;
}

/**
 * TDA BB-relative table balancing (P16.1): picks the player on `from` whose clockwise
 * distance from the Big Blind best matches the open destination seat on `to` (instead of
 * blindly moving seat 0). Returns null if no eligible player can move.
 */
export function selectBalancedMove(
	from: Table,
	to: Table
): {
	playerId: string;
	fromSeat: number;
	toSeat: number;
	bbDistanceFrom: number;
	bbDistanceTo: number;
} | null {
	const free = to.freeSeats();
	if (free.length === 0) return null;
	const toSeat = pickBbRelativeFreeSeat(to);
	const toBb = currentBigBlindSeat(to);
	const bbDistanceTo = bbRelativeDistance(to, toSeat, toBb);

	const fromBb = currentBigBlindSeat(from);
	const eligible = from
		.players()
		.filter(([, p]) => !from.moving.has(p.playerId))
		.map(([seat, player]) => ({
			seat,
			playerId: player.playerId,
			dist: bbRelativeDistance(from, seat, fromBb)
		}));
	if (eligible.length === 0) return null;

	// Match distance from big blind on the destination table; tie-break toward the next BB.
	eligible.sort(
		(a, b) =>
			Math.abs(a.dist - bbDistanceTo) - Math.abs(b.dist - bbDistanceTo) ||
			a.dist - b.dist ||
			a.seat - b.seat
	);
	const chosen = eligible[0];
	return {
		playerId: chosen.playerId,
		fromSeat: chosen.seat,
		toSeat,
		bbDistanceFrom: chosen.dist,
		bbDistanceTo
	};
}

class Bad extends Error {}

/** Read a saved MTT; throws RangeError for a malformed one. */
export function mttFromJson(value: unknown): MttState {
	if (typeof value !== 'object' || value === null) throw new RangeError('bad tournament');
	const t = value as Record<string, unknown>;
	try {
		if (t.format !== 1 || t.kind !== 'mtt' || typeof t.id !== 'string') throw new Bad('format');
		for (const key of ['registered', 'entrants', 'places', 'payouts', 'tables']) {
			if (!Array.isArray(t[key])) throw new Bad(key);
		}
		return structuredClone(t) as unknown as MttState;
	} catch (error) {
		if (error instanceof Bad) {
			throw new RangeError(`bad tournament: ${error.message}`, { cause: error });
		}
		throw error;
	}
}

export class Mtts {
	readonly tables: Tables;
	readonly states = new Map<string, MttState>();
	private readonly locks = new Map<string, Lock>();
	/** Player id -> the MTT table they sit at, for the views. */
	private readonly seating = new Map<string, Map<string, string>>();
	private readonly closing = new Set<string>();
	/** Idle registering MTTs being cancelled, and the work cancelling each (P12.1). */
	private readonly cancelling = new Map<string, Promise<void>>();
	/** Hand-for-hand bubble synchronization: mttId -> (tableId -> round start handNo) (P16.1). */
	private readonly hfhRounds = new Map<string, Map<string, number>>();
	/** Active break-end timers scheduled per MTT (P16.1). */
	private readonly breakTimers = new Set<string>();
	private readonly log: Log;
	private memoryStore: MttStorage | null;
	/** An entrant's chips at the start: the tournament's stack; tests set their own. */
	stackFor: (state: MttState, entrant: Entrant) => number = (state) => state.start_stack;

	constructor(tables: Tables, log: Log) {
		this.tables = tables;
		this.log = log;
		this.memoryStore = isMttStorage(tables.store) ? tables.store : null;
	}

	private lock(id: string): Lock {
		let lock = this.locks.get(id);
		if (!lock) this.locks.set(id, (lock = new Lock()));
		return lock;
	}

	private now(): number {
		return this.tables.options.clock.now();
	}

	/** Save the state, paying `credits` and storing `results` with it. */
	private async save(
		state: MttState,
		credits: TournamentCredit[] = [],
		results: TournamentResult[] = []
	): Promise<void> {
		if (this.memoryStore !== null) {
			await this.memoryStore.saveTournament(state, credits, results);
			return;
		}
		for (const result of results) this.tables.site.tournaments.add(result);
		for (const credit of credits) {
			await this.tables.site.wallet.credit(
				credit.playerId,
				credit.amount,
				credit.kind,
				credit.tableId
			);
		}
	}

	/** Table capacity reserved by registering MTTs, so `maxTables` cannot be bypassed (P12.1). */
	reservedTables(): number {
		let count = 0;
		for (const state of this.states.values()) {
			if (state.status === 'registering' && !this.cancelling.has(state.id)) {
				count += tableSizes(state.field, state.seats).length;
			}
		}
		return count;
	}

	/** Cancel registering MTTs abandoned for `idleSeconds`, refunding their entrants (P12.1). */
	evict(now: number, idleSeconds: number): void {
		for (const state of [...this.states.values()]) {
			if (state.status !== 'registering' || this.cancelling.has(state.id)) continue;
			if (state.scheduled_id) continue; // scheduled MTTs are managed by the scheduler
			const activeAt = state.active_at ?? now;
			if (now - activeAt >= idleSeconds) this.scheduleCancel(state.id);
		}
	}

	private scheduleCancel(id: string): void {
		if (this.cancelling.has(id)) return;
		const work = this.cancel(id)
			.then(() => undefined)
			.catch((error: unknown) => this.log.error(`Could not cancel idle tournament ${id}`, error))
			.finally(() => {
				if (this.cancelling.get(id) === work) this.cancelling.delete(id);
			});
		this.cancelling.set(id, work);
	}

	/** Resolves once every idle MTT cancellation under way has finished (for tests). */
	async settled(): Promise<void> {
		while (this.cancelling.size) await Promise.allSettled([...this.cancelling.values()]);
	}

	/** Pause all running MTT blind clocks on graceful shutdown so downtime does not advance levels (P16.1). */
	async pauseAllForShutdown(): Promise<void> {
		const now = this.now();
		for (const state of this.states.values()) {
			if (state.status !== 'running') continue;
			await this.lock(state.id).run(async () => {
				if (state.status !== 'running') return;
				pauseBlindClock(state, now);
				this.link(state);
				await this.save(state);
			});
		}
	}

	/** Find a private MTT by its invite code in constant time (P12.1). */
	findInvite(code: string): MttState | null {
		for (const state of this.states.values()) {
			if (state.status === 'cancelled' || this.cancelling.has(state.id)) continue;
			if (state.private && mttInviteMatches(state, code)) return state;
		}
		return null;
	}

	/**
	 * Whether `playerId` may follow or view an open MTT table (P12.1, P14.3): anyone for a
	 * public MTT, and any entrant, club member, or invite holder for a private/club MTT.
	 */
	async canWatchTable(
		runner: TableRunner,
		playerId: string,
		invite: string | null = null
	): Promise<boolean> {
		const id = runner.tournament?.mtt;
		if (id === undefined) return false;
		const state = this.states.get(id);
		if (state === undefined || state.status === 'cancelled') return false;
		if (!state.private) return true;
		if (
			state.registered.some((e) => e.player_id === playerId) ||
			state.entrants.some((e) => e.player_id === playerId) ||
			mttInviteMatches(state, invite)
		) {
			return true;
		}
		if (state.club_id) {
			return this.tables.site.clubs.isMember(state.club_id, playerId);
		}
		return false;
	}

	// Requests

	async get(id: string, playerId: string, invite: string | null = null): Promise<MttState> {
		const state = this.states.get(id);
		if (state === undefined || state.status === 'cancelled')
			throw new HttpError(404, 'That tournament no longer exists.');
		const member =
			state.registered.some((e) => e.player_id === playerId) ||
			state.entrants.some((e) => e.player_id === playerId);
		if (state.private && !member && !mttInviteMatches(state, invite)) {
			const clubMember = state.club_id
				? await this.tables.site.clubs.isMember(state.club_id, playerId)
				: false;
			if (!clubMember) throw new HttpError(404, 'That tournament no longer exists.');
		}
		return state;
	}

	async create(
		player: PlayerRecord | null,
		request: CreateMttRequest
	): Promise<{ id: string; invite: string | null }> {
		if (player?.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const structure: TournamentStructure = request.structure ?? 'standard';
		if (!TOURNAMENT_STRUCTURES.includes(structure)) {
			throw new HttpError(400, `structure must be one of ${TOURNAMENT_STRUCTURES.join(', ')}`);
		}
		const preset = STRUCTURE_PRESETS[structure];
		const seats = structure === 'shootout' ? 2 : request.seats;
		const allowedSeats = structure === 'shootout' ? [2] : MTT_SEATS;
		if (!allowedSeats.includes(seats)) {
			throw new HttpError(
				400,
				`A multi-table tournament has ${allowedSeats.join(' or ')} seats a table.`
			);
		}
		if (!BUY_INS.includes(request.buy_in)) {
			throw new HttpError(400, `buy_in must be one of [${BUY_INS.join(', ')}]`);
		}
		const levelSeconds =
			request.structure === 'hyper' && request.level_seconds === LEVEL_SECONDS[0]
				? preset.levelSeconds
				: request.level_seconds;
		if (!ALLOWED_LEVEL_SECONDS.includes(levelSeconds)) {
			throw new HttpError(
				400,
				`level_seconds must be one of [${ALLOWED_LEVEL_SECONDS.join(', ')}]`
			);
		}
		const anteMode: AnteMode = request.ante_mode ?? 'classic';
		if (!ANTE_MODES.includes(anteMode)) {
			throw new HttpError(400, `ante_mode must be one of ${ANTE_MODES.join(', ')}`);
		}
		const field = request.field ?? (structure === 'shootout' ? 8 : MTT_FIELDS[0]);
		const allowedFields = structure === 'shootout' ? SHOOTOUT_FIELDS : MTT_FIELDS;
		if (!allowedFields.includes(field)) {
			throw new HttpError(400, `field must be one of ${allowedFields.join(', ')}`);
		}
		if (request.pko && request.buy_in <= 0) {
			throw new HttpError(400, 'Progressive Knockout bounties require a play-chip buy-in.');
		}
		const bots = request.bots;
		if (bots !== null && !(MTT_BOTS.includes(bots) && Object.hasOwn(this.tables.bots, bots))) {
			throw new HttpError(400, 'Those bots play Sit & Go tournaments only.');
		}
		if (bots !== null && !this.tables.site.botPlays(bots, seats)) {
			throw new HttpError(400, `${BOT_LABELS[bots] ?? bots} does not play tables of ${seats}.`);
		}
		const clubId = request.club_id ?? null;
		let clubTag: string | null = null;
		if (clubId !== null) {
			const club = await this.tables.site.clubs.get(clubId);
			if (!club || (player !== null && !club.members.some((m) => m.playerId === player.playerId))) {
				throw new HttpError(403, 'You must be a member of that club to open a club tournament.');
			}
			clubTag = club.tag;
		}
		this.tables.makeRoomFor(tableSizes(field, seats).length);
		const id = MTT_PREFIX + randomBytes(9).toString('base64url');
		const free = request.buy_in === 0 ? 'Free' : `${request.buy_in.toLocaleString('en-US')}-chip`;
		const modeTag = request.pko ? ' PKO' : structure === 'shootout' ? ' Shootout' : '';
		const defaultName = clubTag
			? `[${clubTag}] ${free} ${field}-player${modeTag} tournament`
			: `${free} ${field}-player${modeTag} tournament`;
		const isPrivate = request.private || clubId !== null;
		const startStack = preset.startStack;
		const state: MttState = {
			format: 1,
			kind: 'mtt',
			id,
			name: request.name?.trim() || defaultName,
			status: 'registering',
			buy_in: request.buy_in,
			start_stack: startStack,
			level_seconds: levelSeconds,
			level: 0,
			host: player?.playerId ?? 'system',
			fill: bots,
			private: isPrivate,
			invite: isPrivate ? randomBytes(12).toString('base64url') : null,
			seats,
			field,
			started_at: null,
			finished_at: null,
			active_at: this.now(),
			registered: [],
			entrants: [],
			places: [],
			pool: 0,
			payouts: [],
			tables: [],
			...(clubId !== null ? { club_id: clubId } : {}),
			...(request.structure !== undefined ? { structure } : {}),
			...(request.ante_mode !== undefined ? { ante_mode: anteMode } : {}),
			...(request.break_every_levels && request.break_every_levels > 0
				? {
						break_every_levels: request.break_every_levels,
						break_seconds: request.break_seconds ?? DEFAULT_BREAK_SECONDS
					}
				: {}),
			...(request.late_reg_levels && request.late_reg_levels > 0
				? { late_reg_levels: request.late_reg_levels }
				: {}),
			...(request.reentry_allowed
				? {
						reentry_allowed: true,
						max_reentries: request.max_reentries ?? 1,
						reentries: {}
					}
				: {}),
			...(request.addon_allowed
				? {
						addon_allowed: true,
						addon_chips: request.addon_chips ?? startStack,
						addon_cost: request.addon_cost ?? request.buy_in,
						addons: []
					}
				: {}),
			...(request.pko ? { pko: true, bounties: {}, bounties_won: {} } : {}),
			...(request.scheduled_id ? { scheduled_id: request.scheduled_id } : {})
		};
		this.states.set(id, state);
		if (player !== null && !request.system_spawn) {
			try {
				await this.register(player, id, state.invite);
			} catch (error) {
				this.states.delete(id);
				throw error;
			}
			if (clubId !== null) {
				void this.tables.notifyClubGameOpened(clubId, player.playerId, id, state.name);
			}
		} else {
			await this.save(state);
		}
		return { id, invite: state.invite };
	}

	async register(player: PlayerRecord, id: string, invite: string | null): Promise<MttState> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = await this.get(id, player.playerId, invite);
		return this.lock(id).run(async () => {
			if (state.status === 'running') {
				return this.lateRegisterLocked(player, state);
			}
			if (state.status !== 'registering') {
				throw new HttpError(409, 'That tournament has already started.');
			}
			if (state.registered.some((e) => e.player_id === player.playerId)) return state;
			if (state.registered.length >= state.field)
				throw new HttpError(409, 'That tournament is full.');
			const blocks = await this.tables.site.safety.blocksInvolving(player.playerId);
			if (state.registered.some((e) => blocks.has(e.player_id))) {
				throw new HttpError(409, 'You cannot play in that tournament.');
			}
			if (state.buy_in > 0) {
				try {
					await this.tables.payIn(player.playerId, state.buy_in, 'tourney_entry', id);
				} catch (error) {
					if (error instanceof RequestError) throw new HttpError(400, error.message);
					throw error;
				}
			}
			state.registered.push({ player_id: player.playerId, name: player.handle, bot: null });
			state.active_at = this.now();
			try {
				await this.save(state);
			} catch (error) {
				state.registered.pop();
				if (state.buy_in > 0) await this.tables.refund(player.playerId, state.buy_in, id);
				throw error;
			}
			if (state.registered.length >= state.field && !state.scheduled_id) await this.startNow(state);
			return state;
		});
	}

	/** Late-register a new entrant during the opening `late_reg_levels` of a running MTT (P16.2). */
	private async lateRegisterLocked(player: PlayerRecord, state: MttState): Promise<MttState> {
		const now = this.now();
		if (!isLateRegOpen(state, now)) {
			throw new HttpError(409, 'That tournament has already started.');
		}
		if (state.entrants.some((e) => e.player_id === player.playerId)) {
			throw new HttpError(409, 'You are already entered in this tournament.');
		}
		const blocks = await this.tables.site.safety.blocksInvolving(player.playerId);
		if (remaining(state).some((e) => blocks.has(e.player_id))) {
			throw new HttpError(409, 'You cannot play in that tournament.');
		}
		const target = await this.findOrOpenSeatTable(state);
		if (target === null) throw new HttpError(409, 'That tournament is full.');
		if (state.buy_in > 0) {
			try {
				await this.tables.payIn(player.playerId, state.buy_in, 'tourney_entry', state.id);
			} catch (error) {
				if (error instanceof RequestError) throw new HttpError(400, error.message);
				throw error;
			}
		}
		const entrant: Entrant = { player_id: player.playerId, name: player.handle, bot: null };
		state.entrants.push(entrant);
		state.total_entries = (state.total_entries ?? state.entrants.length - 1) + 1;
		state.pool += prizeContributionFor(state.buy_in, state.pko === true);
		state.payouts = payoutsFor(state.entrants.length);
		if (state.pko) {
			if (!state.bounties) state.bounties = {};
			if (!state.bounties_won) state.bounties_won = {};
			state.bounties[player.playerId] = startingBountyFor(state.buy_in, true);
			state.bounties_won[player.playerId] = 0;
		}
		try {
			const seat = pickBbRelativeFreeSeat(target.table);
			await target.seatEntrant(
				seat,
				player.playerId,
				player.handle,
				this.stackFor(state, entrant),
				null
			);
			await this.save(state);
			this.link(state);
		} catch (error) {
			state.entrants.pop();
			state.total_entries = Math.max(1, (state.total_entries ?? 1) - 1);
			state.pool -= prizeContributionFor(state.buy_in, state.pko === true);
			state.payouts = payoutsFor(state.entrants.length);
			if (state.buy_in > 0) await this.tables.refund(player.playerId, state.buy_in, state.id);
			throw error;
		}
		return state;
	}

	/** Re-enter a running MTT after busting, within the re-entry window (P16.2, D-1 play chips). */
	async reenter(player: PlayerRecord, id: string): Promise<{ tableId: string; seat: number }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = await this.get(id, player.playerId);
		return this.lock(id).run(async () => {
			const now = this.now();
			if (!isReentryOpen(state, now)) {
				throw new HttpError(409, 'Re-entry is not open for this tournament.');
			}
			const alive = remaining(state).some((e) => e.player_id === player.playerId);
			if (alive) {
				throw new HttpError(409, 'You are still active in this tournament.');
			}
			const placeIdx = state.places.findIndex((p) => p.player_id === player.playerId);
			if (placeIdx < 0) {
				throw new HttpError(409, 'Only eliminated entrants may re-enter.');
			}
			const used = state.reentries?.[player.playerId] ?? 0;
			const max = state.max_reentries ?? 1;
			if (used >= max) {
				throw new HttpError(409, 'You have used all allowed re-entries for this tournament.');
			}
			const target = await this.findOrOpenSeatTable(state);
			if (target === null) throw new HttpError(409, 'No open seats are available right now.');
			if (state.buy_in > 0) {
				try {
					await this.tables.payIn(player.playerId, state.buy_in, 'tourney_reentry', state.id);
				} catch (error) {
					if (error instanceof RequestError) throw new HttpError(400, error.message);
					throw error;
				}
			}
			const oldPlace = state.places.splice(placeIdx, 1)[0];
			if (!state.reentries) state.reentries = {};
			state.reentries[player.playerId] = used + 1;
			state.total_entries = (state.total_entries ?? state.entrants.length) + 1;
			state.pool += prizeContributionFor(state.buy_in, state.pko === true);
			if (state.pko) {
				if (!state.bounties) state.bounties = {};
				state.bounties[player.playerId] = startingBountyFor(state.buy_in, true);
			}
			const seat = pickBbRelativeFreeSeat(target.table);
			try {
				await target.seatEntrant(seat, player.playerId, player.handle, state.start_stack, null);
				await this.save(state);
				this.link(state);
			} catch (error) {
				state.places.splice(placeIdx, 0, oldPlace);
				state.reentries[player.playerId] = used;
				state.total_entries = Math.max(state.entrants.length, (state.total_entries ?? 1) - 1);
				state.pool -= prizeContributionFor(state.buy_in, state.pko === true);
				if (state.buy_in > 0) await this.tables.refund(player.playerId, state.buy_in, state.id);
				throw error;
			}
			return { tableId: target.tableId, seat };
		});
	}

	/** Buy one play-chip add-on in a running MTT during the add-on/break window (P16.2, D-1). */
	async addon(player: PlayerRecord, id: string): Promise<{ chips: number; cost: number }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = await this.get(id, player.playerId);
		return this.lock(id).run(async () => {
			const now = this.now();
			if (!isAddonOpen(state, now)) {
				throw new HttpError(409, 'Add-ons are not open for this tournament.');
			}
			if (state.addons?.includes(player.playerId)) {
				throw new HttpError(409, 'You have already taken your add-on for this tournament.');
			}
			const runner = this.runnersOf(state).find((r) => r.table.seatOf(player.playerId) !== null);
			if (!runner) {
				throw new HttpError(409, 'You must be seated in the tournament to take an add-on.');
			}
			const cost = state.addon_cost ?? state.buy_in;
			const chips = state.addon_chips ?? state.start_stack;
			if (cost > 0) {
				try {
					await this.tables.payIn(player.playerId, cost, 'tourney_addon', state.id);
				} catch (error) {
					if (error instanceof RequestError) throw new HttpError(400, error.message);
					throw error;
				}
			}
			try {
				await runner.addTournamentChips(player.playerId, chips);
			} catch (error) {
				if (cost > 0) await this.tables.refund(player.playerId, cost, state.id);
				if (error instanceof Error) throw new HttpError(409, error.message);
				throw error;
			}
			if (!state.addons) state.addons = [];
			state.addons.push(player.playerId);
			state.pool += cost;
			await this.save(state);
			this.link(state);
			return { chips, cost };
		});
	}

	/** Find the smallest open table with a free seat, or open a new MTT table if all are full. */
	private async findOrOpenSeatTable(state: MttState): Promise<TableRunner | null> {
		const runners = this.runnersOf(state);
		const open = runners
			.filter((r) => r.table.freeSeats().length > 0)
			.sort((a, b) => a.table.players().length - b.table.players().length);
		if (open.length > 0) return open[0];
		if (state.tables.length >= 12) return null;
		this.tables.makeRoomFor(1);
		const [small, big, ante] = levelStakes(state, state.level);
		const runner = this.tables.manager.create(
			tableConfig({
				seatCount: state.seats,
				smallBlind: small,
				bigBlind: big,
				ante,
				minBuyIn: state.start_stack,
				maxBuyIn: state.start_stack
			}),
			{
				name: `${state.name} · table ${state.tables.length + 1}`,
				lobby: {
					fill: null,
					private: state.private,
					invite: null,
					tournament: this.tableCopy(state),
					...(state.club_id ? { club_id: state.club_id } : {})
				}
			}
		);
		runner.table.tournament = true;
		runner.table.bigBlindAnte = state.ante_mode === 'bba';
		state.tables.push(runner.tableId);
		return runner;
	}

	async unregister(playerId: string, id: string): Promise<void> {
		const state = await this.get(id, playerId);
		return this.lock(id).run(async () => {
			if (state.status !== 'registering') {
				throw new HttpError(
					409,
					'That tournament has started; leaving your table forfeits your seat.'
				);
			}
			const at = state.registered.findIndex((e) => e.player_id === playerId);
			if (at < 0) return;
			state.registered.splice(at, 1);
			state.active_at = this.now();
			const credits: TournamentCredit[] =
				state.buy_in > 0
					? [{ playerId, amount: state.buy_in, kind: 'tourney_refund', tableId: id }]
					: [];
			if (!state.registered.length && !state.scheduled_id) state.status = 'cancelled';
			await this.save(state, credits);
			if (state.status === 'cancelled') this.states.delete(id);
		});
	}

	async start(playerId: string, id: string): Promise<void> {
		const state = await this.get(id, playerId);
		return this.lock(id).run(async () => {
			if (state.status !== 'registering') throw new HttpError(409, 'The tournament has started.');
			if (state.host !== playerId)
				throw new HttpError(409, 'Only the host starts the tournament early.');
			if (state.fill === null && state.registered.length < 2) {
				throw new HttpError(409, 'A tournament needs at least two players.');
			}
			await this.startNow(state);
		});
	}

	/** Start a scheduled MTT automatically when its countdown hits zero (P16.2). */
	async startScheduled(id: string): Promise<boolean> {
		const state = this.states.get(id);
		if (!state || state.status !== 'registering') return false;
		return this.lock(id).run(async () => {
			if (state.status !== 'registering') return false;
			if (state.registered.length === 0) return false;
			if (state.fill === null && state.registered.length < 2) return false;
			await this.startNow(state);
			return true;
		});
	}

	/** Make the field up with bots, seat it at its tables and deal. Call under the lock. */
	private async startNow(state: MttState): Promise<void> {
		const entrants: Entrant[] = [...state.registered];
		if (state.fill !== null) {
			for (let n = 1; entrants.length < state.field; n++) {
				const name = state.fill === LIFELIKE ? lifelikeMttName(n - 1) : botName(state.fill, n - 1);
				entrants.push({
					player_id: `bot:${state.fill}:${state.id}:${n}`,
					name,
					bot: state.fill
				});
			}
		}
		const sizes = tableSizes(entrants.length, state.seats);
		const reserved = tableSizes(state.field, state.seats).length;
		this.tables.makeRoomFor(sizes.length, reserved);
		const now = this.now();
		state.status = 'running';
		state.started_at = now;
		state.elapsed_seconds = 0;
		state.clock_resumed_at = now;
		state.level = levelAt(state, now);
		state.entrants = entrants;
		state.total_entries = entrants.length;
		state.pool = prizeContributionFor(state.buy_in, state.pko === true) * entrants.length;
		state.payouts = payoutsFor(entrants.length);
		if (state.pko) {
			const startBounty = startingBountyFor(state.buy_in, true);
			state.bounties = {};
			state.bounties_won = {};
			for (const e of entrants) {
				state.bounties[e.player_id] = startBounty;
				state.bounties_won[e.player_id] = 0;
			}
		}
		const order = shuffle([...entrants]);
		const [small, big, ante] = levelStakes(state, 0);
		const runners: TableRunner[] = [];
		for (let t = 0; t < sizes.length; t++) {
			const runner = this.tables.manager.create(
				tableConfig({
					seatCount: state.seats,
					smallBlind: small,
					bigBlind: big,
					ante,
					minBuyIn: state.start_stack,
					maxBuyIn: state.start_stack
				}),
				{
					name: `${state.name} · table ${t + 1}`,
					lobby: {
						fill: null,
						private: state.private,
						invite: null,
						tournament: this.tableCopy(state),
						...(state.club_id ? { club_id: state.club_id } : {})
					}
				}
			);
			runner.table.tournament = true;
			runner.table.bigBlindAnte = state.ante_mode === 'bba';
			state.tables.push(runner.tableId);
			runners.push(runner);
		}
		await this.save(state);
		let at = 0;
		for (let t = 0; t < sizes.length; t++) {
			for (let seat = 0; seat < sizes[t]; seat++) {
				const e = order[at++];
				await runners[t].seatEntrant(seat, e.player_id, e.name, this.stackFor(state, e), e.bot);
			}
		}
		this.link(state);
		this.log.info(
			`Tournament ${state.id} started: ${entrants.length} entrants at ${sizes.length} tables`
		);
	}

	/** What each of its tables keeps of the tournament: the same fields, and its id. */
	private tableCopy(state: MttState): TournamentState {
		return {
			format: 1,
			kind: 'sng',
			status: state.status === 'registering' ? 'running' : state.status,
			buy_in: state.buy_in,
			start_stack: state.start_stack,
			level_seconds: state.level_seconds,
			level: state.level,
			host: state.host,
			fill: state.fill,
			started_at: state.started_at,
			finished_at: state.finished_at,
			entrants: state.entrants,
			places: state.places,
			pool: state.pool,
			payouts: state.payouts,
			mtt: state.id,
			...(state.structure ? { structure: state.structure } : {}),
			...(state.ante_mode ? { ante_mode: state.ante_mode } : {}),
			...(state.elapsed_seconds !== undefined ? { elapsed_seconds: state.elapsed_seconds } : {}),
			...(state.clock_resumed_at !== undefined ? { clock_resumed_at: state.clock_resumed_at } : {}),
			...(state.break_every_levels ? { break_every_levels: state.break_every_levels } : {}),
			...(state.break_seconds ? { break_seconds: state.break_seconds } : {}),
			...(state.break_until !== undefined ? { break_until: state.break_until } : {}),
			...(state.last_break_level !== undefined ? { last_break_level: state.last_break_level } : {}),
			...(state.pko
				? { pko: true, bounties: state.bounties, bounties_won: state.bounties_won }
				: {})
		};
	}

	/** Build live cross-table `TournamentContext` for ICM bots at `runner` (P17.2). */
	private buildTournamentContext(state: MttState, runner: TableRunner): TournamentContext | null {
		if (state.status !== 'running') return null;
		const table = runner.table;
		const payouts =
			state.pool > 0
				? state.payouts.map((_, i) => prizeFor(state, i + 1))
				: state.payouts.map((x) => x);
		const tableStacks: number[] = [];
		let totalSum = 0;
		let totalCount = 0;
		let atThisTable = 0;
		for (let seat = 0; seat < table.config.seatCount; seat++) {
			const chips = table.seats[seat] ? table.stackOf(seat) + table.inPotOf(seat) : 0;
			tableStacks.push(chips);
			if (chips > 0) {
				totalSum += chips;
				totalCount += 1;
				atThisTable += 1;
			}
		}
		for (const other of this.runnersOf(state)) {
			if (other === runner) continue;
			for (const [seat] of other.table.players()) {
				const chips = other.table.stackOf(seat) + other.table.inPotOf(seat);
				if (chips > 0) {
					tableStacks.push(chips);
					totalSum += chips;
					totalCount += 1;
				}
			}
			for (const moved of other.table.movedOut) {
				if (moved.chips > 0) {
					tableStacks.push(moved.chips);
					totalSum += moved.chips;
					totalCount += 1;
				}
			}
		}
		const averageStack = totalCount > 0 ? Math.round(totalSum / totalCount) : state.start_stack;
		const rawAnte = table.config.ante;
		const effectiveAnte =
			table.bigBlindAnte && rawAnte > 0
				? Math.max(1, Math.round(rawAnte / Math.max(2, atThisTable)))
				: rawAnte;
		return {
			payouts,
			table_stacks: tableStacks,
			average_stack: averageStack,
			ante: effectiveAnte
		};
	}

	/** Point the tables' copies, lookups and ICM context builders at the state. */
	private link(state: MttState): void {
		const seats = new Map<string, string>();
		for (const tableId of state.tables) {
			const runner = this.tables.manager.get(tableId);
			if (runner === null) continue;
			for (const [, player] of runner.table.players()) seats.set(player.playerId, tableId);
		}
		this.seating.set(state.id, seats);
		for (const tableId of state.tables) {
			const runner = this.tables.manager.get(tableId);
			if (runner === null || runner.tournament === null) continue;
			const copy = runner.tournament;
			copy.status = state.status === 'registering' ? 'running' : state.status;
			copy.level = state.level;
			copy.entrants = state.entrants;
			copy.places = state.places;
			copy.pool = state.pool;
			copy.payouts = state.payouts;
			copy.finished_at = state.finished_at;
			copy.elapsed_seconds = state.elapsed_seconds;
			copy.clock_resumed_at = state.clock_resumed_at;
			copy.break_until = state.break_until;
			copy.last_break_level = state.last_break_level;
			copy.ante_mode = state.ante_mode;
			if (state.pko) {
				copy.pko = true;
				copy.bounties = state.bounties;
				copy.bounties_won = state.bounties_won;
			}
			runner.table.bigBlindAnte = state.ante_mode === 'bba';
			runner.mttLookup = (playerId) => ({
				yourTable: this.seating.get(state.id)?.get(playerId) ?? null,
				tables: [...state.tables]
			});
			runner.mttContext = (r) => this.buildTournamentContext(state, r);
		}
	}

	// Watching the tables

	/** A change at one of an MTT's tables: look at the whole tournament, one look at a time. */
	changed(runner: TableRunner): void {
		const id = runner.tournament?.mtt;
		if (id === undefined) return;
		const state = this.states.get(id);
		if (state === undefined || state.status !== 'running') return;
		void this.lock(id)
			.run(() => this.look(state))
			.catch((error: unknown) => this.log.error(`Tournament ${id} failed a look`, error));
	}

	/** Whether this MTT is currently in hand-for-hand bubble play across multiple tables (P16.1). */
	private isHandForHandBubble(state: MttState, runners: TableRunner[], now: number): boolean {
		if (runners.length <= 1) return false;
		if (state.payouts.length === 0) return false;
		if (isLateRegOpen(state, now)) return false;
		return remaining(state).length === state.payouts.length + 1;
	}

	/** Synchronize hand-for-hand bubble holds across all open MTT tables (P16.1). */
	private syncHandForHand(state: MttState, runners: TableRunner[], now: number): void {
		const onBubble = this.isHandForHandBubble(state, runners, now);
		if (!onBubble) {
			if (this.hfhRounds.has(state.id) || state.hand_for_hand) {
				this.hfhRounds.delete(state.id);
				state.hand_for_hand = false;
				if (!isOnBreak(state, now)) {
					for (const r of runners) r.setHandHold(false);
				}
			}
			return;
		}
		state.hand_for_hand = true;
		let round = this.hfhRounds.get(state.id);
		if (!round) {
			round = new Map();
			for (const r of runners) {
				// Tables already between hands count as done for round 0; mid-hand tables finish first.
				round.set(r.tableId, r.table.handInProgress ? r.table.handNo : r.table.handNo - 1);
			}
			this.hfhRounds.set(state.id, round);
		}
		let allFinished = true;
		for (const r of runners) {
			if (!round.has(r.tableId)) {
				round.set(r.tableId, r.table.handInProgress ? r.table.handNo : r.table.handNo - 1);
			}
			const baseHand = round.get(r.tableId)!;
			const doneThisRound = !r.table.handInProgress && r.table.handNo > baseHand;
			if (doneThisRound) {
				r.setHandHold(true);
			} else {
				allFinished = false;
			}
		}
		if (allFinished && !isOnBreak(state, now)) {
			for (const r of runners) {
				round.set(r.tableId, r.table.handNo);
				r.setHandHold(false);
			}
		}
	}

	/** Schedule a timer to wake the MTT coordinator when a synchronized break finishes (P16.1). */
	private scheduleBreakWakeup(state: MttState, until: number): void {
		if (this.breakTimers.has(state.id)) return;
		this.breakTimers.add(state.id);
		const clock = this.tables.options.clock;
		void clock.wait(this.tables.stopSignal, until).then(() => {
			this.breakTimers.delete(state.id);
			if (this.tables.isStopping || state.status !== 'running') return;
			void this.lock(state.id)
				.run(() => this.look(state))
				.catch((error: unknown) =>
					this.log.error(`Tournament ${state.id} failed break resume`, error)
				);
		});
	}

	/** Places, PKO bounties, breaks, hand-for-hand bubble, finish, then balance. Call under the lock. */
	private async look(state: MttState): Promise<void> {
		if (state.status !== 'running') return;
		// While the server stops, its tables close under the look: nobody would count as
		// seated and the tournament would end. It goes on after the restart instead.
		if (this.tables.isStopping) return;
		const now = this.now();
		const open = this.runnersOf(state);
		if (open.length === 1 && open[0].table.moving.size > 0) {
			await open[0].cancelMoves();
		}
		await this.seatMoved(state);
		if (this.tables.isStopping) return;
		const runners = this.runnersOf(state);
		const seated = new Set<string>();
		const departures: Departure[] = [];
		for (const runner of runners) {
			for (const [, player] of runner.table.players()) seated.add(player.playerId);
			for (const m of runner.table.movedOut) seated.add(m.playerId);
			for (const d of runner.takeMttDepartures()) departures.push(d);
		}
		const unseated = new Map(
			remaining(state)
				.filter((e) => !seated.has(e.player_id))
				.map((e) => [e.player_id, e])
		);
		let changed = false;
		const bountyCredits: TournamentCredit[] = [];
		// Place departures in table.departures order first so simultaneous busts break ties by starting stack (P12.1).
		for (const dep of departures) {
			const entrant = unseated.get(dep.playerId);
			if (entrant === undefined) continue;
			unseated.delete(dep.playerId);
			if (state.pko && dep.eliminatedBy?.length) {
				const awards = settlePkoKnockout(state, dep.playerId, dep.eliminatedBy);
				for (const award of awards) {
					if (!award.bot && award.amount > 0) {
						bountyCredits.push({
							playerId: award.playerId,
							amount: award.amount,
							kind: 'tourney_bounty',
							tableId: state.id
						});
					}
				}
			}
			state.places.push(placed(state, entrant, remaining(state).length));
			changed = true;
		}
		for (const entrant of unseated.values()) {
			state.places.push(placed(state, entrant, remaining(state).length));
			changed = true;
		}
		const left = remaining(state);
		if (left.length <= 1 || left.every((e) => e.bot !== null)) {
			await this.finish(state, runners, bountyCredits);
			return;
		}

		// Synchronized breaks (P16.1).
		const wasOnBreak = typeof state.break_until === 'number';
		const nowOnBreak = syncBreak(state, now);
		if (nowOnBreak && typeof state.break_until === 'number') {
			for (const r of runners) r.setHandHold(true);
			this.scheduleBreakWakeup(state, state.break_until);
			if (!wasOnBreak) changed = true;
		} else if (wasOnBreak && !nowOnBreak) {
			for (const r of runners) r.setHandHold(false);
			changed = true;
		}
		state.level = levelAt(state, now);

		if (changed || bountyCredits.length > 0) await this.save(state, bountyCredits);
		this.link(state);
		await this.balance(state, runners);
		// Sync hand-for-hand bubble play across the remaining open tables.
		const postBalanceRunners = this.runnersOf(state);
		this.syncHandForHand(state, postBalanceRunners, now);
	}

	private runnersOf(state: MttState): TableRunner[] {
		return state.tables
			.map((id) => this.tables.manager.get(id))
			.filter((r): r is TableRunner => r !== null && !r.closed);
	}

	private realTotal(runners: TableRunner[]): number {
		return runners.reduce((sum, r) => sum + r.table.players().length + r.table.movedOut.length, 0);
	}

	private async balance(state: MttState, runners: TableRunner[]): Promise<void> {
		if (runners.length <= 1) {
			if (runners.length === 1 && runners[0].table.moving.size > 0) {
				await runners[0].cancelMoves();
			}
			return;
		}
		// Count everyone seated or in transit before deciding whether a table can break, so a
		// pending move never undercounts the field and strands someone with no free seat.
		if (Math.ceil(this.realTotal(runners) / state.seats) < runners.length) {
			const counts = new Map(runners.map((r) => [r.tableId, r.table.players().length]));
			const plan = balancePlan(counts, state.seats);
			if (plan?.kind !== 'break') return;
			const broken = this.tables.manager.get(plan.table)!;
			for (const r of runners) {
				if (r !== broken && r.table.moving.size > 0) await r.cancelMoves();
			}
			for (const [, player] of broken.table.players()) {
				if (!broken.table.moving.has(player.playerId)) await this.move(broken, player.playerId);
			}
			await this.seatMoved(state);
			if (!broken.table.players().length && !broken.table.movedOut.length) {
				state.tables = state.tables.filter((id) => id !== plan.table);
				this.hfhRounds.get(state.id)?.delete(plan.table);
				await this.save(state);
				this.link(state);
				this.tables.closeMttTable(
					plan.table,
					'This table broke; its players moved to other tables.'
				);
			}
			return;
		}
		// Wait for any in-flight move to land before scheduling another balancing move.
		if (runners.some((r) => r.table.moving.size > 0 || r.table.movedOut.length > 0)) return;
		const counts = new Map(runners.map((r) => [r.tableId, r.table.players().length]));
		const plan = balancePlan(counts, state.seats);
		if (plan?.kind === 'move') {
			const from = this.tables.manager.get(plan.from)!;
			const to = this.tables.manager.get(plan.to)!;
			// TDA BB-relative balancing (P16.1): match distance from the Big Blind instead of seat 0.
			const selected = selectBalancedMove(from.table, to.table);
			if (selected) await this.move(from, selected.playerId);
		}
	}

	/**
	 * Move a player: they leave their table now between hands, or when their hand ends,
	 * and wait in its `movedOut` (saved with it) until seated at another.
	 */
	private async move(from: TableRunner, playerId: string): Promise<void> {
		await from.takeOut(playerId);
	}

	/** Seat everyone waiting to move at the table with the fewest players, in the BB-relative free seat. */
	private async seatMoved(state: MttState): Promise<void> {
		for (const from of this.runnersOf(state)) {
			for (const entry of [...from.table.movedOut]) {
				const runners = this.runnersOf(state);
				const already = runners.some((r) => r.table.seatOf(entry.playerId) !== null);
				if (!already) {
					const nonBreaking = runners.filter(
						(r) => !(runners.length > 1 && this.breaking(state, r))
					);
					const others = nonBreaking.filter((r) => r !== from);
					// Fall back to `from` only when no other non-breaking table exists (final table
					// or the other table is breaking), so a cancelled move is never stranded.
					const pool = others.length > 0 ? others : nonBreaking;
					const target = pool
						.filter((r) => r.table.freeSeats().length > 0)
						.sort((a, b) => a.table.players().length - b.table.players().length)[0];
					if (target === undefined) continue; // no room yet: it waits for the next look
					const targetSeat = pickBbRelativeFreeSeat(target.table);
					await target.seatEntrant(
						targetSeat,
						entry.playerId,
						entry.name,
						entry.chips,
						entry.bot,
						entry.away
					);
					if (entry.bot === null && target !== from) {
						void this.tables.site.push.notify(
							entry.playerId,
							mttTableMoveNotice(state.id, target.tableId, target.name)
						);
					}
				}
				await from.moved(entry.playerId);
			}
		}
		this.link(state);
	}

	/** Whether a table is the one balancing would break now. */
	private breaking(state: MttState, runner: TableRunner): boolean {
		const runners = this.runnersOf(state);
		if (runners.length <= 1) return false;
		if (Math.ceil(this.realTotal(runners) / state.seats) >= runners.length) return false;
		const counts = new Map(runners.map((r) => [r.tableId, r.table.players().length]));
		const plan = balancePlan(counts, state.seats);
		return plan?.kind === 'break' && plan.table === runner.tableId;
	}

	/** Place the rest by chips, pay the pool + winner PKO bounty, and close the tables after results. */
	private async finish(
		state: MttState,
		runners: TableRunner[],
		pendingCredits: TournamentCredit[] = []
	): Promise<void> {
		this.hfhRounds.delete(state.id);
		state.hand_for_hand = false;
		state.break_until = null;
		state.clock_resumed_at = null;
		const chips = (playerId: string): number => {
			for (const runner of runners) {
				const seat = runner.table.seatOf(playerId);
				if (seat !== null) return runner.table.stackOf(seat) + runner.table.inPotOf(seat);
				const moving = runner.table.movedOut.find((m) => m.playerId === playerId);
				if (moving) return moving.chips;
			}
			return 0;
		};
		const order = [...remaining(state)].sort((a, b) => chips(b.player_id) - chips(a.player_id));
		const top = order.map((entrant, i) => placed(state, entrant, i + 1));
		state.places.push(...[...top].reverse());
		const finishedAt = this.now();
		const credits: TournamentCredit[] = [...pendingCredits];
		if (state.pko && top.length > 0) {
			const winnerAward = settlePkoWinnerBounty(state, top[0]);
			if (winnerAward && !winnerAward.bot && winnerAward.amount > 0) {
				credits.push({
					playerId: winnerAward.playerId,
					amount: winnerAward.amount,
					kind: 'tourney_bounty',
					tableId: state.id
				});
			}
		}
		const results: TournamentResult[] = [];
		for (const place of state.places) {
			if (place.bot !== null) continue;
			if (place.prize > 0) {
				credits.push({
					playerId: place.player_id,
					amount: place.prize,
					kind: 'tourney_prize',
					tableId: state.id
				});
			}
			results.push({
				tableId: state.id,
				playerId: place.player_id,
				place: place.place,
				prize: place.prize,
				entrants: state.entrants.length,
				buyIn: state.buy_in,
				finishedAt,
				clubId: state.club_id ?? null
			});
		}
		const savedState: MttState = { ...state, status: 'finished', finished_at: finishedAt };
		await this.save(savedState, credits, results);
		state.status = 'finished';
		state.finished_at = finishedAt;
		this.link(state);
		// Anyone still waiting to move was placed by their chips above: they go nowhere now.
		for (const runner of runners) {
			runner.setHandHold(false);
			for (const entry of [...runner.table.movedOut]) await runner.moved(entry.playerId);
		}
		for (const runner of runners) await runner.tournamentOver();
		this.log.info(
			`Tournament ${state.id} finished: ${state.entrants.length} entrants, pool ${state.pool}`
		);
		this.closeLater(state);
	}

	private closeLater(state: MttState): void {
		if (this.closing.has(state.id)) return;
		this.closing.add(state.id);
		const clock = this.tables.options.clock;
		void clock
			.wait(this.tables.stopSignal, (state.finished_at ?? clock.now()) + RESULTS_SECONDS)
			.then(() => {
				this.closing.delete(state.id);
				if (this.tables.isStopping) return;
				for (const tableId of state.tables) {
					this.tables.closeMttTable(tableId, 'The tournament is over; its tables have closed.');
				}
				this.states.delete(state.id);
			});
	}

	/**
	 * Gives every person their entry back for a registering or running tournament cut short
	 * (idle eviction or moderator cancellation, P12.3), closing any open tables without
	 * eliminating or placing seated players; nothing once it is over.
	 */
	async cancel(
		id: string,
		message: string = OWNER_MTT_CANCELLED
	): Promise<{ refunded: number; tablesClosed: number }> {
		const state = this.states.get(id);
		if (state === undefined || state.status === 'finished' || state.status === 'cancelled') {
			return { refunded: 0, tablesClosed: 0 };
		}
		return this.lock(id).run(async () => {
			if (state.status === 'finished' || state.status === 'cancelled') {
				return { refunded: 0, tablesClosed: 0 };
			}
			const people = (state.status === 'running' ? state.entrants : state.registered).filter(
				(e) => e.bot === null
			);
			const tableIds = [...state.tables];
			state.status = 'cancelled';
			state.tables = [];
			this.hfhRounds.delete(id);
			const credits: TournamentCredit[] =
				state.buy_in > 0
					? people.map((e) => ({
							playerId: e.player_id,
							amount: state.buy_in,
							kind: 'tourney_refund',
							tableId: id
						}))
					: [];
			await this.save(state, credits);
			this.states.delete(id);
			this.seating.delete(id);
			for (const tableId of tableIds) {
				await this.tables.close(tableId, message);
			}
			this.log.info(
				`Tournament ${id} cancelled: closed ${tableIds.length} table(s), refunded ${people.length} entrant(s)`
			);
			return { refunded: people.length, tablesClosed: tableIds.length };
		});
	}

	// Restoring

	/** Take the saved tournaments back, after the tables are restored. */
	async restore(): Promise<void> {
		if (this.memoryStore === null) return;
		const now = this.now();
		for (const saved of await this.memoryStore.loadTournaments()) {
			let state: MttState;
			try {
				state = mttFromJson(saved);
			} catch (error) {
				this.log.error('A saved tournament could not be read', error);
				continue;
			}
			if (state.active_at === undefined) state.active_at = now;
			this.states.set(state.id, state);
			if (state.status === 'running') {
				if (state.clock_resumed_at === null && !isOnBreak(state, now)) {
					resumeBlindClock(state, now);
					await this.save(state);
				}
				this.link(state);
				await this.lock(state.id).run(() => this.look(state));
			} else if (state.status === 'finished') {
				this.link(state);
				this.closeLater(state);
			}
		}
	}

	// What the lobby, detail screen and tables show

	info(state: MttState, playerId: string): p.TournamentInfo {
		const now = this.now();
		const registering = state.status === 'registering';
		if (state.status === 'running' && state.started_at !== null) {
			state.level = levelAt(state, now);
		}
		const [small, big, ante] = levelStakes(state, state.level);
		const nextIdx = state.level + 1 < LEVELS.length ? state.level + 1 : null;
		const next = nextIdx === null ? null : levelStakes(state, nextIdx);
		const entrants = registering ? state.registered.length : state.entrants.length;
		const yourTable = this.seating.get(state.id)?.get(playerId) ?? null;
		const prizeEach = prizeContributionFor(state.buy_in, state.pko === true);
		return {
			status: state.status,
			buy_in: state.buy_in,
			start_stack: state.start_stack,
			level_seconds: state.level_seconds,
			level: state.level + 1,
			small_blind: small,
			big_blind: big,
			ante,
			next: next === null ? null : { small_blind: next[0], big_blind: next[1], ante: next[2] },
			next_level_at: state.status === 'running' ? nextLevelAt(state, now) : null,
			started_at: state.started_at,
			finished_at: state.finished_at,
			seats: state.seats,
			entrants,
			left: registering ? entrants : remaining(state).length,
			pool: registering ? prizeEach * state.field : state.pool,
			payouts: registering ? [] : state.payouts.map((_, i) => prizeFor(state, i + 1)),
			places: [...state.places]
				.sort((a, b) => a.place - b.place)
				.map((x) => ({
					place: x.place,
					name: x.name,
					bot: x.bot !== null,
					prize: x.prize,
					you: x.player_id === playerId
				})),
			host: state.host === playerId,
			fill: state.fill,
			kind: 'mtt',
			field: state.field,
			tables: state.tables.length,
			your_table: yourTable,
			table_ids: [...state.tables]
		};
	}

	/** Full live tournament lobby detail for `GET /api/tournaments/:id` (P16.1, P16.2). */
	detail(state: MttState, playerId: string): TournamentDetailResponse {
		const now = this.now();
		const baseInfo = this.info(state, playerId);
		const bigBlind = Math.max(1, baseInfo.big_blind);
		const runners = this.runnersOf(state);
		const liveEntries: Omit<TournamentLeaderboardEntry, 'rank'>[] = [];
		const tableRows: TournamentDetailResponse['tables'] = [];
		const aliveByPlayer = new Map<
			string,
			{ chips: number; tableId: string; seat: number | null }
		>();

		for (const runner of runners) {
			const stacks: number[] = [];
			for (const [seat, player] of runner.table.players()) {
				const chips = runner.table.stackOf(seat) + runner.table.inPotOf(seat);
				stacks.push(chips);
				aliveByPlayer.set(player.playerId, { chips, tableId: runner.tableId, seat });
				liveEntries.push({
					name: player.name,
					ref: publicRef(player.playerId),
					bot: player.bot !== null,
					chips,
					chips_bb: Number((chips / bigBlind).toFixed(1)),
					table_id: runner.tableId,
					seat,
					bounty: state.pko ? (state.bounties?.[player.playerId] ?? 0) : null,
					bounties_won: state.bounties_won?.[player.playerId] ?? 0,
					you: player.playerId === playerId
				});
			}
			for (const moved of runner.table.movedOut) {
				stacks.push(moved.chips);
				aliveByPlayer.set(moved.playerId, {
					chips: moved.chips,
					tableId: runner.tableId,
					seat: null
				});
				liveEntries.push({
					name: moved.name,
					ref: publicRef(moved.playerId),
					bot: moved.bot !== null,
					chips: moved.chips,
					chips_bb: Number((moved.chips / bigBlind).toFixed(1)),
					table_id: runner.tableId,
					seat: null,
					bounty: state.pko ? (state.bounties?.[moved.playerId] ?? 0) : null,
					bounties_won: state.bounties_won?.[moved.playerId] ?? 0,
					you: moved.playerId === playerId
				});
			}
			const sum = stacks.reduce((a, b) => a + b, 0);
			tableRows.push({
				table_id: runner.tableId,
				name: runner.name,
				players: stacks.length,
				avg_stack: stacks.length ? Math.round(sum / stacks.length) : 0,
				min_stack: stacks.length ? Math.min(...stacks) : 0,
				max_stack: stacks.length ? Math.max(...stacks) : 0,
				hand_in_progress: runner.table.handInProgress
			});
		}

		if (state.status === 'registering') {
			for (const reg of state.registered) {
				liveEntries.push({
					name: reg.name,
					ref: publicRef(reg.player_id),
					bot: reg.bot !== null,
					chips: state.start_stack,
					chips_bb: Number((state.start_stack / bigBlind).toFixed(1)),
					table_id: null,
					seat: null,
					bounty: state.pko ? startingBountyFor(state.buy_in, true) : null,
					bounties_won: 0,
					you: reg.player_id === playerId
				});
			}
		}

		liveEntries.sort(
			(a, b) => b.chips - a.chips || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
		);
		const leaderboard: TournamentLeaderboardEntry[] = liveEntries.map((entry, idx) => ({
			rank: idx + 1,
			...entry
		}));

		const totalChips = leaderboard.reduce((sum, e) => sum + e.chips, 0);
		const averageStack = leaderboard.length > 0 ? Math.round(totalChips / leaderboard.length) : 0;
		const paidPlaces =
			state.status === 'registering' ? payoutsFor(state.field).length : state.payouts.length;
		const remainingCount =
			state.status === 'registering' ? state.registered.length : remaining(state).length;
		const onBubble =
			state.status === 'running' &&
			paidPlaces > 0 &&
			!isLateRegOpen(state, now) &&
			remainingCount === paidPlaces + 1;
		const isItm =
			state.status === 'running' &&
			paidPlaces > 0 &&
			!isLateRegOpen(state, now) &&
			remainingCount <= paidPlaces;

		const viewerRow = leaderboard.find((e) => e.you) ?? null;
		const viewerPlace = state.places.find((x) => x.player_id === playerId) ?? null;
		const viewerRegistered =
			state.registered.some((e) => e.player_id === playerId) ||
			state.entrants.some((e) => e.player_id === playerId);
		const viewerReentries = state.reentries?.[playerId] ?? 0;
		const maxReentries = state.max_reentries ?? 1;
		let viewerStatus: TournamentDetailResponse['viewer']['status'] = 'none';
		if (viewerPlace !== null) viewerStatus = 'eliminated';
		else if (viewerRow !== null && state.status === 'running') {
			viewerStatus = onBubble ? 'bubble' : isItm ? 'itm' : 'playing';
		} else if (viewerRegistered) {
			viewerStatus = 'registered';
		}

		const activePayoutPercents =
			state.status === 'registering' ? payoutsFor(state.field) : state.payouts;
		const displayPool = baseInfo.pool;
		const payoutTiers = activePayoutPercents.map((percent, i) => ({
			place: i + 1,
			percent,
			prize: prizeFor({ payouts: activePayoutPercents, pool: displayPool }, i + 1)
		}));

		const onBreak = isOnBreak(state, now);
		return {
			id: state.id,
			name: state.name,
			kind: 'mtt',
			status: state.status,
			private: state.private,
			club_id: state.club_id ?? null,
			structure: state.structure ?? 'standard',
			ante_mode: state.ante_mode ?? 'classic',
			starting_stack: state.start_stack,
			buy_in: state.buy_in,
			level_seconds: state.level_seconds,
			break_every_levels: state.break_every_levels ?? 0,
			break_seconds: state.break_seconds ?? DEFAULT_BREAK_SECONDS,
			on_break: onBreak,
			break_ends_at: onBreak ? (state.break_until ?? null) : null,
			late_reg_levels: state.late_reg_levels ?? 0,
			late_reg_open: isLateRegOpen(state, now),
			reentry_allowed: state.reentry_allowed === true,
			max_reentries: maxReentries,
			addon_allowed: state.addon_allowed === true,
			addon_chips: state.addon_chips ?? state.start_stack,
			addon_cost: state.addon_cost ?? state.buy_in,
			pko: state.pko === true,
			starting_bounty: startingBountyFor(state.buy_in, state.pko === true),
			hand_for_hand: state.hand_for_hand === true,
			bubble: onBubble,
			remaining_count: remainingCount,
			paid_places: paidPlaces,
			average_stack: averageStack,
			average_stack_bb: Number((averageStack / bigBlind).toFixed(1)),
			blind_schedule: blindSchedulePreview(state),
			payout_tiers: payoutTiers,
			leaderboard,
			table_ids: [...state.tables],
			tables: tableRows,
			places: [...state.places]
				.sort((a, b) => a.place - b.place)
				.map((x) => ({
					place: x.place,
					name: x.name,
					bot: x.bot !== null,
					prize: x.prize,
					bounties_won: state.bounties_won?.[x.player_id] ?? 0,
					you: x.player_id === playerId
				})),
			viewer: {
				registered: viewerRegistered,
				seated: viewerRow !== null && state.status === 'running',
				eliminated: viewerPlace !== null,
				rank: viewerRow?.rank ?? null,
				place: viewerPlace?.place ?? null,
				chips: viewerRow?.chips ?? null,
				bounty: state.pko ? (state.bounties?.[playerId] ?? null) : null,
				bounties_won: state.bounties_won?.[playerId] ?? 0,
				table_id: aliveByPlayer.get(playerId)?.tableId ?? baseInfo.your_table ?? null,
				status: viewerStatus,
				reentries_used: viewerReentries,
				can_reentry:
					viewerPlace !== null && viewerReentries < maxReentries && isReentryOpen(state, now),
				can_addon:
					viewerRow !== null &&
					state.status === 'running' &&
					isAddonOpen(state, now) &&
					!(state.addons?.includes(playerId) ?? false)
			},
			tournament: baseInfo
		};
	}

	/** An MTT as the lobby lists it, in a table summary's shape. */
	summary(
		state: MttState,
		playerId: string,
		blocks: ReadonlySet<string> = new Set()
	): p.TableSummary {
		const info = this.info(state, playerId);
		const mine = state.registered.some((e) => e.player_id === playerId) || info.your_table !== null;
		const active = state.status === 'registering' ? state.registered : remaining(state);
		return {
			table_id: state.id,
			name: state.name,
			seat_count: state.seats,
			small_blind: info.small_blind,
			big_blind: info.big_blind,
			min_buy_in: state.start_stack,
			max_buy_in: state.start_stack,
			private: state.private,
			people: active.filter((e) => e.bot === null).length,
			bots: state.status === 'registering' ? 0 : active.filter((e) => e.bot !== null).length,
			free_seats: state.status === 'registering' ? state.field - state.registered.length : 0,
			bot_seats: 0,
			holds: 0,
			waitlist: 0,
			hand_no: 0,
			seated: mine,
			hold: null,
			waitlist_position: null,
			blocked: active.some((e) => blocks.has(e.player_id)),
			tournament: info
		};
	}

	list(playerId: string, blocks: ReadonlySet<string> = new Set()): p.TableSummary[] {
		const out: p.TableSummary[] = [];
		for (const state of this.states.values()) {
			if (state.status === 'cancelled' || this.cancelling.has(state.id)) continue;
			const member =
				state.registered.some((e) => e.player_id === playerId) ||
				state.entrants.some((e) => e.player_id === playerId);
			if (state.private && !member) continue;
			if (state.status === 'finished' && !member) continue;
			out.push(this.summary(state, playerId, blocks));
		}
		return out;
	}

	/** Open/registering MTTs belonging to `clubId` (P14.3). */
	listForClub(
		clubId: string,
		playerId: string,
		blocks: ReadonlySet<string> = new Set()
	): p.TableSummary[] {
		const out: p.TableSummary[] = [];
		for (const state of this.states.values()) {
			if (state.club_id !== clubId) continue;
			if (
				state.status === 'cancelled' ||
				state.status === 'finished' ||
				this.cancelling.has(state.id)
			)
				continue;
			out.push(this.summary(state, playerId, blocks));
		}
		return out;
	}
}
