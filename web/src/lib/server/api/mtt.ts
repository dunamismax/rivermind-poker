/**
 * Multi-table tournaments (P11.6, D-1 play money only): a coordinator over several tables
 * in tournament mode. People register (paying a play-chip buy-in, or nothing), and at
 * the start the field is made up to its size with labelled bots and dealt at tables of
 * `seats`. The coordinator then places players as they go out at any table, moves
 * players between hands to keep the tables within one player of each other, breaks the
 * smallest table whenever the rest have room for its players, and plays the last ones
 * at a final table. Once one player has chips, or no person has, it pays the pool.
 *
 * Restart-safe: its state is saved (`tournaments`, or in memory without a database),
 * and a player who moves leaves their table into its `movedOut` list, with the chips
 * they carry, in the same save that takes them out; they leave it only once seated at
 * another table, so a restart finishes a move that was cut short. What the tables hold
 * is the truth about who is still in: an entrant at no table and moving from none has
 * gone out, and is placed. Prizes and finishes are paid and stored in
 * the transaction that saves the finished state.
 */
import { randomBytes, randomInt } from 'node:crypto';
import type * as p from '../../protocol-v2.ts';
import { BOT_LABELS, botName, Lock, type Log, type TableRunner } from '../table/runner.ts';
import { tableConfig } from '../table/table.ts';
import {
	BUY_INS,
	LEVEL_SECONDS,
	LEVELS,
	levelAt,
	payoutsFor,
	placed,
	prizeFor,
	remaining,
	RESULTS_SECONDS,
	START_STACK,
	type Entrant,
	type Placed,
	type TournamentState
} from '../table/tournament.ts';
import type { TournamentCredit, TournamentResult } from '../table/runner.ts';
import { sameText } from './auth.ts';
import { HttpError, RequestError } from './errors.ts';
import type { PlayerRecord } from './players.ts';
import { ACCOUNT_SUSPENDED, type Tables } from './tables.ts';

/** Field sizes a host may choose: two, three or four tables of nine, or more of six. */
export const MTT_FIELDS: readonly number[] = [12, 18, 27, 36];
/** Seats at each table. */
export const MTT_SEATS: readonly number[] = [6, 9];
/** Bots that may fill an MTT's field; Lifelike's personas belong to one table. */
export const MTT_BOTS: readonly string[] = [
	'heuristic',
	'medium',
	'hard',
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
	/** Everyone dealt in at the start. */
	entrants: Entrant[];
	places: Placed[];
	pool: number;
	payouts: number[];
	/** The open tables, by id. */
	tables: string[];
	/** Optional Home-Game Club owning this private tournament (P14.3). */
	club_id?: string | null;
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
		player: PlayerRecord,
		request: Required<p.NewTournamentRequest> & { club_id?: string | null }
	): Promise<{ id: string; invite: string | null }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		if (!MTT_SEATS.includes(request.seats)) {
			throw new HttpError(
				400,
				`A multi-table tournament has ${MTT_SEATS.join(' or ')} seats a table.`
			);
		}
		if (!BUY_INS.includes(request.buy_in)) {
			throw new HttpError(400, `buy_in must be one of [${BUY_INS.join(', ')}]`);
		}
		if (!LEVEL_SECONDS.includes(request.level_seconds)) {
			throw new HttpError(400, `level_seconds must be one of [${LEVEL_SECONDS.join(', ')}]`);
		}
		const field = request.field ?? MTT_FIELDS[0];
		if (!MTT_FIELDS.includes(field)) {
			throw new HttpError(400, `field must be one of ${MTT_FIELDS.join(', ')}`);
		}
		const bots = request.bots;
		if (bots !== null && !(MTT_BOTS.includes(bots) && Object.hasOwn(this.tables.bots, bots))) {
			throw new HttpError(400, 'Those bots play Sit & Go tournaments only.');
		}
		if (bots !== null && !this.tables.site.botPlays(bots, request.seats)) {
			throw new HttpError(
				400,
				`${BOT_LABELS[bots] ?? bots} does not play tables of ${request.seats}.`
			);
		}
		const clubId = request.club_id ?? null;
		let clubTag: string | null = null;
		if (clubId !== null) {
			const club = await this.tables.site.clubs.get(clubId);
			if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
				throw new HttpError(403, 'You must be a member of that club to open a club tournament.');
			}
			clubTag = club.tag;
		}
		this.tables.makeRoomFor(tableSizes(field, request.seats).length);
		const id = MTT_PREFIX + randomBytes(9).toString('base64url');
		const free = request.buy_in === 0 ? 'Free' : `${request.buy_in.toLocaleString('en-US')}-chip`;
		const isPrivate = request.private || clubId !== null;
		const state: MttState = {
			format: 1,
			kind: 'mtt',
			id,
			name: clubTag
				? `[${clubTag}] ${free} ${field}-player tournament`
				: `${free} ${field}-player tournament`,
			status: 'registering',
			buy_in: request.buy_in,
			start_stack: START_STACK,
			level_seconds: request.level_seconds,
			level: 0,
			host: player.playerId,
			fill: bots,
			private: isPrivate,
			invite: isPrivate ? randomBytes(12).toString('base64url') : null,
			seats: request.seats,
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
			...(clubId !== null ? { club_id: clubId } : {})
		};
		this.states.set(id, state);
		try {
			await this.register(player, id, state.invite);
		} catch (error) {
			this.states.delete(id);
			throw error;
		}
		if (clubId !== null) {
			void this.tables.notifyClubGameOpened(clubId, player.playerId, id, state.name);
		}
		return { id, invite: state.invite };
	}

	async register(player: PlayerRecord, id: string, invite: string | null): Promise<MttState> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = await this.get(id, player.playerId, invite);
		return this.lock(id).run(async () => {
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
			if (state.registered.length >= state.field) await this.startNow(state);
			return state;
		});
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
			if (!state.registered.length) state.status = 'cancelled';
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

	/** Make the field up with bots, seat it at its tables and deal. Call under the lock. */
	private async startNow(state: MttState): Promise<void> {
		const entrants: Entrant[] = [...state.registered];
		if (state.fill !== null) {
			for (let n = 1; entrants.length < state.field; n++) {
				entrants.push({
					player_id: `bot:${state.fill}:${state.id}:${n}`,
					name: botName(state.fill, n - 1),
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
		state.level = levelAt(
			{ started_at: now, level_seconds: state.level_seconds } as TournamentState,
			now
		);
		state.entrants = entrants;
		state.pool = state.buy_in * entrants.length;
		state.payouts = payoutsFor(entrants.length);
		const order = shuffle([...entrants]);
		const runners: TableRunner[] = [];
		for (let t = 0; t < sizes.length; t++) {
			const runner = this.tables.manager.create(
				tableConfig({
					seatCount: state.seats,
					smallBlind: LEVELS[0][0],
					bigBlind: LEVELS[0][1],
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
			mtt: state.id
		};
	}

	/** Point the tables' copies and lookups at the state. */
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
			copy.entrants = state.entrants;
			copy.places = state.places;
			copy.pool = state.pool;
			copy.payouts = state.payouts;
			copy.finished_at = state.finished_at;
			runner.mttLookup = (playerId) => ({
				yourTable: this.seating.get(state.id)?.get(playerId) ?? null,
				tables: [...state.tables]
			});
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

	/** Places, the finish, then one move or table break. Call under the lock. */
	private async look(state: MttState): Promise<void> {
		if (state.status !== 'running') return;
		// While the server stops, its tables close under the look: nobody would count as
		// seated and the tournament would end. It goes on after the restart instead.
		if (this.tables.isStopping) return;
		const open = this.runnersOf(state);
		if (open.length === 1 && open[0].table.moving.size > 0) {
			await open[0].cancelMoves();
		}
		await this.seatMoved(state);
		if (this.tables.isStopping) return;
		const runners = this.runnersOf(state);
		const seated = new Set<string>();
		const departedOrder: string[] = [];
		for (const runner of runners) {
			for (const [, player] of runner.table.players()) seated.add(player.playerId);
			for (const m of runner.table.movedOut) seated.add(m.playerId);
			for (const d of runner.takeMttDepartures()) departedOrder.push(d.playerId);
		}
		const unseated = new Map(
			remaining(state)
				.filter((e) => !seated.has(e.player_id))
				.map((e) => [e.player_id, e])
		);
		let changed = false;
		// Place departures in table.departures order first so simultaneous busts break ties by starting stack (P12.1).
		for (const playerId of departedOrder) {
			const entrant = unseated.get(playerId);
			if (entrant === undefined) continue;
			unseated.delete(playerId);
			state.places.push(placed(state, entrant, remaining(state).length));
			changed = true;
		}
		for (const entrant of unseated.values()) {
			state.places.push(placed(state, entrant, remaining(state).length));
			changed = true;
		}
		const left = remaining(state);
		if (left.length <= 1 || left.every((e) => e.bot !== null)) {
			await this.finish(state, runners);
			return;
		}
		if (changed) await this.save(state);
		this.link(state);
		await this.balance(state, runners);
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
			const player = from.table.players().find(([, x]) => !from.table.moving.has(x.playerId));
			if (player) await this.move(from, player[1].playerId);
		}
	}

	/**
	 * Move a player: they leave their table now between hands, or when their hand ends,
	 * and wait in its `movedOut` (saved with it) until seated at another.
	 */
	private async move(from: TableRunner, playerId: string): Promise<void> {
		await from.takeOut(playerId);
	}

	/** Seat everyone waiting to move at the table with the fewest players and a free seat. */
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
					const free = target.table.freeSeats();
					await target.seatEntrant(
						free[randomInt(free.length)],
						entry.playerId,
						entry.name,
						entry.chips,
						entry.bot,
						entry.away
					);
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

	/** Place the rest by chips, pay the pool and close the tables after the results. */
	private async finish(state: MttState, runners: TableRunner[]): Promise<void> {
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
		state.status = 'finished';
		state.finished_at = this.now();
		const credits: TournamentCredit[] = [];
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
				finishedAt: state.finished_at,
				clubId: state.club_id ?? null
			});
		}
		await this.save(state, credits, results);
		this.link(state);
		// Anyone still waiting to move was placed by their chips above: they go nowhere now.
		// (Under load a look can finish the tournament before a free seat is found for them.)
		for (const runner of runners) {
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
			// Mark cancelled and drop from `states` before closing tables so no table close
			// triggers `look()` to place or eliminate seated entrants.
			state.status = 'cancelled';
			state.tables = [];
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
		for (const saved of await this.memoryStore.loadTournaments()) {
			let state: MttState;
			try {
				state = mttFromJson(saved);
			} catch (error) {
				this.log.error('A saved tournament could not be read', error);
				continue;
			}
			if (state.active_at === undefined) state.active_at = this.now();
			this.states.set(state.id, state);
			if (state.status === 'running') {
				this.link(state);
				await this.lock(state.id).run(() => this.look(state));
			} else if (state.status === 'finished') {
				this.link(state);
				this.closeLater(state);
			}
		}
	}

	// What the lobby and tables show

	info(state: MttState, playerId: string): p.TournamentInfo {
		const registering = state.status === 'registering';
		if (state.status === 'running' && state.started_at !== null) {
			state.level = levelAt(state as unknown as TournamentState, this.now());
		}
		const [small, big, ante] = LEVELS[state.level];
		const next = state.level + 1 < LEVELS.length ? LEVELS[state.level + 1] : null;
		const entrants = registering ? state.registered.length : state.entrants.length;
		const yourTable = this.seating.get(state.id)?.get(playerId) ?? null;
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
			next_level_at:
				state.status === 'running' && state.started_at !== null && next !== null
					? state.started_at + (state.level + 1) * state.level_seconds
					: null,
			started_at: state.started_at,
			finished_at: state.finished_at,
			seats: state.seats,
			entrants,
			left: registering ? entrants : remaining(state).length,
			pool: registering ? state.buy_in * state.field : state.pool,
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
