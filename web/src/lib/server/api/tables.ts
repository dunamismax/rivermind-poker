/**
 * The site's tables and sockets, ported from `Server` in
 * `rivermind/server/app.py` (P4B.5b), on the {@link Site} of P4B.5a.
 *
 * Each table runs as a `TableRunner`. After every change at a table, a
 * listener builds each subscribed player's own view and sends it on that
 * player's socket, so a slow client never holds up a table.
 *
 * A player's seat is marked disconnected when their last socket following
 * that table closes, and connected again when one follows it; the table's
 * clock then sits them out if they stay away. A table closes when no person
 * holds a seat. A table no person has used for six hours closes, and so does a
 * practice table after an hour (P6A.18): a sweep looks every minute, and idle
 * tables are also evicted when the server needs room. The owner can list the
 * tables and close any of them from the host (`list`, `close`; P6A.18).
 *
 * Buy-ins and rebuys are paid from the wallet before they reach the table
 * and refunded if the table refuses them; chips come back when the player
 * leaves or a waiting rebuy no longer fits, and when a table closes with
 * them still seated.
 *
 * The lobby (P4.3) lists the public tables with filters and seats people at
 * them. Bots keep the seats warm: a person who wants a seat at a table full
 * of bots takes a bot's, at once between hands or when the bot's hand ends,
 * and a seat a person leaves goes to the first player on the waitlist or else
 * back to a bot. A private table is unlisted and needs its invite code.
 *
 * Practice (P6.0b): each guest has at most one practice table, heads-up
 * against RiverMind Easy, which only they can follow and which is not
 * listed. Its chips never come from or go back to the wallet. Practice tables
 * have a capacity of their own (P6A.5), apart from the tables people share, so
 * neither can refuse the other; when practice is full, the practice table
 * nobody follows that has been idle longest closes at once to make room.
 *
 * With a table store every table is saved after each change and before any
 * socket hears of it, and the open tables are restored at start-up. Nobody is
 * connected to a restored table yet, so its people are marked disconnected
 * until they rejoin.
 */
import { randomBytes, randomInt } from 'node:crypto';
import type { Voice } from './voice.ts';
import type * as p from '../../protocol-v2.ts';
import { ChampionPolicy, HARD } from '../bots/champions.ts';
import { analyzeDecisionDeep, decisionBeforeAction, type DeepCoachAdvice } from '../bots/coach.ts';
import type { NativeCoachSolver } from '../bots/native.ts';
import {
	buildMultiDrillSetup,
	buildMultiReplaySetup,
	isDrillId,
	PRACTICE_SEAT_COUNTS,
	PRACTICE_STACK_BBS,
	resolveDrillSeats,
	type MultiSetupHandSpec
} from './drills.ts';
import { defaultBots } from '../bots/policies.ts';
import { FormatError } from '../engine/history.ts';
import { Action } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { seatOf } from './hands.ts';
import {
	BOT_LABELS,
	runnerOptions,
	TableManager,
	type BotPolicy,
	type Listener,
	type Log,
	type RunnerOptions,
	type TableRunner,
	type TournamentResult
} from '../table/runner.ts';
import { Signal } from '../table/clock.ts';
import { tableFromDict } from '../table/snapshot.ts';
import {
	ALLOWED_LEVEL_SECONDS,
	ANTE_MODES,
	BUY_INS,
	isAddonOpen,
	isLateRegOpen,
	isReentryOpen,
	LEVEL_SECONDS,
	newTournament,
	payoutsFor,
	prizeContributionFor,
	remaining,
	RESULTS_SECONDS,
	startingBountyFor,
	STRUCTURE_PRESETS,
	TOURNAMENT_STRUCTURES,
	type AnteMode,
	type TournamentStructure
} from '../table/tournament.ts';
import { TableSaver, type FinishedHand, type TableStorage } from '../table/store.ts';
import { tableConfig, TableError, type TableConfig, type TableEvent } from '../table/table.ts';
import { publicRef, sameText } from './auth.ts';
import { HttpError, RequestError } from './errors.ts';
import type { PlayerRecord } from './players.ts';
import { PROTOCOL_VERSION } from './protocol.ts';
import { handleAllowed, REACTIONS, type Reaction, type RelationKind } from './safety.ts';
import { PRACTICE_BLINDS, sizes, STAKES, type Site } from './site.ts';
import { normalizePublicRef } from './notes.ts';
import { clubGameNotice, turnNotice, waitlistSeatReadyNotice } from './push.ts';
import { ScheduledMttRunner } from './scheduled.ts';
import { commas } from './time.ts';
import { tableEvents, tableSummary, tableView, tournamentDetail, yourHold } from './views.ts';
import { Mtts, type TournamentDetailResponse } from './mtt.ts';
import { creditsFor, InsufficientChips, type Credit } from './wallet.ts';
import type { LedgerKind } from '../db/schema.ts';

export const MAX_SUBSCRIPTIONS = 8;
/** Maximum concurrent wallet/tournament tables one player may sit at across all sockets (P13.4). */
export const MAX_SEATED_TABLES = 4;
/** User-facing refusal when a player attempts to sit at a 5th concurrent wallet/tournament table (P13.4). */
export const MAX_SEATED_MESSAGE =
	'You can play at most 4 tables at once. Leave a table before sitting at another.';
/** A turn's push notification goes this many seconds before it runs out (P11.5). */
export const TURN_ALERT_SECONDS = 10;
/** Messages a socket may have waiting to be written before it is dropped as not reading. */
export const QUEUE_LIMIT = 512;
export const LIST_LIMIT = 100;
export const DEFAULT_BIG_BLIND = 100;
export const GONE = 'That table no longer exists.';
/** RiverMind Easy, the labelled bot a guest practises against (P6.0b). */
export const PRACTICE_BOT = 'heuristic';
/** A practice table nobody uses closes after this long (P6A.18 kept its hour). */
export const PRACTICE_IDLE_SECONDS = 3600;
/**
 * A shared table closes after this long with no person using it (P6A.18, the owner):
 * nobody following it, so nobody seated and connected or watching, and no person's
 * request at it, its voice's included. Bots' play does not count.
 */
export const TABLE_IDLE_SECONDS = 6 * 3600;
/** How often the sweep for unused tables looks (P6A.18). */
export const IDLE_SWEEP_SECONDS = 60;
/** What the people at a table the sweep closes are told. */
export const IDLE_CLOSED = 'The table closed after six hours without anyone using it.';
/** What the people at a table the owner closes are told (P6A.18). */
export const OWNER_CLOSED = 'The owner closed this table.';
/** What a player removed from a seat by a moderator is told (P12.3). */
export const OWNER_KICKED = 'A moderator removed you from this table.';
/** What a player removed from a private table by its host is told (P14.1). */
export const HOST_KICKED = 'The table host removed you from this table.';
/** Buy-in depth tiers allowed on public cash tables (P13.3). */
export const PUBLIC_MAX_BUY_IN_BBS = [100, 200] as const;
/** Action clock durations (seconds) selectable on private home-game tables (P14.1). */
export const PRIVATE_ACTION_SECONDS = [15, 20, 30, 45, 60] as const;
/** Time bank reserves (seconds) selectable on private home-game tables (P14.1). */
export const PRIVATE_TIME_BANK_SECONDS = [0, 30, 60] as const;
/** Public cash-table rat-holing guard duration: 30 minutes (P13.3, D-41). */
export const RAT_HOLE_WINDOW_SECONDS = 30 * 60;
/** Maximum character length for custom private table names (P14.1). */
export const MAX_TABLE_NAME_LENGTH = 48;
/** What a suspended player is told when trying to play, connect or write (P12.3). */
export const ACCOUNT_SUSPENDED = 'This account is suspended.';
/** What a practice table closed to make room for another says (P6A.5). */
export const PRACTICE_MADE_ROOM = 'Your practice table closed to make room. Start practice again.';
/** What a request for a table is told when every table of its kind is open and in use. */
export const TABLES_FULL = 'Every table is in use; try again later.';
export const PRACTICE_FULL = 'Every practice table is in use; try again later.';
/** What a deleted guest's open sockets and practice table are told (P5D.11). */
export const GUEST_DELETED = 'This guest has been deleted. Reload to start again as a new guest.';
export const PRACTICE_REFUSED =
	'Practice chips are not from your wallet: start practice from the lobby.';
/** What a request to sit at a tournament table any other way than registering is told (P11.6). */
export const TOURNAMENT_SEATING = 'Register for the tournament to play in it.';
/** What the people at a finished tournament's table are told when it closes (P11.6). */
export const TOURNAMENT_CLOSED = 'The tournament is over; its table has closed.';

/** Python's `repr` of a list of strings or whole numbers, for messages that quote one. */
function pythonList(items: readonly (string | number)[]): string {
	return `[${items.map((item) => (typeof item === 'string' ? `'${item}'` : String(item))).join(', ')}]`;
}

/** The client end of one socket, as the table server needs it. */
export interface Transport {
	/** Send a text frame; `sent` is called once it has left the process. */
	send(text: string, sent: () => void): void;
	close(code: number): void;
}

/** Close code for a socket the server gives up on ("try again later"). */
export const CLOSE_TRY_AGAIN = 1013;

type ServerMessage =
	| p.WelcomeMessage
	| p.TableMessage
	| p.LeftTableMessage
	| p.TableClosedMessage
	| p.ReactionMessage
	| p.ErrorMessage;

/** One client socket, authenticated as one player. */
export class Connection {
	readonly playerId: string;
	readonly name: string;
	/** Table id -> the listener registered on that table's runner. */
	readonly tables = new Map<string, Listener>();
	closed = false;
	/** The page or app said it is not on screen (P11.5, `visibility`). */
	hidden = false;
	private readonly transport: Transport;
	private readonly log: Log;
	private unsent = 0;

	constructor(transport: Transport, playerId: string, name: string, log: Log) {
		this.transport = transport;
		this.playerId = playerId;
		this.name = name;
		this.log = log;
	}

	send(message: ServerMessage): void {
		if (this.closed) return;
		if (this.unsent >= QUEUE_LIMIT) {
			this.log.warn(`Dropping a client of ${this.playerId} that is not reading`);
			this.closed = true;
			this.transport.close(CLOSE_TRY_AGAIN);
			return;
		}
		this.unsent += 1;
		this.transport.send(JSON.stringify(message), () => void (this.unsent -= 1));
	}

	/** Close the socket once the messages already queued are sent. */
	end(): void {
		if (this.closed) return;
		this.closed = true;
		this.transport.close(CLOSE_TRY_AGAIN);
	}
}

export interface TablesOptions {
	/** The bots a table can seat, by kind. */
	bots?: Readonly<Record<string, BotPolicy>>;
	/** Timing, the clock and the dealer; tables deal only with a person in the hand by default. */
	runner?: Partial<RunnerOptions>;
	/** The most tables people share (not practice tables) open at once. */
	maxTables?: number;
	/** The most practice tables open at once (P6A.5). */
	maxPractice?: number;
	/** A shared table no person uses closes after this long (six hours, `TABLE_IDLE_SECONDS`). */
	idleSeconds?: number;
	/** Public cash-table rat-holing cooldown in seconds (30 minutes, `RAT_HOLE_WINDOW_SECONDS`, P13.3). */
	ratHoleSeconds?: number;
	/** With a store, tables are saved after every change and restored at start-up. */
	store?: TableStorage | null;
	/** Makes table ids and invite codes; tests pass fixed ones. */
	tableIds?: () => string;
	inviteCodes?: () => string;
	/** Called with each new or restored table before its loop starts, to listen to it from its first change. */
	onTable?: (runner: TableRunner) => void;
	/** Table voice (P4C.5): told who each table has in voice whenever that changes. */
	voice?: Voice | null;
	log?: Log;
}

/** One open table in the owner's listing (P6A.18). Times are seconds since the epoch. */
export interface OwnerTable {
	table_id: string;
	name: string;
	kind: 'public' | 'private' | 'practice';
	seats: number;
	/** The hand under way, if one is. */
	hand: number | null;
	people: {
		seat: number;
		player_id: string;
		name: string;
		chips: number;
		connected: boolean;
		sitting_out: boolean;
	}[];
	bots: { seat: number; name: string; kind: string }[];
	/** People following the table: seated and connected, or watching. */
	followers: number;
	/** When a person last asked to join its voice since the server started, or null. */
	voice_at: number | null;
	/** When a person last used it. */
	human_at: number;
	/** When it last changed, bots' play included. */
	active_at: number;
}

type ClientMessage = Exclude<p.ClientMessage, undefined>;

export class Tables {
	readonly site: Site;
	readonly bots: Readonly<Record<string, BotPolicy>>;
	readonly options: RunnerOptions;
	readonly maxTables: number;
	readonly maxPractice: number;
	readonly idleSeconds: number;
	readonly ratHoleSeconds: number;
	readonly store: TableStorage | null;
	readonly manager: TableManager;
	/** Public cash-table rat-holing memory: `${tableId}\n${playerId}` -> last cash-out stack & time (P13.3, D-41). */
	private readonly ratHole = new Map<string, { stack: number; at: number }>();
	/** (table id, player id) -> open sockets following that table. */
	private readonly watchers = new Map<string, number>();
	readonly connections = new Set<Connection>();
	/** Tables being closed, and the work closing each. */
	private readonly closing = new Map<string, Promise<void>>();
	/** Each table's saver, which holds what a failed save left unsaved (P6A.6). */
	private readonly savers = new Map<string, TableSaver>();
	/** Set by {@link stop}, which also ends a close's wait before it tries again. */
	private stopping = false;
	private wakeStopped: () => void = () => {};
	private readonly stopped = new Promise<void>((resolve) => (this.wakeStopped = resolve));
	/** Set by {@link stop}, for the sweep's wait on the table clock. */
	readonly stopSignal = new Signal();
	/** Multi-table tournaments, coordinated over their tables (P11.6). */
	readonly mtts: Mtts;
	/** Lightweight scheduler for recurring daily/weekly play-money MTTs (P16.2). */
	readonly scheduled: ScheduledMttRunner;
	/** Guest id -> their practice table's id (P6.0b). */
	readonly practice = new Map<string, string>();
	/** Guest id -> the last request to start practice, which the next one waits for. */
	private readonly practiceStarts = new Map<string, Promise<unknown>>();
	private signalled = new Set<string>();
	/**
	 * Guests marked deleted whose chips may still be at a table (P5D.11), and the
	 * erasure under way for each, which waits until no table seats them.
	 */
	private readonly deleting = new Map<string, Promise<boolean> | null>();
	/** Deleted guests still being taken out of their tables, not to be erased till that is done. */
	private readonly sweeping = new Set<string>();
	private readonly inviteCodes: () => string;
	/** Finished tournaments' tables waiting to close (P11.6). */
	private readonly finishing = new Set<string>();
	/** Invites from friends to their tables (P11.4), by code; they last {@link FRIEND_INVITE_SECONDS}. */
	private readonly friendInvites = new Map<string, FriendInviteRecord>();
	private readonly onTable: ((runner: TableRunner) => void) | null;
	readonly voice: Voice | null;
	private readonly log: Log;
	private started = false;

	constructor(site: Site, options: TablesOptions = {}) {
		this.site = site;
		this.bots = options.bots ?? defaultBots();
		this.options = runnerOptions({ requirePerson: true, ...options.runner });
		this.log = options.log ?? this.options.log;
		this.maxTables = options.maxTables ?? 200;
		this.maxPractice = options.maxPractice ?? 300;
		this.idleSeconds = options.idleSeconds ?? TABLE_IDLE_SECONDS;
		this.ratHoleSeconds = options.ratHoleSeconds ?? RAT_HOLE_WINDOW_SECONDS;
		this.store = options.store ?? null;
		this.inviteCodes = options.inviteCodes ?? (() => randomBytes(12).toString('base64url'));
		this.onTable = options.onTable ?? null;
		this.voice = options.voice ?? null;
		this.mtts = new Mtts(this, this.log);
		this.scheduled = new ScheduledMttRunner(this, this.site.scheduled, this.log);
		this.manager = new TableManager(
			this.bots,
			this.options,
			(runner) => this.setup(runner),
			options.tableIds
		);
	}

	/** Restore the open tables saved in the database. Call once, before serving. */
	async start(): Promise<void> {
		if (this.started) return;
		this.started = true;
		if (this.store !== null) await this.restore(this.store);
		// Guests who asked to be deleted before a restart: finish what was left.
		for (const playerId of await this.site.players.pendingDeletions()) {
			await this.deleteGuest(playerId);
		}
		await this.scheduled.start({ seedDefaults: this.store !== null, poll: true });
		void this.sweepUnused();
	}

	/**
	 * Every minute of the table clock, close the tables nobody has used for their idle
	 * time (P6A.18). The first look is a minute after the start, by which time the people
	 * at restored tables have reconnected and count as using them again.
	 */
	private async sweepUnused(): Promise<void> {
		const clock = this.options.clock;
		while (!this.stopping) {
			await clock.wait(this.stopSignal, clock.now() + IDLE_SWEEP_SECONDS);
			if (this.stopping) return;
			try {
				this.evict();
			} catch (error) {
				this.log.error('Could not close the unused tables', error);
			}
		}
	}

	get isStopping(): boolean {
		return this.stopping;
	}

	/**
	 * A person's turn (P11.5): when about ten seconds of it are left and they are still to
	 * act, and every socket of theirs at the table is gone or off screen, push them a
	 * notification, if they asked for one.
	 */
	private watchTurn(runner: TableRunner, event: TableEvent): void {
		const seat = event.data.seat as number;
		const player = runner.table.seats[seat];
		if (player === null || player.bot !== null || runner.practice !== null) return;
		const final = event.data.final as number;
		const clock = this.options.clock;
		const at = final - TURN_ALERT_SECONDS;
		if (at <= clock.now() + 1) return;
		const seq = event.seq;
		const playerId = player.playerId;
		void clock.wait(this.stopSignal, at).then(() => {
			if (this.stopping || runner.closed) return;
			const turn = runner.table.turn;
			if (turn === null || turn.seq !== seq || runner.table.seatOf(playerId) !== seat) return;
			if (!this.away(runner.tableId, playerId)) return;
			void this.site.push.notify(
				playerId,
				turnNotice(runner.tableId, runner.name, TURN_ALERT_SECONDS)
			);
		});
	}

	/** Whether a player has no socket on screen following the table (P11.5). */
	away(tableId: string, playerId: string): boolean {
		const following = [...this.connections].filter(
			(c) => c.playerId === playerId && !c.closed && c.tables.has(tableId)
		);
		return following.every((c) => c.hidden);
	}

	/** Close a table of a multi-table tournament its coordinator broke or finished (P11.6). */
	closeMttTable(tableId: string, message: string): void {
		if (this.manager.get(tableId) !== null) this.scheduleClose(tableId, message);
	}

	/** A person used the table: followed it, acted at it or asked for its voice (P6A.18). */
	used(runner: TableRunner): void {
		runner.humanAt = this.options.clock.now();
	}

	/** A person asked to join the table's voice: that is a use, and the owner's listing shows it. */
	usedVoice(runner: TableRunner): void {
		this.used(runner);
		runner.voiceAt = runner.humanAt;
	}

	/**
	 * Delete a guest and their data (P5D.11). At once: no session opens as them, their
	 * sockets close, their practice table closes, they give up held seats and waitlist
	 * places, and they leave every seat. A seat in a hand under way is given up when the
	 * hand ends, as any leaving player's is (they check or fold till then), and its chips
	 * go back to their wallet as always. Once no table seats them, their data is erased
	 * (`Site.erase`). Resolves true when that is done, false while a hand still holds
	 * them; repeated after a restart from `start`.
	 */
	async deleteGuest(playerId: string): Promise<boolean> {
		await this.site.markDeleted(playerId);
		if (!this.deleting.has(playerId)) this.deleting.set(playerId, null);
		this.sweeping.add(playerId);
		try {
			await this.sweep(playerId);
		} finally {
			this.sweeping.delete(playerId);
		}
		await this.settled();
		return this.eraseIfFree(playerId);
	}

	/**
	 * A player's chips at wallet tables and locked tournament entries (P11.2, P12.1):
	 * cash stacks, chips in a hand under way, waiting rebuys, and buy-ins locked in
	 * registering or active Sit-and-Go and multi-table tournaments. Practice chips never
	 * came from a wallet.
	 */
	chipsInPlay(playerId: string): number {
		let chips = 0;
		for (const runner of this.manager.tables.values()) {
			if (runner.closed || runner.practice !== null) continue;
			if (runner.tournament !== null) {
				const t = runner.tournament;
				if (
					t.mtt === undefined &&
					(t.status === 'registering' || t.status === 'running') &&
					runner.table.seatOf(playerId) !== null
				) {
					chips += t.buy_in;
				}
				continue;
			}
			for (const [seat, player] of runner.table.players()) {
				if (player.playerId !== playerId) continue;
				chips += runner.table.stackOf(seat) + runner.table.inPotOf(seat) + player.pendingRebuy;
			}
		}
		for (const state of this.mtts.states.values()) {
			if (state.buy_in <= 0) continue;
			if (state.status === 'registering') {
				if (state.registered.some((e) => e.player_id === playerId)) chips += state.buy_in;
			} else if (state.status === 'running') {
				if (
					state.entrants.some((e) => e.player_id === playerId) &&
					!state.places.some((x) => x.player_id === playerId)
				) {
					chips += state.buy_in;
				}
			}
		}
		return chips;
	}

	/** Close a deleted guest's sockets and practice table, and take them out of every table. */
	private async sweep(playerId: string, notice: string = GUEST_DELETED): Promise<void> {
		for (const connection of [...this.connections]) {
			if (connection.playerId !== playerId) continue;
			connection.send({
				type: 'error',
				code: 'unauthorized',
				message: notice,
				table_id: null
			});
			connection.end();
		}
		await this.practiceStarts.get(playerId)?.catch(() => {});
		const practice = this.practice.get(playerId);
		if (practice !== undefined) await this.close(practice, notice);
		for (const runner of [...this.manager.tables.values()]) {
			if (runner.closed || this.closing.has(runner.tableId)) continue;
			try {
				if (runner.table.waitlistPosition(playerId) !== null) {
					await runner.leaveWaitlist(playerId);
				}
				if (runner.table.reservationOf(playerId) !== null) {
					await runner.cancelReservation(playerId);
				}
				if (runner.table.seatOf(playerId) !== null) await runner.leave(playerId);
			} catch (error) {
				// The table closed while this waited its turn: closing paid them back.
				if (!(error instanceof TableError)) throw error;
			}
		}
	}

	/**
	 * Disconnect a newly suspended player from every active socket and remove them cleanly
	 * from open tables and holds, preserving and refunding chips (P12.3).
	 */
	async disconnectSuspended(playerId: string): Promise<void> {
		this.site.forget(playerId);
		await this.sweep(playerId, ACCOUNT_SUSPENDED);
	}

	/**
	 * Remove a seated person from `tableId` at `seat` (0-based) on a moderator's call
	 * (P12.3). Between hands they leave at once and their stack + pending rebuy go back to
	 * their wallet; mid-hand they are marked leaving, folded on their turn, and paid back
	 * cleanly when the hand settles (or if the table closes first, in-pot chips included).
	 */
	async kick(
		tableId: string,
		seat: number
	): Promise<{ tableId: string; seat: number; playerId: string; name: string; deferred: boolean }> {
		const runner = this.manager.get(tableId);
		if (runner === null || this.closing.has(tableId)) {
			throw new HttpError(404, `No open table ${tableId}.`);
		}
		if (!Number.isInteger(seat) || seat < 0 || seat >= runner.table.config.seatCount) {
			throw new HttpError(400, `There is no seat ${seat + 1} at table ${tableId}.`);
		}
		const occupant = runner.table.seats[seat];
		if (occupant === null) {
			throw new HttpError(404, `Seat ${seat + 1} at table ${tableId} is empty.`);
		}
		if (occupant.bot !== null) {
			throw new HttpError(400, `Seat ${seat + 1} at table ${tableId} is a bot.`);
		}
		const playerId = occupant.playerId;
		const name = occupant.name;
		try {
			await runner.leave(playerId);
		} catch (error) {
			if (!(error instanceof TableError && error.code === 'not_seated')) throw error;
		}
		const deferred = runner.table.seatOf(playerId) !== null;
		for (const connection of [...this.connections]) {
			if (connection.playerId !== playerId || !connection.tables.has(tableId)) continue;
			connection.send({
				type: 'error',
				code: 'bad_request',
				message: OWNER_KICKED,
				table_id: tableId
			});
			await this.unfollow(connection, tableId);
			connection.send({ type: 'left_table', table_id: tableId });
		}
		return { tableId, seat, playerId, name, deferred };
	}

	/** Whether some table still seats the guest, as a player or one leaving at the hand's end. */
	private seatsGuest(playerId: string): boolean {
		for (const runner of this.manager.tables.values()) {
			if (!runner.closed && runner.table.seatOf(playerId) !== null) return true;
		}
		return false;
	}

	/** Erase a guest marked deleted once no table seats them. True once erased. */
	private eraseIfFree(playerId: string): Promise<boolean> {
		if (!this.deleting.has(playerId)) return Promise.resolve(true);
		const running = this.deleting.get(playerId);
		if (running) return running;
		if (this.sweeping.has(playerId) || this.seatsGuest(playerId)) return Promise.resolve(false);
		const erasing = this.site
			.erase(playerId)
			.then(() => {
				this.deleting.delete(playerId);
				this.log.info(`Erased a deleted guest's data`);
				return true;
			})
			.catch((error: unknown) => {
				this.deleting.set(playerId, null);
				this.log.error(`Could not erase deleted guest ${playerId}`, error);
				return false;
			});
		this.deleting.set(playerId, erasing);
		return erasing;
	}

	/** Erase every guest marked deleted whom no table seats any more. */
	private eraseFreed(): void {
		for (const playerId of [...this.deleting.keys()]) void this.eraseIfFree(playerId);
	}

	/** Resolves once every erasure under way has finished (for tests). */
	async erased(): Promise<void> {
		await Promise.allSettled([...this.deleting.values()]);
	}

	/** Stop every table. A change being saved or published finishes first. */
	async stop(): Promise<void> {
		this.stopping = true;
		this.scheduled.stop();
		// Pause active blind clocks before shutdown so maintenance downtime never advances blinds (P16.1).
		for (const runner of [...this.manager.tables.values()]) {
			if (runner.tournament !== null && runner.tournament.mtt === undefined) {
				await runner.pauseTournamentClock();
			}
		}
		await this.mtts.pauseAllForShutdown();
		this.wakeStopped();
		this.stopSignal.set();
		this.voice?.stop();
		await Promise.allSettled([...this.closing.values()]);
		await this.manager.shutdown();
	}

	/** Send voice the lists of every table `playerId` sits at again, as after a block (P4C.5). */
	async voiceRefresh(playerId: string): Promise<void> {
		if (this.voice === null) return;
		for (const runner of [...this.manager.tables.values()]) {
			if (runner.table.seatOf(playerId) !== null) await this.voice.refresh(runner);
		}
	}

	/** Resolves once every table being closed and idle MTT being cancelled has settled (for tests). */
	async settled(): Promise<void> {
		while (this.closing.size) await Promise.allSettled([...this.closing.values()]);
		await this.mtts.settled();
	}

	private setup(runner: TableRunner): void {
		// Record public cash-table cash-out stacks before saver/cashOut drains departures (P13.3, D-41).
		runner.beforePublish.push((r) => this.recordRatHole(r));
		if (runner.practice === null && runner.tournament === null) {
			runner.autoRebuyHook = (r) => this.runAutoRebuy(r);
		}
		if (this.store !== null) {
			// Pays departing chips in the same transaction as the save.
			const saver = new TableSaver(this.store, this.log);
			this.savers.set(runner.tableId, saver);
			runner.beforePublish.push(saver.hook);
		} else {
			runner.beforePublish.push((r) => this.cashOut(r));
			runner.beforePublish.push((r) => this.rememberHands(r));
		}
		runner.listeners.push((r, events) => this.watchTable(r, events));
		this.voice?.watch(runner);
		this.onTable?.(runner);
	}

	/**
	 * Remember cash-out stacks for 30 minutes on public cash tables (P13.3, D-41).
	 * Strictly NEVER applied to private, practice, or tournament tables.
	 */
	private recordRatHole(runner: TableRunner): void {
		if (
			this.ratHoleSeconds <= 0 ||
			runner.private ||
			runner.practice !== null ||
			runner.tournament !== null
		) {
			return;
		}
		const now = this.options.clock.now();
		for (const d of runner.table.departures) {
			if (!d.left || d.bot) continue;
			this.ratHole.set(`${runner.tableId}\n${d.playerId}`, { stack: d.chips, at: now });
		}
	}

	/**
	 * Minimum buy-in required for `playerId` at `runner`, accounting for the 30-minute
	 * public cash-table rat-holing guard (P13.3, D-41). Private/practice tables always
	 * return `config.minBuyIn`.
	 */
	minimumBuyInFor(playerId: string, runner: TableRunner): number {
		const config = runner.table.config;
		if (runner.private || runner.practice !== null || runner.tournament !== null) {
			return config.minBuyIn;
		}
		const key = `${runner.tableId}\n${playerId}`;
		const record = this.ratHole.get(key);
		if (record === undefined) return config.minBuyIn;
		if (this.options.clock.now() - record.at >= this.ratHoleSeconds) {
			this.ratHole.delete(key);
			return config.minBuyIn;
		}
		return Math.max(config.minBuyIn, Math.min(record.stack, config.maxBuyIn));
	}

	/**
	 * Server-authoritative cash-table auto-top-up between hands (P13.3, D-1).
	 * Debits the player's play-chip wallet and applies a standard `rebuy` (refunding if
	 * refused), strictly respecting wallet balance and buy-in bounds.
	 */
	private async runAutoRebuy(runner: TableRunner): Promise<void> {
		if (runner.closed || runner.practice !== null || runner.tournament !== null) return;
		if (runner.table.handInProgress) return;
		const config = runner.table.config;
		for (const [seat, player] of runner.table.players()) {
			if (player.bot !== null) continue;
			const need = runner.table.autoRebuyNeeded(seat);
			if (need <= 0) continue;
			const balance = await this.site.wallet.balance(player.playerId);
			const amount = Math.min(need, balance);
			if (amount <= 0 || player.stack + amount < config.minBuyIn) {
				runner.markAutoRebuyAttempted(player.playerId);
				continue;
			}
			try {
				await this.payIn(player.playerId, amount, 'rebuy', runner.tableId);
			} catch (error) {
				if (error instanceof RequestError) {
					runner.markAutoRebuyAttempted(player.playerId);
					continue;
				}
				throw error;
			}
			try {
				await runner.rebuy(player.playerId, amount);
			} catch (error) {
				await this.refund(player.playerId, amount, runner.tableId);
				if (error instanceof TableError) {
					runner.markAutoRebuyAttempted(player.playerId);
					continue;
				}
				throw error;
			}
		}
	}

	/** Without a database: pay departing chips back to the wallets (practice chips stay at the table). */
	private async cashOut(runner: TableRunner): Promise<void> {
		const departures = runner.table.drainDepartures();
		for (const result of runner.takeTournamentResults()) {
			this.site.tournaments.add(result);
			this.site.invalidateTournamentBoard();
		}
		const credits =
			runner.practice !== null || runner.tournament !== null
				? []
				: creditsFor(runner.tableId, departures);
		for (const credit of [...credits, ...runner.takeTournamentCredits()]) {
			await this.site.wallet.credit(credit.playerId, credit.amount, credit.kind, credit.tableId);
		}
	}

	/** Without a database: keep finished hands for the players' hand histories (P4.6). */
	private rememberHands(runner: TableRunner): void {
		const archive = this.site.memoryHands;
		if (archive === null) return;
		const houseRules = runner.table.allowRunItTwice || runner.table.allowRabbitHunt;
		for (const finished of runner.table.finished) {
			archive.add(
				runner.tableId,
				runner.name,
				finished,
				runner.practice !== null,
				this.site.clock(),
				runner.tournament !== null,
				runner.clubId,
				houseRules
			);
		}
		for (const reveal of runner.table.handReveals) {
			archive.reveal(runner.tableId, reveal.handNo, reveal.shown);
		}
		for (const hunt of runner.table.handRabbitHunts) {
			archive.rabbitHunt(runner.tableId, hunt.handNo, hunt.cards);
		}
	}

	// Wallets

	/** Take a buy-in or rebuy from the wallet before it reaches the table. */
	async payIn(
		playerId: string,
		amount: number,
		kind: LedgerKind,
		tableId: string | null
	): Promise<void> {
		if (!Number.isSafeInteger(amount) || amount <= 0) {
			throw new RequestError('bad_buy_in', 'a buy-in is a positive whole number of chips');
		}
		try {
			await this.site.wallet.debit(playerId, amount, kind, tableId);
		} catch (error) {
			if (error instanceof InsufficientChips) {
				throw new RequestError('insufficient_chips', error.message);
			}
			throw error;
		}
	}

	/** Give back chips the table refused. */
	async refund(playerId: string, amount: number, tableId: string | null): Promise<void> {
		await this.site.wallet.credit(playerId, amount, 'refund', tableId);
	}

	/**
	 * Whether every open table saved in the database could be restored by this
	 * build, without restoring, running or changing any: a release candidate's
	 * check while the live server still owns the tables. True without a store.
	 */
	async restorable(): Promise<boolean> {
		if (this.store === null) return true;
		let ok = true;
		for (const saved of await this.store.loadOpen()) {
			try {
				tableFromDict(saved.state, () => this.options.clock.now());
			} catch (error) {
				if (!(error instanceof FormatError || error instanceof RangeError)) throw error;
				this.log.error(`Table ${saved.tableId} could not be restored by this build`, error);
				ok = false;
			}
		}
		return ok;
	}

	/** Run every open table saved in the database again. */
	private async restore(store: TableStorage): Promise<void> {
		let restored = 0;
		for (const saved of await store.loadOpen()) {
			let runner: TableRunner;
			try {
				const table = tableFromDict(saved.state, () => this.options.clock.now());
				const lobby = saved.state.lobby;
				runner = this.manager.restore(saved.tableId, table, {
					name: saved.name,
					lobby:
						typeof lobby === 'object' && lobby !== null ? (lobby as Record<string, unknown>) : null
				});
			} catch (error) {
				if (!(error instanceof FormatError || error instanceof RangeError)) throw error;
				this.log.error(`Could not restore table ${saved.tableId}; closing it`, error);
				await store.close(saved.tableId);
				continue;
			}
			restored += 1;
			if (runner.practice !== null) this.practice.set(runner.practice, saved.tableId);
			if (runner.tournament?.mtt !== undefined) {
				for (const [, player] of runner.table.players()) {
					if (player.bot === null && player.connected) {
						await runner.setConnected(player.playerId, false);
					}
				}
				continue; // its coordinator takes it back below
			}
			if (runner.tournament?.status === 'finished') {
				this.closeFinished(runner);
				continue;
			}
			if (!runner.hasPeople()) {
				this.scheduleClose(saved.tableId, 'Everyone has left the table.');
				continue;
			}
			for (const [, player] of runner.table.players()) {
				if (player.bot === null && player.connected) {
					await runner.setConnected(player.playerId, false);
				}
			}
		}
		if (restored) this.log.info(`Restored ${restored} table(s) from the database`);
		await this.mtts.restore();
	}

	// Safety (P4.5)

	/** The person in a seat, to report, mute or block: not a bot, an empty seat or oneself. */
	personAt(runner: TableRunner, seat: number, playerId: string): PlayerRecord {
		const table = runner.table;
		const player = seat >= 0 && seat < table.config.seatCount ? table.seats[seat] : null;
		if (player === null) throw new HttpError(404, 'Nobody sits in that seat.');
		if (player.bot !== null) throw new HttpError(400, 'That seat is a bot.');
		if (player.playerId === playerId) throw new HttpError(400, 'That is your own seat.');
		return { playerId: player.playerId, handle: player.name };
	}

	/** Mute or block someone, as {@link Site.setRelation}. */
	setRelation(playerId: string, target: PlayerRecord, kind: RelationKind): Promise<void> {
		return this.site.setRelation(playerId, target, kind);
	}

	/** Show a seated person's reaction to everyone following the table who has not muted them. */
	private react(connection: Connection, runner: TableRunner, reaction: Reaction): void {
		const playerId = connection.playerId;
		const seat = runner.table.seatOf(playerId);
		const player = seat === null ? null : runner.table.seats[seat];
		if (seat === null || player === null) {
			throw new RequestError('not_seated', 'Take a seat to react.');
		}
		if (!this.site.limiters.reaction.allow(playerId)) {
			throw new RequestError('rate_limited', 'Wait a moment before reacting again.');
		}
		const message: p.ReactionMessage = {
			type: 'reaction',
			table_id: runner.tableId,
			seat,
			name: player.name,
			ref: publicRef(playerId),
			reaction,
			text: REACTIONS[reaction]
		};
		for (const other of [...this.connections]) {
			if (
				other.tables.has(runner.tableId) &&
				!this.site.loadedRelations(other.playerId)?.has(playerId)
			) {
				other.send(message);
			}
		}
	}

	/** Store a signal when a person sits at a table with someone from the same address. */
	private async checkAddresses(runner: TableRunner, events: readonly TableEvent[]): Promise<void> {
		const table = runner.table;
		const addresses = this.site.addresses;
		for (const event of events) {
			if (event.kind !== 'seated' || event.data.bot) continue;
			const seat = event.data.seat as number;
			const newcomer = table.seats[seat];
			if (newcomer === null || newcomer.bot !== null) continue;
			const tag = addresses.get(newcomer.playerId);
			if (tag === undefined) continue;
			for (const [otherSeat, other] of table.players()) {
				if (
					other.bot !== null ||
					other.playerId === newcomer.playerId ||
					addresses.get(other.playerId) !== tag
				) {
					continue;
				}
				const [first, second] = [newcomer.playerId, other.playerId].sort();
				const key = `${runner.tableId}\n${first}\n${second}`;
				if (this.signalled.has(key)) continue;
				this.signalled.add(key);
				this.log.warn(
					`Two people at table ${runner.tableId} share an address: ${first} and ${second}`
				);
				try {
					await this.site.safety.signal({
						kind: 'same_address',
						tableId: runner.tableId,
						playerIds: [first, second],
						detail: {
							address: tag,
							seats: [seat, otherSeat].sort((a, b) => a - b),
							hand_no: table.handNo
						},
						at: this.site.clock()
					});
				} catch (error) {
					this.log.error(`Could not store a safety signal for table ${runner.tableId}`, error);
				}
			}
		}
	}

	// Tables

	private isWatched(tableId: string): boolean {
		const prefix = `${tableId}\n`;
		for (const key of this.watchers.keys()) if (key.startsWith(prefix)) return true;
		return false;
	}

	/**
	 * Close every table no person has used for its idle time: a followed table is in use
	 * now, and any other counts from the last time a person used it (P6A.18). Bots' play
	 * never counts, so a table of bots and a person who walked away closes too, paying the
	 * person back.
	 */
	private evict(): void {
		const now = this.options.clock.now();
		for (const [tableId, runner] of [...this.manager.tables]) {
			if (this.closing.has(tableId)) continue;
			if (runner.tournament?.mtt !== undefined) continue; // closed by its coordinator
			if (this.isWatched(tableId)) {
				runner.humanAt = now;
				continue;
			}
			const idle = runner.practice !== null ? PRACTICE_IDLE_SECONDS : this.idleSeconds;
			if (now - runner.humanAt >= idle) this.scheduleClose(tableId, IDLE_CLOSED);
		}
		this.mtts.evict(now, this.idleSeconds);
	}

	/**
	 * The open tables of one kind, practice or shared. A table being closed no
	 * longer counts, so the request whose eviction closes it gets its place (P6A.5).
	 * Shared tables include the table capacity reserved by registering MTTs (P12.1).
	 */
	openCount(practice: boolean): number {
		let count = 0;
		for (const runner of this.manager.tables.values()) {
			const isPractice = runner.practice !== null;
			if (isPractice === practice && !this.closing.has(runner.tableId)) count++;
		}
		if (!practice) count += this.mtts.reservedTables();
		return count;
	}

	/** Make room for `needed` shared tables (less `alreadyCounted` reserved), or refuse with 503. */
	makeRoomFor(needed: number, alreadyCounted = 0): void {
		this.evict();
		if (this.openCount(false) - alreadyCounted + needed > this.maxTables) {
			throw new HttpError(503, TABLES_FULL);
		}
	}

	/** Make room for one more table of the kind, or refuse with a 503. */
	private makeRoom(practice: boolean): void {
		if (!practice) {
			this.makeRoomFor(1);
			return;
		}
		this.evict();
		if (this.openCount(true) < this.maxPractice) return;
		// Full: the practice table nobody follows that has been idle longest closes now.
		let oldest: TableRunner | null = null;
		for (const runner of this.manager.tables.values()) {
			if (runner.practice === null || this.closing.has(runner.tableId)) continue;
			if (this.isWatched(runner.tableId)) continue;
			if (oldest === null || runner.humanAt < oldest.humanAt) oldest = runner;
		}
		if (oldest === null) throw new HttpError(503, PRACTICE_FULL);
		this.scheduleClose(oldest.tableId, PRACTICE_MADE_ROOM);
	}

	/** The buy-in asked for, or as much of the maximum as the wallet holds. */
	async buyInFor(
		playerId: string,
		config: TableConfig,
		requested: number | null,
		minRequired: number = config.minBuyIn
	): Promise<number> {
		const low = Math.max(config.minBuyIn, minRequired);
		const ratHoled = low > config.minBuyIn;
		if (requested === null) {
			const balance = await this.site.wallet.balance(playerId);
			const buyIn = Math.min(config.maxBuyIn, balance);
			if (buyIn < low) {
				throw new HttpError(
					400,
					ratHoled
						? `You recently cashed out of this table; returning within 30 minutes requires at least ${commas(low)} chips (you have ${commas(balance)}).`
						: `You have ${commas(balance)} chips; this table needs at least ${commas(config.minBuyIn)}.`
				);
			}
			return buyIn;
		}
		if (!(low <= requested && requested <= config.maxBuyIn)) {
			throw new HttpError(
				400,
				ratHoled
					? `Returning to this public table within 30 minutes requires buying in for at least ${commas(low)} chips (up to ${commas(config.maxBuyIn)}).`
					: `buy_in must be ${config.minBuyIn} to ${config.maxBuyIn}`
			);
		}
		return requested;
	}

	/**
	 * Count concurrent wallet and tournament tables `playerId` is seated at, holding a seat
	 * at, or registered for across all WebSocket connections (P13.4). Practice tables and
	 * spectating never count. `excludeId` avoids double-counting the target table itself.
	 */
	seatedTableCount(playerId: string, excludeId: string | null = null): number {
		let count = 0;
		for (const runner of this.openTables()) {
			if (runner.practice !== null || runner.tableId === excludeId) continue;
			if (runner.tournament?.status === 'finished') continue;
			const seat = runner.table.seatOf(playerId);
			const seated = seat !== null && !runner.table.seats[seat]?.leaving;
			if (seated || runner.table.reservationOf(playerId) !== null) count += 1;
		}
		for (const state of this.mtts.states.values()) {
			if (state.status !== 'registering' || state.id === excludeId) continue;
			if (state.registered.some((e) => e.player_id === playerId)) count += 1;
		}
		return count;
	}

	/** Enforce the server-side concurrent seated table cap (P13.4); throws HTTP 409 when full. */
	checkSeatedLimit(playerId: string, excludeId: string | null = null): void {
		if (this.seatedTableCount(playerId, excludeId) >= MAX_SEATED_TABLES) {
			throw new HttpError(409, MAX_SEATED_MESSAGE);
		}
	}

	/** Resolve a currently seated human player's id from their 16-char public ref (P14.2). */
	playerIdByRef(ref: string): string | null {
		const target = normalizePublicRef(ref);
		for (const runner of this.openTables()) {
			for (const [, player] of runner.table.players()) {
				if (player.bot === null && publicRef(player.playerId) === target) {
					return player.playerId;
				}
			}
		}
		return null;
	}

	/** Normalize a user-supplied bot kind (`easy` -> `heuristic`). */
	private normalizeBotKind(kind: string): string {
		return kind === 'easy' ? 'heuristic' : kind;
	}

	/** Start a table with the player in seat 0. Resolves to its id, the seat and any invite code. */
	async createTable(
		player: PlayerRecord,
		request: p.NewTableRequest & {
			seats: number;
			bots: string | null;
			big_blind: number;
			buy_in: number | null;
			private: boolean;
			club_id?: string | null;
		}
	): Promise<{ tableId: string; seat: number; invite: string | null }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		this.checkSeatedLimit(player.playerId);
		const clubId = request.club_id ?? null;
		let clubTag: string | null = null;
		if (clubId !== null) {
			const club = await this.site.clubs.get(clubId);
			if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
				throw new HttpError(403, 'You must be a member of that club to open a club table.');
			}
			clubTag = club.tag;
		}
		const isPrivate = request.private || clubId !== null;
		const allowRunItTwice = request.allow_run_it_twice === true;
		const allowRabbitHunt = request.allow_rabbit_hunt === true;
		const customName = request.name ?? null;
		const customSmallBlind = request.small_blind ?? null;
		const customActionSeconds = request.action_seconds ?? null;
		const customTimeBankSeconds = request.time_bank_seconds ?? null;
		const rawSeatBots = request.seat_bots ?? null;

		if (!isPrivate) {
			if (allowRunItTwice) {
				throw new HttpError(400, 'Run It Twice is available on private tables only.');
			}
			if (allowRabbitHunt) {
				throw new HttpError(400, 'Rabbit Hunting is available on private tables only.');
			}
			if (customName !== null) {
				throw new HttpError(400, 'Custom table names are available on private tables only.');
			}
			if (customSmallBlind !== null) {
				throw new HttpError(400, 'Custom blinds are available on private tables only.');
			}
			if (customActionSeconds !== null) {
				throw new HttpError(400, 'Custom action clocks are available on private tables only.');
			}
			if (customTimeBankSeconds !== null) {
				throw new HttpError(400, 'Custom time banks are available on private tables only.');
			}
			if (rawSeatBots !== null) {
				throw new HttpError(400, 'Per-seat bot mixes are available on private tables only.');
			}
		}

		const kinds = Object.keys(this.bots);
		const defaultBot = request.bots !== null ? this.normalizeBotKind(request.bots) : null;
		if (defaultBot !== null && !Object.hasOwn(this.bots, defaultBot)) {
			throw new HttpError(400, `bots must be one of ${pythonList([...kinds].sort())} or null`);
		}
		if (defaultBot !== null && !this.site.botPlays(defaultBot, request.seats)) {
			throw new HttpError(
				400,
				`${BOT_LABELS[defaultBot] ?? defaultBot} plays only at tables of ${sizes(this.site.trained[defaultBot]?.seats ?? [])} seats`
			);
		}

		// Per-seat bot mix validation (private tables only, P14.1).
		let seatBots: (string | null)[] | null = null;
		if (rawSeatBots !== null) {
			if (rawSeatBots.length > request.seats) {
				throw new HttpError(
					400,
					`seat_bots cannot have more entries than seats (${request.seats})`
				);
			}
			if (rawSeatBots[0] !== null && rawSeatBots[0] !== undefined) {
				throw new HttpError(400, 'Seat 1 is reserved for the table host.');
			}
			seatBots = new Array<string | null>(request.seats).fill(null);
			for (let s = 1; s < rawSeatBots.length; s++) {
				const raw = rawSeatBots[s];
				if (raw === null || raw === undefined) continue;
				const kind = this.normalizeBotKind(raw);
				if (!Object.hasOwn(this.bots, kind)) {
					throw new HttpError(
						400,
						`seat_bots[${s}] must be one of ${pythonList([...kinds].sort())} or null`
					);
				}
				if (!this.site.botPlays(kind, request.seats)) {
					throw new HttpError(
						400,
						`${BOT_LABELS[kind] ?? kind} plays only at tables of ${sizes(this.site.trained[kind]?.seats ?? [])} seats`
					);
				}
				seatBots[s] = kind;
			}
		}

		// Stakes & ante validation (P13.3, P14.1).
		let smallBlind: number;
		const bigBlind = request.big_blind;
		if (!isPrivate) {
			const stakes = STAKES.find(([, big]) => big === bigBlind);
			if (stakes === undefined) {
				const bigs = STAKES.map(([, big]) => big).sort((a, b) => a - b);
				throw new HttpError(400, `big_blind must be one of ${pythonList(bigs)}`);
			}
			smallBlind = stakes[0];
		} else {
			if (!Number.isInteger(bigBlind) || bigBlind < 2 || bigBlind > 10_000) {
				throw new HttpError(400, 'big_blind must be between 2 and 10,000 chips.');
			}
			const knownStakes = STAKES.find(([, big]) => big === bigBlind);
			smallBlind = customSmallBlind ?? knownStakes?.[0] ?? Math.max(1, Math.floor(bigBlind / 2));
			if (!Number.isInteger(smallBlind) || smallBlind < 1 || smallBlind > bigBlind) {
				throw new HttpError(400, 'small_blind must be between 1 and big_blind.');
			}
		}
		const ante = request.ante ?? 0;
		if (!Number.isInteger(ante) || ante < 0 || ante > bigBlind) {
			throw new HttpError(400, `ante must be between 0 and ${bigBlind} chips.`);
		}

		// Buy-in depth tier (P13.3: 100 or 200 BB on public; P14.1: 40..200 BB on private).
		const maxBuyInBb = request.max_buy_in_bb ?? 100;
		if (!isPrivate) {
			if (!(PUBLIC_MAX_BUY_IN_BBS as readonly number[]).includes(maxBuyInBb)) {
				throw new HttpError(
					400,
					`max_buy_in_bb must be one of ${pythonList([...PUBLIC_MAX_BUY_IN_BBS])}`
				);
			}
		} else if (!Number.isInteger(maxBuyInBb) || maxBuyInBb < 40 || maxBuyInBb > 200) {
			throw new HttpError(400, 'max_buy_in_bb must be between 40 and 200.');
		}

		// Custom clock settings (private tables only, P14.1).
		const actionSeconds = customActionSeconds ?? 20;
		if (
			customActionSeconds !== null &&
			!(PRIVATE_ACTION_SECONDS as readonly number[]).includes(actionSeconds)
		) {
			throw new HttpError(
				400,
				`action_seconds must be one of ${pythonList([...PRIVATE_ACTION_SECONDS])}`
			);
		}
		const timeBankSeconds = customTimeBankSeconds ?? 30;
		if (
			customTimeBankSeconds !== null &&
			!(PRIVATE_TIME_BANK_SECONDS as readonly number[]).includes(timeBankSeconds)
		) {
			throw new HttpError(
				400,
				`time_bank_seconds must be one of ${pythonList([...PRIVATE_TIME_BANK_SECONDS])}`
			);
		}

		// Custom private table name validation (profanity-filtered via handleAllowed, P14.1).
		let resolvedCustomName: string | null = null;
		if (customName !== null) {
			const trimmed = customName.trim();
			if (trimmed.length < 1 || [...trimmed].length > MAX_TABLE_NAME_LENGTH) {
				throw new HttpError(400, `Table name must be 1 to ${MAX_TABLE_NAME_LENGTH} characters.`);
			}
			if (!handleAllowed(trimmed)) {
				throw new HttpError(400, 'That table name is not allowed.');
			}
			resolvedCustomName = trimmed;
		}

		const config = tableConfig({
			seatCount: request.seats,
			smallBlind,
			bigBlind,
			ante,
			maxBuyIn: maxBuyInBb * bigBlind,
			actionSeconds,
			timeBankSeconds
		});
		const buyIn = await this.buyInFor(player.playerId, config, request.buy_in);
		this.makeRoom(false);
		const fill = seatBots !== null ? null : defaultBot;
		const defaultBaseName =
			fill === null
				? `${request.seats}-seat table`
				: fill === 'lifelike'
					? `${request.seats}-seat table with ${BOT_LABELS[fill]} bots`
					: `${request.seats}-seat table with ${BOT_LABELS[fill] ?? fill}s`;
		const baseName = resolvedCustomName ?? defaultBaseName;
		const name = clubTag ? `[${clubTag}] ${baseName}` : baseName;
		const invite = isPrivate ? this.inviteCodes() : null;
		const runner = this.manager.create(config, {
			name,
			lobby: {
				fill,
				private: isPrivate,
				invite,
				...(isPrivate ? { host_id: player.playerId } : {}),
				...(clubId !== null ? { club_id: clubId } : {})
			}
		});
		if (isPrivate) {
			runner.table.allowRunItTwice = allowRunItTwice;
			runner.table.allowRabbitHunt = allowRabbitHunt;
		}
		try {
			await this.payIn(player.playerId, buyIn, 'buy_in', runner.tableId);
		} catch (error) {
			this.scheduleClose(runner.tableId, 'The table was not needed.');
			if (error instanceof RequestError) throw new HttpError(400, error.message);
			throw error;
		}
		try {
			// Bots first: with requirePerson, nothing is dealt until the person sits.
			if (seatBots !== null) {
				for (let seat = 1; seat < request.seats; seat++) {
					const kind = seatBots[seat];
					if (kind !== null) await runner.seatBot(seat, kind);
				}
			} else if (fill !== null) {
				for (let seat = 1; seat < request.seats; seat++) await runner.seatBot(seat, fill);
			}
			await runner.sit(0, player.playerId, player.handle, buyIn);
		} catch (error) {
			await this.refund(player.playerId, buyIn, runner.tableId);
			this.scheduleClose(runner.tableId, 'The table could not be set up.');
			throw error;
		}
		if (clubId !== null) {
			void this.notifyClubGameOpened(clubId, player.playerId, runner.tableId, name);
		}
		return { tableId: runner.tableId, seat: 0, invite };
	}

	/** Live private-table host control: pause or resume dealing between hands (P14.1). */
	async hostPause(playerId: string, tableId: string, paused: boolean): Promise<void> {
		const runner = this.runner(tableId);
		await runner.setHostPaused(playerId, paused);
	}

	/** Live private-table host control: add, swap, or remove (null) a bot in `seat` (P14.1). */
	async hostManageBot(
		playerId: string,
		tableId: string,
		seat: number,
		bot: string | null
	): Promise<void> {
		const runner = this.runner(tableId);
		let resolved: string | null = null;
		if (bot !== null) {
			resolved = this.normalizeBotKind(bot);
			if (!Object.hasOwn(this.bots, resolved)) {
				const kinds = Object.keys(this.bots).sort();
				throw new RequestError('bad_request', `bot must be one of ${pythonList(kinds)} or null`);
			}
			if (!this.site.botPlays(resolved, runner.table.config.seatCount)) {
				throw new RequestError(
					'bad_request',
					`${BOT_LABELS[resolved] ?? resolved} plays only at tables of ${sizes(this.site.trained[resolved]?.seats ?? [])} seats`
				);
			}
		}
		await runner.hostManageBot(playerId, seat, resolved);
	}

	/**
	 * Live private-table host control: kick a seated human player cleanly (P14.1).
	 * Between hands they leave immediately and their chips return to their wallet;
	 * mid-hand they are marked leaving, folded on turn, and paid back when the hand finishes.
	 */
	async hostKick(
		hostPlayerId: string,
		tableId: string,
		seat: number
	): Promise<{ tableId: string; seat: number; playerId: string; name: string; deferred: boolean }> {
		const runner = this.runner(tableId);
		if (!runner.private || runner.practice !== null || runner.tournament !== null) {
			throw new RequestError('bad_request', 'only private cash tables support host kicks');
		}
		if (runner.hostId !== hostPlayerId) {
			throw new RequestError('bad_request', 'only the table host can kick players');
		}
		if (!Number.isInteger(seat) || seat < 0 || seat >= runner.table.config.seatCount) {
			throw new RequestError('unknown_seat', `there is no seat ${String(seat)}`);
		}
		const occupant = runner.table.seats[seat];
		if (occupant === null) {
			throw new RequestError('not_seated', `S${seat} is empty`);
		}
		if (occupant.bot !== null) {
			throw new RequestError('bad_request', 'use bot controls to remove a bot');
		}
		if (occupant.playerId === hostPlayerId) {
			throw new RequestError('bad_request', 'you cannot kick yourself; leave the table instead');
		}
		const targetId = occupant.playerId;
		const name = occupant.name;
		try {
			await runner.leave(targetId);
		} catch (error) {
			if (!(error instanceof TableError && error.code === 'not_seated')) throw error;
		}
		const deferred = runner.table.seatOf(targetId) !== null;
		for (const connection of [...this.connections]) {
			if (connection.playerId !== targetId || !connection.tables.has(tableId)) continue;
			connection.send({
				type: 'error',
				code: 'bad_request',
				message: HOST_KICKED,
				table_id: tableId
			});
			await this.unfollow(connection, tableId);
			connection.send({ type: 'left_table', table_id: tableId });
		}
		return { tableId, seat, playerId: targetId, name, deferred };
	}

	/** Send opt-in `push_settings.club` notifications to other members of a club (P14.3). */
	async notifyClubGameOpened(
		clubId: string,
		creatorId: string,
		tableId: string,
		gameLabel: string
	): Promise<void> {
		const club = await this.site.clubs.get(clubId);
		if (!club) return;
		const blocks = await this.site.safety.blocksInvolving(creatorId);
		const notice = clubGameNotice(club.id, club.name, tableId, gameLabel);
		for (const member of club.members) {
			if (member.playerId === creatorId || blocks.has(member.playerId)) continue;
			const relations = await this.site.relationsOf(member.playerId);
			if (relations.get(creatorId)?.kind === 'mute') continue;
			void this.site.push.notify(member.playerId, notice);
		}
	}

	// Tournaments (P11.6)

	/**
	 * Make a Sit-and-Go and seat its host, who pays the buy-in from their wallet. Its seats
	 * fill as people register; the host may start it early with two or more, the empty
	 * seats then going to bots of `request.bots` if it names a kind.
	 */
	async createTournament(
		player: PlayerRecord,
		request: Required<p.NewTournamentRequest> & {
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
		}
	): Promise<{ tableId: string; seat: number; invite: string | null }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		this.checkSeatedLimit(player.playerId);
		const clubId = request.club_id ?? null;
		let clubTag: string | null = null;
		if (clubId !== null) {
			const club = await this.site.clubs.get(clubId);
			if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
				throw new HttpError(403, 'You must be a member of that club to open a club tournament.');
			}
			clubTag = club.tag;
		}
		const structure: TournamentStructure = request.structure ?? 'standard';
		if (!TOURNAMENT_STRUCTURES.includes(structure)) {
			throw new HttpError(400, `structure must be one of ${TOURNAMENT_STRUCTURES.join(', ')}`);
		}
		const preset = STRUCTURE_PRESETS[structure];
		const seats = structure === 'shootout' ? 2 : request.seats;
		if (!Number.isInteger(seats) || seats < 2 || seats > 9) {
			throw new HttpError(400, 'seats must be 2 to 9');
		}
		if (!BUY_INS.includes(request.buy_in)) {
			throw new HttpError(400, `buy_in must be one of ${pythonList([...BUY_INS])}`);
		}
		const levelSeconds =
			request.structure === 'hyper' && request.level_seconds === LEVEL_SECONDS[0]
				? preset.levelSeconds
				: request.level_seconds;
		if (!ALLOWED_LEVEL_SECONDS.includes(levelSeconds)) {
			throw new HttpError(
				400,
				`level_seconds must be one of ${pythonList([...ALLOWED_LEVEL_SECONDS])}`
			);
		}
		const anteMode: AnteMode = request.ante_mode ?? 'classic';
		if (!ANTE_MODES.includes(anteMode)) {
			throw new HttpError(400, `ante_mode must be one of ${ANTE_MODES.join(', ')}`);
		}
		if (request.pko && request.buy_in <= 0) {
			throw new HttpError(400, 'Progressive Knockout bounties require a play-chip buy-in.');
		}
		const bots = request.bots;
		if (bots !== null && !Object.hasOwn(this.bots, bots)) {
			const kinds = Object.keys(this.bots).sort();
			throw new HttpError(400, `bots must be one of ${pythonList(kinds)} or null`);
		}
		if (bots !== null && !this.site.botPlays(bots, seats)) {
			throw new HttpError(
				400,
				`${BOT_LABELS[bots] ?? bots} plays only at tables of ${sizes(this.site.trained[bots]?.seats ?? [])} seats`
			);
		}
		const [small, big] = [10, 20];
		const startStack = preset.startStack;
		const config = tableConfig({
			seatCount: seats,
			smallBlind: small,
			bigBlind: big,
			minBuyIn: startStack,
			maxBuyIn: startStack
		});
		this.makeRoom(false);
		const free = request.buy_in === 0 ? 'Free' : `${commas(request.buy_in)}-chip`;
		const modeTag = request.pko ? ' PKO' : structure === 'hyper' ? ' Hyper' : '';
		const baseName = `${free} ${seats}-seat${modeTag} Sit & Go`;
		const name = clubTag ? `[${clubTag}] ${baseName}` : baseName;
		const isPrivate = request.private || clubId !== null;
		const invite = isPrivate ? this.inviteCodes() : null;
		const tournament = newTournament({
			buyIn: request.buy_in,
			levelSeconds,
			host: player.playerId,
			fill: bots,
			...(request.structure !== undefined ? { structure } : {}),
			...(request.ante_mode !== undefined ? { anteMode } : {}),
			...(request.break_every_levels ? { breakEveryLevels: request.break_every_levels } : {}),
			...(request.break_seconds ? { breakSeconds: request.break_seconds } : {}),
			...(request.late_reg_levels ? { lateRegLevels: request.late_reg_levels } : {}),
			...(request.reentry_allowed
				? { reentryAllowed: true, maxReentries: request.max_reentries }
				: {}),
			...(request.addon_allowed
				? { addonAllowed: true, addonChips: request.addon_chips, addonCost: request.addon_cost }
				: {}),
			...(request.pko ? { pko: true } : {})
		});
		const runner = this.manager.create(config, {
			name,
			lobby: {
				fill: null,
				private: isPrivate,
				invite,
				tournament,
				...(clubId !== null ? { club_id: clubId } : {})
			}
		});
		try {
			const seat = await this.register(player, runner);
			if (clubId !== null) {
				void this.notifyClubGameOpened(clubId, player.playerId, runner.tableId, name);
			}
			return { tableId: runner.tableId, seat, invite };
		} catch (error) {
			this.scheduleClose(runner.tableId, 'The tournament was not needed.');
			throw error;
		}
	}

	/** Seat a person in a tournament that is registering (or in late reg), taking its buy-in from their wallet. */
	async register(player: PlayerRecord, runner: TableRunner): Promise<number> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = runner.tournament;
		if (state === null) throw new HttpError(400, 'That table is not a tournament.');
		const now = this.options.clock.now();
		const lateReg = state.status === 'running' && isLateRegOpen(state, now);
		if (state.status !== 'registering' && !lateReg) {
			throw new HttpError(409, 'That tournament has already started.');
		}
		const playerId = player.playerId;
		const mine = runner.table.seatOf(playerId);
		if (mine !== null) return mine;
		if (lateReg && state.entrants.some((e) => e.player_id === playerId)) {
			throw new HttpError(409, 'You are already entered in this tournament.');
		}
		this.checkSeatedLimit(playerId, runner.tableId);
		const free = runner.table.freeSeats();
		if (!free.length) throw new HttpError(409, 'That tournament is full.');
		const blocks = await this.site.safety.blocksInvolving(playerId);
		if (runner.table.players().some(([, other]) => blocks.has(other.playerId))) {
			throw new HttpError(409, 'You cannot play in that tournament.');
		}
		if (state.buy_in > 0) {
			try {
				await this.payIn(playerId, state.buy_in, 'tourney_entry', runner.tableId);
			} catch (error) {
				if (error instanceof RequestError) throw new HttpError(400, error.message);
				throw error;
			}
		}
		const seat = free[randomInt(free.length)];
		try {
			if (lateReg) {
				state.entrants.push({ player_id: playerId, name: player.handle, bot: null });
				state.total_entries = (state.total_entries ?? state.entrants.length - 1) + 1;
				state.pool += prizeContributionFor(state.buy_in, state.pko === true);
				state.payouts = payoutsFor(state.entrants.length);
				if (state.pko) {
					if (!state.bounties) state.bounties = {};
					if (!state.bounties_won) state.bounties_won = {};
					state.bounties[playerId] = startingBountyFor(state.buy_in, true);
					state.bounties_won[playerId] = 0;
				}
				await runner.seatEntrant(seat, playerId, player.handle, state.start_stack, null);
			} else {
				await runner.sit(seat, playerId, player.handle, state.start_stack);
			}
		} catch (error) {
			if (lateReg) {
				state.entrants.pop();
				state.total_entries = Math.max(1, (state.total_entries ?? 1) - 1);
				state.pool -= prizeContributionFor(state.buy_in, state.pko === true);
				state.payouts = payoutsFor(state.entrants.length);
			}
			if (state.buy_in > 0) await this.refund(playerId, state.buy_in, runner.tableId);
			if (error instanceof TableError) {
				throw new HttpError(409, 'That seat was just taken, or the tournament started; try again.');
			}
			throw error;
		}
		return seat;
	}

	/** Re-enter a running Sit & Go after busting (P16.2, D-1 play chips). */
	async reenterTournament(
		player: PlayerRecord,
		runner: TableRunner
	): Promise<{ tableId: string; seat: number }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = runner.tournament;
		if (state === null) throw new HttpError(400, 'That table is not a tournament.');
		const now = this.options.clock.now();
		if (!isReentryOpen(state, now)) {
			throw new HttpError(409, 'Re-entry is not open for this tournament.');
		}
		if (remaining(state).some((e) => e.player_id === player.playerId)) {
			throw new HttpError(409, 'You are still active in this tournament.');
		}
		const placeIdx = state.places.findIndex((p) => p.player_id === player.playerId);
		if (placeIdx < 0) throw new HttpError(409, 'Only eliminated entrants may re-enter.');
		const used = state.reentries?.[player.playerId] ?? 0;
		const max = state.max_reentries ?? 1;
		if (used >= max) {
			throw new HttpError(409, 'You have used all allowed re-entries for this tournament.');
		}
		const free = runner.table.freeSeats();
		if (!free.length) throw new HttpError(409, 'No open seats are available right now.');
		if (state.buy_in > 0) {
			try {
				await this.payIn(player.playerId, state.buy_in, 'tourney_reentry', runner.tableId);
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
		const seat = free[randomInt(free.length)];
		try {
			await runner.seatEntrant(seat, player.playerId, player.handle, state.start_stack, null);
		} catch (error) {
			state.places.splice(placeIdx, 0, oldPlace);
			state.reentries[player.playerId] = used;
			state.total_entries = Math.max(state.entrants.length, (state.total_entries ?? 1) - 1);
			state.pool -= prizeContributionFor(state.buy_in, state.pko === true);
			if (state.buy_in > 0) await this.refund(player.playerId, state.buy_in, runner.tableId);
			if (error instanceof TableError) throw new HttpError(409, error.message);
			throw error;
		}
		return { tableId: runner.tableId, seat };
	}

	/** Buy one play-chip add-on in a running Sit & Go (P16.2, D-1 play chips). */
	async addonTournament(
		player: PlayerRecord,
		runner: TableRunner
	): Promise<{ chips: number; cost: number }> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const state = runner.tournament;
		if (state === null) throw new HttpError(400, 'That table is not a tournament.');
		const now = this.options.clock.now();
		if (!isAddonOpen(state, now)) {
			throw new HttpError(409, 'Add-ons are not open for this tournament.');
		}
		if (state.addons?.includes(player.playerId)) {
			throw new HttpError(409, 'You have already taken your add-on for this tournament.');
		}
		if (runner.table.seatOf(player.playerId) === null) {
			throw new HttpError(409, 'You must be seated in the tournament to take an add-on.');
		}
		const cost = state.addon_cost ?? state.buy_in;
		const chips = state.addon_chips ?? state.start_stack;
		if (cost > 0) {
			try {
				await this.payIn(player.playerId, cost, 'tourney_addon', runner.tableId);
			} catch (error) {
				if (error instanceof RequestError) throw new HttpError(400, error.message);
				throw error;
			}
		}
		try {
			await runner.addTournamentChips(player.playerId, chips);
		} catch (error) {
			if (cost > 0) await this.refund(player.playerId, cost, runner.tableId);
			if (error instanceof TableError) throw new HttpError(409, error.message);
			throw error;
		}
		if (!state.addons) state.addons = [];
		state.addons.push(player.playerId);
		state.pool += cost;
		return { chips, cost };
	}

	/** Live tournament lobby detail for `GET /api/tournaments/:id` on an SNG (P16.1). */
	sngDetail(runner: TableRunner, playerId: string): TournamentDetailResponse {
		return tournamentDetail(runner, playerId);
	}

	/** Give up a seat in a tournament that has not started; the buy-in goes back. */
	async unregister(playerId: string, runner: TableRunner): Promise<void> {
		const state = runner.tournament;
		if (state === null) throw new HttpError(400, 'That table is not a tournament.');
		if (state.status !== 'registering') {
			throw new HttpError(
				409,
				'That tournament has started; leaving the table forfeits your seat.'
			);
		}
		if (runner.table.seatOf(playerId) === null) return;
		await runner.leave(playerId);
	}

	/** The host starts a tournament early (P11.6). */
	async startTournament(playerId: string, runner: TableRunner): Promise<void> {
		try {
			await runner.startTournamentNow(playerId);
		} catch (error) {
			if (error instanceof TableError) throw new HttpError(409, error.message);
			throw error;
		}
	}

	/** A tournament table the player may see (public, theirs, club member, or with its invite). */
	async tournamentRunner(
		tableId: string,
		playerId: string,
		invite: string | null = null
	): Promise<TableRunner> {
		const runner = await this.lobbyRunner(tableId, playerId, invite);
		if (runner.tournament === null) throw new HttpError(404, GONE);
		return runner;
	}

	/** Active club-scoped cash tables and SNG/MTT tournaments visible to club members (P14.3). */
	listClubGames(
		clubId: string,
		playerId: string,
		blocks: ReadonlySet<string> = new Set()
	): { tables: p.TableSummary[]; tournaments: p.TableSummary[] } {
		const tables: p.TableSummary[] = [];
		const tournaments: p.TableSummary[] = [];
		for (const runner of this.openTables()) {
			if (runner.clubId !== clubId || runner.practice !== null) continue;
			if (runner.tournament !== null) {
				if (runner.tournament.mtt !== undefined) continue;
				if (
					runner.tournament.status === 'registering' ||
					runner.tournament.status === 'running' ||
					runner.isMember(playerId)
				) {
					tournaments.push(tableSummary(runner, playerId, blocks));
				}
			} else {
				tables.push(tableSummary(runner, playerId, blocks));
			}
		}
		tournaments.push(...this.mtts.listForClub(clubId, playerId, blocks));
		return { tables, tournaments };
	}

	/**
	 * Tournaments for the lobby: those still registering and those under way that are
	 * public, and any the viewer is in; registering first, then by people.
	 */
	listTournaments(playerId: string, blocks: ReadonlySet<string> = new Set()): p.TableSummary[] {
		const summaries: p.TableSummary[] = [];
		for (const runner of this.openTables()) {
			const state = runner.tournament;
			if (state === null || state.mtt !== undefined) continue; // an MTT is listed once, below
			if (runner.private && !runner.isMember(playerId)) continue;
			if (
				state.status !== 'registering' &&
				state.status !== 'running' &&
				!runner.isMember(playerId)
			) {
				continue;
			}
			summaries.push(tableSummary(runner, playerId, blocks));
		}
		summaries.push(...this.mtts.list(playerId, blocks));
		const order = (t: p.TableSummary) => (t.tournament?.status === 'registering' ? 0 : 1);
		summaries.sort(
			(a, b) =>
				Number(b.seated) - Number(a.seated) ||
				order(a) - order(b) ||
				b.people - a.people ||
				(a.table_id < b.table_id ? -1 : a.table_id > b.table_id ? 1 : 0)
		);
		return summaries.slice(0, LIST_LIMIT);
	}

	/** Close a finished tournament's table once its results have been up for a while. */
	private closeFinished(runner: TableRunner): void {
		if (this.finishing.has(runner.tableId)) return;
		this.finishing.add(runner.tableId);
		const clock = this.options.clock;
		const finished = runner.tournament?.finished_at ?? clock.now();
		void clock.wait(this.stopSignal, finished + RESULTS_SECONDS).then(() => {
			this.finishing.delete(runner.tableId);
			if (!this.stopping && this.manager.get(runner.tableId) === runner) {
				this.scheduleClose(runner.tableId, TOURNAMENT_CLOSED);
			}
		});
	}

	// Practice (P6.0b)

	/** The guest's practice table, while they still sit at it. */
	practiceRunner(playerId: string): TableRunner | null {
		const tableId = this.practice.get(playerId);
		const runner = tableId === undefined ? null : this.manager.get(tableId);
		if (runner === null || tableId === undefined || this.closing.has(tableId)) return null;
		const seat = runner.table.seatOf(playerId);
		const player = seat === null ? null : runner.table.seats[seat];
		return player === null || player.leaving ? null : runner;
	}

	/**
	 * Seat the guest against bots with practice chips (2, 6, or 9 seats; 20/40/100/200 BB; P6.0b, P15.3),
	 * or return the practice table they already have.
	 */
	startPractice(
		player: PlayerRecord,
		bot: string | null = null,
		options: { seats?: number | null; stackBb?: number | null } = {}
	): Promise<p.PracticeResponse> {
		if (player.suspendedAt) return Promise.reject(new HttpError(403, ACCOUNT_SUSPENDED));
		const askedSeats = options.seats ?? null;
		const askedStackBb = options.stackBb ?? null;
		if (askedSeats !== null && !(PRACTICE_SEAT_COUNTS as readonly number[]).includes(askedSeats)) {
			throw new HttpError(400, `seats must be one of ${PRACTICE_SEAT_COUNTS.join(', ')}`);
		}
		if (
			askedStackBb !== null &&
			!(PRACTICE_STACK_BBS as readonly number[]).includes(askedStackBb)
		) {
			throw new HttpError(400, `stack_bb must be one of ${PRACTICE_STACK_BBS.join(', ')}`);
		}
		const targetSeats = askedSeats ?? 2;
		if (bot !== null && !(Object.hasOwn(this.bots, bot) && this.site.botPlays(bot, targetSeats))) {
			const kinds = Object.keys(this.bots).filter((kind) => this.site.botPlays(kind, targetSeats));
			throw new HttpError(400, `bot must be one of ${pythonList(kinds.sort())} or null`);
		}
		// One start at a time per guest, so two quick clicks make one table.
		const playerId = player.playerId;
		const before = this.practiceStarts.get(playerId) ?? Promise.resolve();
		const mine = before.then(
			() => this.startPracticeNow(player, bot, askedSeats, askedStackBb),
			() => this.startPracticeNow(player, bot, askedSeats, askedStackBb)
		);
		this.practiceStarts.set(playerId, mine);
		const forget = () => {
			if (this.practiceStarts.get(playerId) === mine) this.practiceStarts.delete(playerId);
		};
		mine.then(forget, forget);
		return mine;
	}

	private async startPracticeNow(
		player: PlayerRecord,
		asked: string | null,
		askedSeats: number | null,
		askedStackBb: number | null
	): Promise<p.PracticeResponse> {
		const playerId = player.playerId;
		const existing = this.practiceRunner(playerId);
		const [smallBlind, bigBlind] = PRACTICE_BLINDS;
		const requestedStack =
			askedStackBb !== null ? askedStackBb * bigBlind : this.site.practiceStack;

		const formatChanged =
			existing !== null &&
			((askedSeats !== null && existing.table.config.seatCount !== askedSeats) ||
				(askedStackBb !== null && existing.table.config.maxBuyIn !== requestedStack));

		if (existing !== null && !formatChanged) {
			let waiting: string | null = existing.pendingBot;
			if (asked !== null) {
				if (!this.site.botPlays(asked, existing.table.config.seatCount)) {
					const kinds = Object.keys(this.bots).filter((k) =>
						this.site.botPlays(k, existing.table.config.seatCount)
					);
					throw new HttpError(400, `bot must be one of ${pythonList(kinds.sort())} or null`);
				}
				try {
					waiting = await existing.switchBot(asked);
				} catch (error) {
					// The table closed, or lost its bot, while the request waited: nothing changed.
					if (!(error instanceof TableError)) throw error;
				}
			}
			const bots = existing.table.players().flatMap(([, other]) => other.bot ?? []);
			const response: p.PracticeResponse = {
				table_id: existing.tableId,
				seat: existing.table.seatOf(playerId) as number,
				created: false,
				bot: bots[0] ?? PRACTICE_BOT,
				stack: existing.table.config.maxBuyIn
			};
			if (waiting !== null) response.next_bot = waiting;
			return response;
		}
		if (existing !== null && formatChanged) {
			await this.close(existing.tableId, 'Switching practice table format.');
			this.practice.delete(playerId);
		}
		const seatCount = askedSeats ?? 2;
		const bot =
			asked ??
			(Object.hasOwn(this.bots, PRACTICE_BOT) && this.site.botPlays(PRACTICE_BOT, seatCount)
				? PRACTICE_BOT
				: (Object.keys(this.bots).find((k) => this.site.botPlays(k, seatCount)) ??
					Object.keys(this.bots)[0]));
		this.makeRoom(true);
		const stack = requestedStack;
		const config = tableConfig({
			seatCount,
			smallBlind,
			bigBlind,
			minBuyIn: stack,
			maxBuyIn: stack
		});
		const countSuffix = seatCount > 2 ? ` (${seatCount}-seat)` : '';
		const runner = this.manager.create(config, {
			name: `Practice vs ${BOT_LABELS[bot] ?? bot}${countSuffix}`,
			lobby: { fill: null, private: true, invite: null, practice: playerId }
		});
		try {
			for (let s = 1; s < seatCount; s++) await runner.seatBot(s, bot);
			await runner.sit(0, playerId, player.handle, stack);
		} catch (error) {
			this.scheduleClose(runner.tableId, 'The table could not be set up.');
			throw error;
		}
		this.practice.set(playerId, runner.tableId);
		return { table_id: runner.tableId, seat: 0, created: true, bot, stack };
	}

	/** The loaded RiverMind Hard champion policy, if this server loaded one (P8.6, P10.6). */
	hardPolicy(): ChampionPolicy | null {
		const bot = this.bots[HARD];
		return bot instanceof ChampionPolicy ? bot : null;
	}

	/**
	 * Live practice-only strategy coaching (P10.6, P15.3). Strictly refused on any wallet
	 * or multi-human table (D-2). Uses only the viewer's `SeatView`, never opponent
	 * hole cards or the remaining deck. Runs live HU river search when Hard searches and
	 * optional exact postflop `feltprep-engine` solving when loaded.
	 */
	async coachPractice(
		playerId: string,
		tableId: string,
		actionIndex: number | null,
		options: { solve?: boolean; solver?: NativeCoachSolver | null } = {}
	): Promise<DeepCoachAdvice> {
		const runner = await this.lobbyRunner(tableId, playerId);
		if (runner.practice !== playerId) {
			throw new HttpError(403, 'Coach mode is available at practice tables only.');
		}
		const seat = runner.table.seatOf(playerId);
		const hand = runner.table.hand;
		if (seat === null || hand === null) {
			throw new HttpError(409, 'Wait for a hand to be dealt before asking the coach.');
		}
		const hard = this.hardPolicy();
		if (actionIndex !== null) {
			const spot = decisionBeforeAction(hand, seat, actionIndex);
			if (spot === null) {
				throw new HttpError(400, 'That action is not one of your decisions in this hand.');
			}
			return analyzeDecisionDeep(spot.view, hard, {
				actionIndex,
				chosen: {
					action: spot.chosen.kind,
					amount: spot.chosen.kind === 'bet' || spot.chosen.kind === 'raise' ? spot.chosen.to : null
				},
				solve: options.solve !== false,
				liveSearch: true,
				solver: options.solver
			});
		}
		if (!runner.table.handInProgress || hand.toAct !== seat) {
			throw new HttpError(409, 'Wait for your turn to ask for a hint.');
		}
		return analyzeDecisionDeep(seatView(hand, seat), hard, {
			solve: options.solve !== false,
			liveSearch: true,
			solver: options.solver
		});
	}

	/**
	 * Start a set-up practice hand from a finished 2..9-seat decision ("Play it again
	 * from here", P8.6, P15.3) or any of the 10 focused strategy drills (P10.6, P15.3).
	 * Never touches the wallet, and always deals opponent cards and undealt board cards afresh.
	 */
	async startPracticeSetup(
		player: PlayerRecord,
		request: {
			kind: 'replay' | 'drill';
			bot: string | null;
			hand_id: string | null;
			action_index: number | null;
			drill: string | null;
			seats?: number | null;
			stack_bb?: number | null;
		}
	): Promise<p.PracticeResponse> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const askedSeats = request.seats ?? null;
		const askedStackBb = request.stack_bb ?? null;
		if (askedSeats !== null && !(PRACTICE_SEAT_COUNTS as readonly number[]).includes(askedSeats)) {
			throw new HttpError(400, `seats must be one of ${PRACTICE_SEAT_COUNTS.join(', ')}`);
		}
		if (
			askedStackBb !== null &&
			!(PRACTICE_STACK_BBS as readonly number[]).includes(askedStackBb)
		) {
			throw new HttpError(400, `stack_bb must be one of ${PRACTICE_STACK_BBS.join(', ')}`);
		}

		let spec: MultiSetupHandSpec;
		const dealer = this.options.dealer();
		if (request.kind === 'replay') {
			if (!request.hand_id || request.action_index === null || request.action_index === undefined) {
				throw new HttpError(400, 'hand_id and action_index are required to replay a decision.');
			}
			const played = await this.site.hands.get(request.hand_id);
			const viewerSeat = played === null ? null : seatOf(played, player.playerId);
			if (played === null || viewerSeat === null) {
				throw new HttpError(404, 'No hand of yours has that number.');
			}
			try {
				spec = buildMultiReplaySetup(
					played.handId,
					played.record,
					viewerSeat,
					request.action_index,
					dealer
				);
			} catch (error) {
				throw new HttpError(400, error instanceof Error ? error.message : String(error));
			}
		} else {
			if (!request.drill || !isDrillId(request.drill)) {
				throw new HttpError(400, 'A valid drill id is required for a drill practice hand.');
			}
			const drillSeats = resolveDrillSeats(request.drill, askedSeats);
			spec = buildMultiDrillSetup(request.drill, dealer, {
				seats: drillSeats,
				stackBb: askedStackBb
			});
		}

		const seatCount = spec.startingStacks.length;
		const defaultBot =
			Object.hasOwn(this.bots, HARD) && this.site.botPlays(HARD, seatCount)
				? HARD
				: Object.hasOwn(this.bots, PRACTICE_BOT) && this.site.botPlays(PRACTICE_BOT, seatCount)
					? PRACTICE_BOT
					: (Object.keys(this.bots).find((k) => this.site.botPlays(k, seatCount)) ??
						Object.keys(this.bots)[0]);
		const bot = request.bot ?? defaultBot;
		if (!Object.hasOwn(this.bots, bot) || !this.site.botPlays(bot, seatCount)) {
			const kinds = Object.keys(this.bots).filter((kind) => this.site.botPlays(kind, seatCount));
			throw new HttpError(400, `bot must be one of ${pythonList(kinds.sort())} or null`);
		}

		const playerId = player.playerId;
		const before = this.practiceStarts.get(playerId) ?? Promise.resolve();
		const mine = before.then(
			() => this.startPracticeSetupNow(player, bot, spec),
			() => this.startPracticeSetupNow(player, bot, spec)
		);
		this.practiceStarts.set(playerId, mine);
		const forget = () => {
			if (this.practiceStarts.get(playerId) === mine) this.practiceStarts.delete(playerId);
		};
		mine.then(forget, forget);
		return mine;
	}

	private async startPracticeSetupNow(
		player: PlayerRecord,
		bot: string,
		spec: MultiSetupHandSpec
	): Promise<p.PracticeResponse> {
		const playerId = player.playerId;
		const existing = this.practiceRunner(playerId);
		if (existing !== null) {
			await this.close(existing.tableId, 'Starting a set-up practice hand.');
			this.practice.delete(playerId);
		}
		this.makeRoom(true);
		const { smallBlind, bigBlind, ante } = spec.config;
		const seatCount = spec.startingStacks.length;
		const minStack = Math.min(...spec.startingStacks);
		const maxStack = Math.max(...spec.startingStacks, 100 * bigBlind);
		const config = tableConfig({
			seatCount,
			smallBlind,
			bigBlind,
			ante,
			minBuyIn: Math.max(1, Math.min(minStack, 40 * bigBlind)),
			maxBuyIn: maxStack
		});
		const title =
			spec.setup.kind === 'drill'
				? `Practice · ${spec.setup.label}`
				: `Practice · Set-up vs ${BOT_LABELS[bot] ?? bot}`;
		const runner = this.manager.create(config, {
			name: title,
			lobby: {
				fill: null,
				private: true,
				invite: null,
				practice: playerId,
				setup: spec.setup
			}
		});
		runner.queueSetup(spec);
		try {
			for (let s = 1; s < seatCount; s++) {
				await runner.seatBot(s, bot, spec.startingStacks[s]);
			}
			await runner.sit(0, playerId, player.handle, spec.startingStacks[0]);
		} catch (error) {
			this.scheduleClose(runner.tableId, 'The set-up table could not be started.');
			throw error;
		}
		this.practice.set(playerId, runner.tableId);
		return {
			table_id: runner.tableId,
			seat: 0,
			created: true,
			bot,
			stack: maxStack,
			setup: spec.setup
		};
	}

	// The lobby (P4.3)

	openTables(): TableRunner[] {
		return [...this.manager.tables.values()].filter((r) => !this.closing.has(r.tableId));
	}

	/** Whether `playerId` may follow a private table as an entrant or spectator of its tournament. */
	private async canWatchTournament(
		runner: TableRunner,
		playerId: string,
		invite: string | null = null
	): Promise<boolean> {
		if (runner.tournament === null) return false;
		if (runner.tournament.mtt !== undefined) {
			return this.mtts.canWatchTable(runner, playerId, invite);
		}
		return runner.tournament.entrants.some((e) => e.player_id === playerId);
	}

	/** Whether `playerId` may access a club-scoped private table without an invite code (P14.3). */
	private async canAccessClub(runner: TableRunner, playerId: string): Promise<boolean> {
		return runner.clubId !== null ? this.site.clubs.isMember(runner.clubId, playerId) : false;
	}

	/** A table the player may see: public, one they are at, club member, or private with its invite code. */
	async lobbyRunner(
		tableId: string,
		playerId: string,
		invite: string | null = null
	): Promise<TableRunner> {
		const runner = this.manager.get(tableId);
		if (runner === null || this.closing.has(tableId)) throw new HttpError(404, GONE);
		if (
			runner.private &&
			!runner.isMember(playerId) &&
			!inviteMatches(runner, invite) &&
			!this.friendInviteFits(invite, runner.tableId, playerId) &&
			!(await this.canWatchTournament(runner, playerId, invite)) &&
			!(await this.canAccessClub(runner, playerId))
		) {
			throw new HttpError(404, GONE);
		}
		this.used(runner);
		return runner;
	}

	/** A table the player may take a seat or wait at: not a practice table, which seats only its guest. */
	async seatingRunner(
		tableId: string,
		playerId: string,
		invite: string | null = null
	): Promise<TableRunner> {
		const runner = await this.lobbyRunner(tableId, playerId, invite);
		if (runner.practice !== null) throw new HttpError(400, PRACTICE_REFUSED);
		if (runner.tournament !== null) throw new HttpError(400, TOURNAMENT_SEATING);
		return runner;
	}

	listTables(
		playerId: string,
		seats: number | null,
		bigBlind: number | null,
		openOnly: boolean,
		blocks: ReadonlySet<string> = new Set(),
		filters: { maxBuyInBb?: number | null; ante?: boolean | null } = {}
	): p.TableSummary[] {
		const summaries: p.TableSummary[] = [];
		const maxBuyInBb = filters.maxBuyInBb ?? null;
		const anteFilter = filters.ante ?? null;
		for (const runner of this.openTables()) {
			if (runner.practice !== null || (runner.private && !runner.isMember(playerId))) continue;
			if (runner.tournament !== null) continue; // listed by listTournaments (P11.6)
			const config = runner.table.config;
			if (seats !== null && config.seatCount !== seats) continue;
			if (bigBlind !== null && config.bigBlind !== bigBlind) continue;
			if (maxBuyInBb !== null && Math.round(config.maxBuyIn / config.bigBlind) !== maxBuyInBb) {
				continue;
			}
			if (anteFilter === true && config.ante <= 0) continue;
			if (anteFilter === false && config.ante > 0) continue;
			const summary = tableSummary(runner, playerId, blocks);
			if (openOnly && !(summary.free_seats || summary.bot_seats)) continue;
			summaries.push(summary);
		}
		const full = (t: p.TableSummary) => (t.free_seats + t.bot_seats === 0 ? 1 : 0);
		summaries.sort(
			(a, b) =>
				b.people - a.people ||
				full(a) - full(b) ||
				a.big_blind - b.big_blind ||
				a.seat_count - b.seat_count ||
				(a.table_id < b.table_id ? -1 : a.table_id > b.table_id ? 1 : 0)
		);
		return summaries.slice(0, LIST_LIMIT);
	}

	findInvite(code: string): TableRunner | null {
		return this.openTables().find((r) => r.private && inviteMatches(r, code)) ?? null;
	}

	/**
	 * Where a person is, for their friends (P11.4, P14.2): at a wallet table, with its name
	 * and id unless it is private; on the site, with a socket open; or away.
	 */
	presence(playerId: string): {
		presence: p.Presence;
		tableName: string | null;
		tableId: string | null;
	} {
		for (const runner of this.openTables()) {
			if (runner.practice !== null) continue;
			for (const [, player] of runner.table.players()) {
				if (player.playerId === playerId) {
					return {
						presence: 'playing',
						tableName: runner.private ? null : runner.name,
						tableId: runner.private ? null : runner.tableId
					};
				}
			}
		}
		for (const connection of this.connections) {
			if (connection.playerId === playerId) {
				return { presence: 'online', tableName: null, tableId: null };
			}
		}
		return { presence: 'offline', tableName: null, tableId: null };
	}

	/**
	 * Invite a friend to a table `fromId` is at (P11.4). The caller checks that they are
	 * friends and that neither blocks the other. Returns the invite's code; a second invite
	 * to the same friend and table replaces the first.
	 */
	inviteFriend(
		fromId: string,
		fromName: string,
		toId: string,
		tableId: string,
		now: number
	): string {
		const runner = this.manager.get(tableId);
		if (runner === null || this.closing.has(tableId) || !runner.isMember(fromId)) {
			throw new HttpError(404, 'You are not at that table.');
		}
		if (runner.practice !== null) throw new HttpError(400, 'A practice table is yours alone.');
		this.expireFriendInvites(now);
		let waiting = 0;
		for (const [code, invite] of this.friendInvites) {
			if (invite.toId !== toId) continue;
			if (invite.fromId === fromId && invite.tableId === tableId) this.friendInvites.delete(code);
			else waiting += 1;
		}
		if (waiting >= MAX_FRIEND_INVITES) {
			throw new HttpError(429, 'They have too many invites waiting. Try again later.');
		}
		const code = `f${randomBytes(12).toString('base64url')}`;
		this.friendInvites.set(code, { fromId, fromName, toId, tableId, at: now });
		return code;
	}

	/** The invites waiting for a player (P11.4), newest first, with their tables as they stand. */
	friendInvitesFor(
		playerId: string,
		now: number,
		blocks: ReadonlySet<string>,
		muted: ReadonlySet<string> = new Set()
	): p.FriendInvite[] {
		this.expireFriendInvites(now);
		const found: p.FriendInvite[] = [];
		for (const [code, invite] of this.friendInvites) {
			if (invite.toId !== playerId || blocks.has(invite.fromId) || muted.has(invite.fromId))
				continue;
			const runner = this.manager.get(invite.tableId);
			if (runner === null || this.closing.has(invite.tableId)) continue;
			found.push({
				code,
				from: invite.fromName,
				table: tableSummary(runner, playerId, blocks),
				at: invite.at,
				expires_at: invite.at + FRIEND_INVITE_SECONDS
			});
		}
		return found.sort((a, b) => b.at - a.at);
	}

	/** The table a friend's invite `code` brings `playerId` to, or null (P11.4). */
	friendInviteRunner(code: string, playerId: string, now: number): TableRunner | null {
		this.expireFriendInvites(now);
		const invite = this.friendInvites.get(code);
		if (!invite || invite.toId !== playerId || this.closing.has(invite.tableId)) return null;
		return this.manager.get(invite.tableId);
	}

	/** Forget an invite for the player it was sent to; false when there was none. */
	dismissFriendInvite(code: string, playerId: string): boolean {
		const invite = this.friendInvites.get(code);
		if (!invite || invite.toId !== playerId) return false;
		this.friendInvites.delete(code);
		return true;
	}

	/** Forget every invite between two people, as a block or an unfriend does (P11.4). */
	dropFriendInvites(a: string, b: string): void {
		for (const [code, invite] of this.friendInvites) {
			if (
				(invite.fromId === a && invite.toId === b) ||
				(invite.fromId === b && invite.toId === a)
			) {
				this.friendInvites.delete(code);
			}
		}
	}

	private friendInviteFits(code: string | null, tableId: string, playerId: string): boolean {
		if (code === null) return false;
		const invite = this.friendInvites.get(code);
		return !!invite && invite.toId === playerId && invite.tableId === tableId;
	}

	private expireFriendInvites(now: number): void {
		for (const [code, invite] of this.friendInvites) {
			if (now - invite.at >= FRIEND_INVITE_SECONDS) this.friendInvites.delete(code);
		}
	}

	/** Hold a seat and, unless `holdOnly`, buy in and sit in it if it is free now. */
	async takeSeat(
		player: PlayerRecord,
		runner: TableRunner,
		seat: number | null,
		buyIn: number | null,
		holdOnly: boolean
	): Promise<p.SeatResponse> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const tableId = runner.tableId;
		const playerId = player.playerId;
		this.checkSeatedLimit(playerId, tableId);
		const blocks = await this.site.safety.blocksInvolving(playerId);
		if (
			runner.table.players().some(([, other]) => blocks.has(other.playerId)) ||
			[...runner.table.reservations.values()].some(
				(hold) => hold.playerId !== playerId && blocks.has(hold.playerId)
			)
		) {
			throw new HttpError(409, 'You cannot sit at that table.');
		}
		const minRequired = this.minimumBuyInFor(playerId, runner);
		const amount = holdOnly
			? null
			: await this.buyInFor(playerId, runner.table.config, buyIn, minRequired);
		let held: { seat: number; ready: boolean };
		try {
			held = await runner.reserve(playerId, player.handle, seat);
		} catch (error) {
			throw seatingError(error);
		}
		if (amount === null || !held.ready) {
			return {
				table_id: tableId,
				seat: held.seat,
				seated: false,
				hold: yourHold(runner.table, playerId)
			};
		}
		try {
			await this.payIn(playerId, amount, 'buy_in', tableId);
		} catch (error) {
			if (error instanceof RequestError) throw new HttpError(400, error.message);
			throw error;
		}
		try {
			await runner.sit(held.seat, playerId, player.handle, amount);
		} catch (error) {
			await this.refund(playerId, amount, tableId);
			throw seatingError(error);
		}
		return { table_id: tableId, seat: held.seat, seated: true, hold: null };
	}

	/** A seat at the busiest matching public table, or a new table with bots. */
	async quickSeat(
		player: PlayerRecord,
		request: Required<p.QuickSeatRequest>
	): Promise<p.SeatResponse> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const playerId = player.playerId;
		const balance = await this.site.wallet.balance(playerId);
		const blocks = await this.site.safety.blocksInvolving(playerId);
		const candidates: { key: [number, number, number]; runner: TableRunner }[] = [];
		for (const runner of this.openTables()) {
			const table = runner.table;
			const config = table.config;
			if (runner.practice !== null || (runner.private && !runner.isMember(playerId))) continue;
			if (runner.tournament !== null) continue;
			if (request.seats !== null && config.seatCount !== request.seats) continue;
			if (request.big_blind !== null && config.bigBlind !== request.big_blind) continue;
			const seat = table.seatOf(playerId);
			if (seat !== null) return { table_id: runner.tableId, seat, seated: true, hold: null };
			const mine = table.reservationOf(playerId) !== null;
			if (!mine && !(table.freeSeats().length || table.botSeats().length)) continue;
			if (table.players().some(([, other]) => blocks.has(other.playerId))) continue;
			const buyIn = request.buy_in;
			const minRequired = this.minimumBuyInFor(playerId, runner);
			if (buyIn !== null && !(minRequired <= buyIn && buyIn <= config.maxBuyIn)) continue;
			if ((buyIn || minRequired) > balance) continue;
			const now = table.freeSeats().length > 0 || table.botSeats().some((s) => !table.inHand(s));
			candidates.push({ key: [Number(mine), table.people(), Number(now)], runner });
		}
		// Most wanted first; equal tables keep the order they were made in.
		candidates.sort((a, b) => b.key[0] - a.key[0] || b.key[1] - a.key[1] || b.key[2] - a.key[2]);
		for (const { runner } of candidates) {
			try {
				return await this.takeSeat(player, runner, null, request.buy_in, false);
			} catch (error) {
				if (
					!(error instanceof HttpError) ||
					error.status !== 409 ||
					error.message === MAX_SEATED_MESSAGE
				) {
					throw error;
				}
			}
		}
		let bigBlind = request.big_blind;
		if (bigBlind === null) {
			// The usual stakes if the wallet covers them, else the largest it does.
			const affordable = STAKES.map(([, big]) => big).filter(
				(big) =>
					tableConfig({ seatCount: 2, smallBlind: big / 2, bigBlind: big }).minBuyIn <= balance
			);
			bigBlind = affordable.includes(DEFAULT_BIG_BLIND)
				? DEFAULT_BIG_BLIND
				: affordable.length
					? Math.max(...affordable)
					: STAKES[0][1];
		}
		const made = await this.createTable(player, {
			seats: request.seats ?? 6,
			bots: 'heuristic',
			big_blind: bigBlind,
			buy_in: request.buy_in,
			private: false
		});
		return { table_id: made.tableId, seat: made.seat, seated: true, hold: null };
	}

	async joinWaitlist(player: PlayerRecord, runner: TableRunner): Promise<number> {
		if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
		const blocks = await this.site.safety.blocksInvolving(player.playerId);
		if (runner.table.players().some(([, other]) => blocks.has(other.playerId))) {
			throw new HttpError(409, 'You cannot sit at that table.');
		}
		const balance = await this.site.wallet.balance(player.playerId);
		const minimum = this.minimumBuyInFor(player.playerId, runner);
		if (balance < minimum) {
			throw new HttpError(
				400,
				minimum > runner.table.config.minBuyIn
					? `You recently cashed out of this table; returning within 30 minutes requires at least ${commas(minimum)} chips (you have ${commas(balance)}).`
					: `You have ${commas(balance)} chips; this table needs at least ${commas(minimum)}.`
			);
		}
		try {
			return await runner.joinWaitlist(player.playerId, player.handle);
		} catch (error) {
			throw seatingError(error);
		}
	}

	/** Check who sat down, and close a table once no person is seated or has a seat held. */
	private async watchTable(runner: TableRunner, events: readonly TableEvent[]): Promise<void> {
		await this.checkAddresses(runner, events);
		// A departing seat's chips are saved and paid before listeners hear of it, so a
		// deleted guest who has now left their last table can go (P5D.11).
		if (this.deleting.size && events.some((e) => e.kind === 'left')) this.eraseFreed();
		for (const event of events) if (event.kind === 'turn') this.watchTurn(runner, event);
		// Notify a waitlisted player when a free seat is offered to them (P16.2).
		if (events.some((e) => e.kind === 'waitlist')) {
			for (const event of events) {
				if (event.kind !== 'reserved') continue;
				const seat = typeof event.data.seat === 'number' ? event.data.seat : -1;
				const hold = runner.table.reservations.get(seat);
				if (hold && hold.until !== null) {
					void this.site.push.notify(
						hold.playerId,
						waitlistSeatReadyNotice(runner.tableId, runner.name)
					);
				}
			}
		}
		if (runner.tournament?.mtt !== undefined) {
			// Its coordinator places, balances and closes its tables (P11.6).
			this.mtts.changed(runner);
			return;
		}
		if (runner.tournament?.status === 'finished') {
			this.site.invalidateTournamentBoard();
			this.closeFinished(runner);
			return;
		}
		if (
			events.some((e) => e.kind === 'left' || e.kind === 'reservation_ended') &&
			!runner.hasPeople()
		) {
			this.scheduleClose(runner.tableId, 'Everyone has left the table.');
		}
	}

	/**
	 * The open tables as the owner's listing shows them (P6A.18, `moderation tables`):
	 * who sits where, people and bots, who follows each, when a person last asked for its
	 * voice, and when a person last used it. Oldest use first.
	 */
	ownerList(): OwnerTable[] {
		const list: OwnerTable[] = [];
		for (const [tableId, runner] of this.manager.tables) {
			if (this.closing.has(tableId)) continue;
			const table = runner.table;
			const prefix = `${tableId}\n`;
			let followers = 0;
			for (const key of this.watchers.keys()) if (key.startsWith(prefix)) followers++;
			list.push({
				table_id: tableId,
				name: runner.name,
				kind: runner.practice !== null ? 'practice' : runner.private ? 'private' : 'public',
				seats: table.config.seatCount,
				hand: table.hand === null ? null : table.handNo,
				people: table
					.players()
					.filter(([, player]) => player.bot === null)
					.map(([seat, player]) => ({
						seat,
						player_id: player.playerId,
						name: player.name,
						chips: table.stackOf(seat),
						connected: player.connected,
						sitting_out: player.sittingOut
					})),
				bots: table
					.players()
					.filter(([, player]) => player.bot !== null)
					.map(([seat, player]) => ({ seat, name: player.name, kind: player.bot as string })),
				followers,
				voice_at: runner.voiceAt,
				human_at: runner.humanAt,
				active_at: runner.lastActive
			});
		}
		return list.sort((a, b) => a.human_at - b.human_at);
	}

	/**
	 * Close a table now, as eviction does: its people are told why, and anyone
	 * still seated gets their chips back, with what they had put into a hand that
	 * was under way. Resolves once it has closed.
	 */
	async close(tableId: string, message: string): Promise<void> {
		if (this.manager.get(tableId) === null) return;
		this.scheduleClose(tableId, message);
		await this.closing.get(tableId);
	}

	private scheduleClose(tableId: string, message: string): void {
		if (this.closing.has(tableId)) return;
		const closing = this.closeTable(tableId, message)
			.catch((error: unknown) => this.log.error(`Could not close table ${tableId}`, error))
			.finally(() => {
				if (this.closing.get(tableId) === closing) this.closing.delete(tableId);
			});
		this.closing.set(tableId, closing);
	}

	private async closeTable(tableId: string, message: string): Promise<void> {
		// Let whoever scheduled the close finish its own change first.
		await Promise.resolve();
		const runner = this.manager.get(tableId);
		await this.manager.close(tableId);
		void this.voice?.closed(tableId);
		// Anyone still seated (an idle table is evicted) gets their chips back, and so does
		// anyone who left while the database was away, whose chips a failed save kept.
		const saver = this.savers.get(tableId);
		this.savers.delete(tableId);
		const leftover =
			saver === undefined || runner === null
				? { finished: [], credits: [], results: [] }
				: saver.leftover(runner);
		const credits = [...leftover.credits, ...(runner === null ? [] : seatedChips(runner))];
		if (this.store !== null) {
			await this.closeStored(tableId, credits, leftover.finished, leftover.results);
		} else {
			if (runner !== null) {
				for (const result of runner.takeTournamentResults()) {
					this.site.tournaments.add(result);
					this.site.invalidateTournamentBoard();
				}
				credits.push(...runner.takeTournamentCredits());
			}
			for (const credit of credits) {
				const kind = credit.kind === 'refund' ? 'cash_out' : credit.kind;
				await this.site.wallet.credit(credit.playerId, credit.amount, kind, tableId);
			}
		}
		for (const connection of [...this.connections]) {
			if (connection.tables.delete(tableId)) {
				connection.send({ type: 'table_closed', table_id: tableId, message });
			}
		}
		const prefix = `${tableId}\n`;
		for (const key of [...this.watchers.keys()]) {
			if (key.startsWith(prefix)) this.watchers.delete(key);
		}
		for (const key of [...this.ratHole.keys()]) {
			if (key.startsWith(prefix)) this.ratHole.delete(key);
		}
		if (runner !== null && runner.practice !== null) {
			if (this.practice.get(runner.practice) === tableId) this.practice.delete(runner.practice);
		}
		this.signalled = new Set([...this.signalled].filter((key) => !key.startsWith(prefix)));
		// Closing paid everyone back, a deleted guest included.
		if (this.deleting.size) this.eraseFreed();
	}

	/**
	 * Mark a table closed in the database, paying `credits` and storing `finished` with
	 * it. While the database is away the close is tried again, waiting longer each time
	 * up to a minute, so chips owed are paid once it is back (P6A.6). If the server stops
	 * first, nothing was written: the next start restores the table from its last save,
	 * whose seats still hold those chips.
	 */
	private async closeStored(
		tableId: string,
		credits: Credit[],
		finished: FinishedHand[],
		results: TournamentResult[] = []
	): Promise<void> {
		for (let attempt = 0; ; attempt++) {
			try {
				await this.store!.close(tableId, credits, finished, results);
				return;
			} catch (error) {
				this.log.error(`Could not mark table ${tableId} closed in the database`, error);
			}
			if (!this.stopping) {
				await Promise.race([this.options.sleep(Math.min(60, 2 ** attempt)), this.stopped]);
			}
			if (this.stopping) {
				this.log.error(
					`Table ${tableId} stays open in the database; the next start restores it from its last save`
				);
				return;
			}
		}
	}

	// Sockets

	/** A socket for `player`, greeted with a welcome message. Suspended accounts are refused (P12.3). */
	connect(transport: Transport, player: PlayerRecord): Connection {
		const connection = new Connection(transport, player.playerId, player.handle, this.log);
		if (player.suspendedAt) {
			transport.send(
				JSON.stringify({
					type: 'error',
					code: 'unauthorized',
					message: ACCOUNT_SUSPENDED,
					table_id: null
				}),
				() => {}
			);
			connection.closed = true;
			transport.close(1008);
			return connection;
		}
		this.connections.add(connection);
		connection.send({
			type: 'welcome',
			protocol: PROTOCOL_VERSION,
			player_id: player.playerId,
			name: player.handle
		});
		return connection;
	}

	private runner(tableId: string): TableRunner {
		const runner = this.manager.get(tableId);
		if (runner === null || this.closing.has(tableId)) {
			throw new RequestError('unknown_table', GONE);
		}
		return runner;
	}

	private tableMessage(
		runner: TableRunner,
		playerId: string,
		events: readonly TableEvent[] = []
	): p.TableMessage {
		const minBuyIn = this.minimumBuyInFor(playerId, runner);
		return {
			type: 'table',
			table_id: runner.tableId,
			view: tableView(runner, playerId, minBuyIn),
			events: tableEvents(events)
		};
	}

	async join(connection: Connection, tableId: string): Promise<void> {
		const runner = this.runner(tableId);
		const playerId = connection.playerId;
		if (
			runner.private &&
			!connection.tables.has(tableId) &&
			!runner.isMember(playerId) &&
			!(await this.canWatchTournament(runner, playerId)) &&
			!(await this.canAccessClub(runner, playerId))
		) {
			// Only its people may follow a private table; to others it does not exist.
			throw new RequestError('unknown_table', GONE);
		}
		if (!connection.tables.has(tableId) && connection.tables.size >= MAX_SUBSCRIPTIONS) {
			throw new RequestError('bad_request', `follow at most ${MAX_SUBSCRIPTIONS} tables`);
		}
		this.used(runner);
		// Someone seated is connected before their first view, not after it: the view then
		// shows their own seat as it is, where it read "Away" until a second message came,
		// and their hand log is not told that they "reconnected". The others at the table
		// hear it as before.
		if (runner.table.seatOf(playerId) !== null) {
			// Their seat can go while this waits its turn (another tab leaving): they then
			// follow the table as anyone may.
			await runner.setConnected(playerId, true).catch((error: unknown) => {
				if (!(error instanceof TableError)) throw error;
			});
		}
		await runner.lock.run(() => {
			if (!connection.tables.has(tableId)) {
				const listener: Listener = (r, events) =>
					connection.send(this.tableMessage(r, playerId, events));
				runner.listeners.push(listener);
				connection.tables.set(tableId, listener);
				const key = `${tableId}\n${playerId}`;
				this.watchers.set(key, (this.watchers.get(key) ?? 0) + 1);
			}
			connection.send(this.tableMessage(runner, playerId));
		});
	}

	async unfollow(connection: Connection, tableId: string): Promise<void> {
		const listener = connection.tables.get(tableId);
		if (listener === undefined) return;
		connection.tables.delete(tableId);
		const runner = this.manager.get(tableId);
		if (runner !== null) {
			const at = runner.listeners.indexOf(listener);
			if (at !== -1) runner.listeners.splice(at, 1);
		}
		const key = `${tableId}\n${connection.playerId}`;
		const count = (this.watchers.get(key) ?? 0) - 1;
		if (count > 0) {
			this.watchers.set(key, count);
			return;
		}
		this.watchers.delete(key);
		if (
			runner !== null &&
			!this.closing.has(tableId) &&
			runner.table.seatOf(connection.playerId) !== null
		) {
			try {
				await runner.setConnected(connection.playerId, false);
			} catch (error) {
				if (!(error instanceof TableError)) throw error;
			}
		}
	}

	/** Act on one message from a socket. Rejects with `TableError` or `RequestError` on a refusal. */
	async handle(connection: Connection, message: ClientMessage): Promise<void> {
		const playerId = connection.playerId;
		const tableId = message.table_id;
		if (message.type !== 'leave_table' && message.type !== 'visibility') {
			const current = await this.site.player(playerId);
			if (current?.suspendedAt) throw new RequestError('unauthorized', ACCOUNT_SUSPENDED);
		}
		if (message.type === 'join_table') {
			await this.join(connection, tableId);
			return;
		}
		if (message.type === 'visibility') {
			connection.hidden = !message.visible;
			return;
		}
		const runner = this.runner(tableId);
		if (!connection.tables.has(tableId)) {
			throw new RequestError('not_subscribed', 'join the table first');
		}
		this.used(runner);
		switch (message.type) {
			case 'refresh':
				await runner.lock.run(() => connection.send(this.tableMessage(runner, playerId)));
				break;
			case 'leave_table':
				if (runner.table.seatOf(playerId) !== null) await runner.leave(playerId);
				// A seat held for someone who walked away goes to the next player.
				if (runner.table.reservationOf(playerId) !== null) {
					await runner.cancelReservation(playerId);
				}
				await this.unfollow(connection, tableId);
				connection.send({ type: 'left_table', table_id: tableId });
				break;
			case 'sit': {
				if (runner.practice !== null) throw new RequestError('bad_request', PRACTICE_REFUSED);
				if (runner.tournament !== null) throw new RequestError('bad_request', TOURNAMENT_SEATING);
				if (this.seatedTableCount(playerId, tableId) >= MAX_SEATED_TABLES) {
					throw new RequestError('bad_request', MAX_SEATED_MESSAGE);
				}
				const blocks = await this.site.safety.blocksInvolving(playerId);
				if (runner.table.players().some(([, other]) => blocks.has(other.playerId))) {
					throw new RequestError('bad_request', 'You cannot sit at that table.');
				}
				const minRequired = this.minimumBuyInFor(playerId, runner);
				if (message.buy_in < minRequired) {
					throw new RequestError(
						'bad_buy_in',
						minRequired > runner.table.config.minBuyIn
							? `Returning to this public table within 30 minutes requires buying in for at least ${commas(minRequired)} chips.`
							: `the stack after buying in must be ${runner.table.config.minBuyIn} to ${runner.table.config.maxBuyIn} chips`
					);
				}
				await this.payIn(playerId, message.buy_in, 'buy_in', tableId);
				try {
					await runner.sit(message.seat, playerId, connection.name, message.buy_in);
				} catch (error) {
					await this.refund(playerId, message.buy_in, tableId);
					throw error;
				}
				break;
			}
			case 'react':
				this.react(connection, runner, message.reaction);
				break;
			case 'show_cards':
				await runner.showCards(playerId);
				break;
			case 'muck_cards':
				await runner.muckCards(playerId);
				break;
			case 'sit_out':
				await runner.sitOut(playerId);
				break;
			case 'sit_out_next_bb':
				await runner.setSitOutNextBb(playerId, message.enabled);
				break;
			case 'sit_in':
				await runner.sitIn(playerId);
				break;
			case 'set_auto_rebuy':
				await runner.setAutoRebuy(
					playerId,
					message.mode,
					message.target ?? null,
					message.threshold ?? null
				);
				break;
			case 'host_pause':
				await this.hostPause(playerId, tableId, message.paused);
				break;
			case 'host_bot':
				await this.hostManageBot(playerId, tableId, message.seat, message.bot);
				break;
			case 'host_kick':
				await this.hostKick(playerId, tableId, message.seat);
				break;
			case 'run_it_twice_vote':
				await runner.voteRunItTwice(playerId, message.accept);
				break;
			case 'rabbit_hunt':
				await runner.rabbitHunt(playerId);
				break;
			case 'rebuy':
				if (runner.practice !== null) {
					// A fresh practice stack, whatever amount was asked for; the wallet is not touched.
					await runner.refill(playerId);
					break;
				}
				if (runner.tournament !== null) {
					throw new RequestError('bad_request', 'a tournament has no rebuys');
				}
				await this.payIn(playerId, message.amount, 'rebuy', tableId);
				try {
					await runner.rebuy(playerId, message.amount);
				} catch (error) {
					await this.refund(playerId, message.amount, tableId);
					throw error;
				}
				break;
			case 'act': {
				const amount = message.amount ?? null;
				const sized = message.action === 'bet' || message.action === 'raise';
				if (sized !== (amount !== null)) {
					throw new RequestError(
						'bad_request',
						'bets and raises need an amount, other actions none'
					);
				}
				await runner.act(playerId, Action.of(message.action, amount), message.seq);
				break;
			}
		}
	}

	async closeConnection(connection: Connection): Promise<void> {
		connection.closed = true;
		this.connections.delete(connection);
		for (const tableId of [...connection.tables.keys()]) await this.unfollow(connection, tableId);
	}
}

/** A friend's invite to a table (P11.4). */
interface FriendInviteRecord {
	fromId: string;
	fromName: string;
	toId: string;
	tableId: string;
	/** When it was sent, in seconds since the epoch. */
	at: number;
}

/** How long a friend's invite lasts, and how many may wait for one person (P11.4). */
export const FRIEND_INVITE_SECONDS = 15 * 60;
export const MAX_FRIEND_INVITES = 20;

function inviteMatches(runner: TableRunner, invite: string | null): boolean {
	return runner.invite !== null && invite !== null && sameText(runner.invite, invite);
}

/** A seating refusal over HTTP: 409 when someone else has the seat, else 400. */
function seatingError(error: unknown): unknown {
	if (!(error instanceof TableError)) return error;
	const taken = error.code === 'seat_taken' || error.code === 'already_seated';
	return new HttpError(taken ? 409 : 400, error.message);
}

/** What a closing table owes the people still seated. Practice chips never came from a wallet. */
function seatedChips(runner: TableRunner): Credit[] {
	const table = runner.table;
	const departures = table.drainDepartures();
	if (runner.practice !== null) return [];
	// Tournament chips are not wallet chips: a tournament cut short gives back its entries (P11.6).
	if (runner.tournament !== null) return runner.tournamentRefunds();
	const credits = creditsFor(runner.tableId, departures);
	for (const [seat, player] of table.players()) {
		// A hand cut short is never paid out, so what each person put into it goes back too.
		const chips = table.stackOf(seat) + table.inPotOf(seat) + player.pendingRebuy;
		if (player.bot === null && chips > 0) {
			credits.push({
				playerId: player.playerId,
				amount: chips,
				kind: 'cash_out',
				tableId: runner.tableId
			});
		}
	}
	return credits;
}
