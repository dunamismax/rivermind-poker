// The browser side of the no-limit table (protocol v2, P3.6, multi-tabling P13.4).
// The page first asks the server who this browser is (`POST /api/session`, P4.1),
// which sets the session cookie that authenticates everything after. One WebSocket
// says hello and follows up to 4 open tables simultaneously in a single tab. Each
// `table` message carries this player's whole view, so the newest one is all
// the page needs; its events feed that table's hand log. Actions carry the view's
// `seq`, so an action meant for an earlier turn is refused rather than misapplied.
// After a dropped connection or a server restart the socket says hello again and
// rejoins every open table with backoff. Per-tab routing lives in sessionStorage
// (and `/?table=<id>` deep links take priority), so opening a second tab never
// clobbers the first tab's table; localStorage's `TABLE_KEY` remains as fallback
// for brand-new tabs.
//
// The lobby (P4.3) seats the player over HTTP: quick seat, a seat at a listed
// or invited table, or a place on a waitlist. A seat that is not free yet (a
// bot is finishing its hand) is held, and the page sits in it as soon as the
// table says it is ready.
//
// Practice (P6.0b): one request seats the player heads-up against RiverMind
// Easy with practice chips, whatever the wallet holds, and asking again
// returns the same table. A `rebuy` there refills a player who ran out.
//
// Safety (P4.5): seated people send preset reactions, which show beside their
// seat for a few seconds, and anyone can mute, block or report the person in
// a seat. The server leaves out reactions from muted and blocked players.

import type {
	ActMessage,
	ActionKind,
	AutoRebuyConfig,
	ClientMessage,
	NewTableRequest,
	NewTableResponse,
	PracticeResponse,
	Reaction,
	RelationItem,
	RelationKind,
	ReportReason,
	QuickSeatRequest,
	SeatRequest,
	SeatResponse,
	ServerMessage,
	TableEvent,
	TableView
} from '../protocol-v2.ts';
import { rememberDeal } from '../deal.ts';
import type { ExtendedPracticeRequest, ExtendedPracticeSetupRequest } from './coach-studio.ts';
import type { ExtendedNewTournamentRequest } from './tournament.ts';
import {
	createTable,
	createTournament,
	registerTournament,
	fetchRelations,
	fetchWallet,
	giveUpSeat,
	joinWaitlist,
	leaveWaitlist,
	quickSeat,
	removeRelation,
	reportSeat,
	setRelation,
	startPractice,
	startPracticeSetup,
	startSession,
	takeSeat
} from './api.ts';
import { potLines } from './bet.ts';
import { REACTION_MS } from './safety.ts';
import { chips, nameOf } from './table.ts';

/** Where a Phase 3 page kept its player and bearer token, until P4.1. */
export const LEGACY_PLAYER_KEY = 'rivermind.nl.player';
export const TABLE_KEY = 'rivermind.nl.table';
/** Per-tab multi-table routing keys in sessionStorage (P13.4). */
export const TAB_TABLES_KEY = 'rivermind.nl.tab.tables';
export const TAB_ACTIVE_KEY = 'rivermind.nl.tab.active';
export const MAX_OPEN_TABLES = 4;
export const MAX_BACKOFF_MS = 8000;
export const LOG_LIMIT = 60;
export const CLOSED_TABLE_MESSAGE = 'That table has closed. Start a new one.';
/** Where the short-deck client kept its seat, until the cutover (P3.7). */
export const LEGACY_SEAT_KEY = 'rivermind.seat';
export const LEGACY_CLOSED_MESSAGE =
	'The short-deck tables have closed. RiverMind Poker now plays no-limit hold’em: start a table below.';

/**
 * A logged event with the name of the player in its seat when it happened, so
 * the log still names a player who has since left and someone else sat down.
 * `pots` records pot winner lines when a `hand_ended` event settles (P13.2).
 */
export type LoggedEvent = TableEvent & { who: string | null; pots?: string[] };

/** A reaction showing beside a seat. */
export interface ShownReaction {
	id: number;
	ref: string;
	text: string;
}

export type ConnectionStatus = 'idle' | 'connecting' | 'open' | 'closed';

export interface Player {
	player_id: string;
	name: string;
}

/** The part of the WebSocket API the connection uses. */
export interface SocketLike {
	readonly readyState: number;
	onopen: ((event: unknown) => void) | null;
	onmessage: ((event: { data: unknown }) => void) | null;
	onclose: ((event: unknown) => void) | null;
	send(data: string): void;
	close(): void;
}

export type Storage = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

export interface ConnectionOptions {
	connect?: () => SocketLike;
	storage?: Storage | null;
	sessionStorage?: Storage | null;
	fetcher?: typeof fetch;
	setTimer?: (callback: () => void, ms: number) => unknown;
	clearTimer?: (handle: unknown) => void;
	/** Seconds since the epoch, for the clock offset. */
	now?: () => number;
}

/** Scoped table connection surface consumed by `NlTable.svelte` (single or multi-table). */
export interface TableConnection {
	readonly tableId: string | null;
	readonly view: TableView | null;
	readonly log: LoggedEvent[];
	readonly reactions: Record<number, ShownReaction>;
	readonly pending: boolean;
	readonly connected: boolean;
	readonly status: ConnectionStatus;
	readonly clockOffset: number;
	readonly balance: number | null;
	readonly signedIn: boolean;
	readonly relations: RelationItem[];
	madePrivate: string | null;
	act(action: ActionKind, amount?: number): boolean;
	sitOut(): boolean;
	sitOutNextBb(enabled: boolean): boolean;
	sitIn(): boolean;
	rebuy(amount: number): boolean;
	setAutoRebuy(config: AutoRebuyConfig): boolean;
	hostPause(paused: boolean): boolean;
	hostBot(seat: number, bot: string | null): boolean;
	hostKick(seat: number): boolean;
	runItTwiceVote(accept: boolean): boolean;
	rabbitHunt(): boolean;
	react(reaction: Reaction): boolean;
	showCards(): boolean;
	muckCards(): boolean;
	leave(): void;
	refill(): boolean;
	practice(
		bot?: string | null,
		options?: Omit<ExtendedPracticeRequest, 'bot'>
	): Promise<string | null>;
	practiceSetup(request: ExtendedPracticeSetupRequest): Promise<PracticeResponse>;
	holdSeat(seat: number): Promise<void>;
	sit(seat: number, buyIn: number): boolean;
	giveUpHold(tableId?: string | null): Promise<void>;
	takeSeat(tableId: string, request?: SeatRequest): Promise<void>;
	joinWaitlist(tableId: string, invite?: string | null): Promise<number>;
	leaveWaitlist(tableId: string): Promise<void>;
	watch(tableId: string): void;
	relationOf(ref: string | null): RelationKind | null;
	relate(seat: number, kind: RelationKind): Promise<void>;
	unrelate(ref: string): Promise<void>;
	report(seat: number, reason: ReportReason): Promise<boolean>;
	notify(text: string): void;
	refreshBalance(): Promise<void>;
}

const OPEN = 1;

export function backoff(retries: number): number {
	return Math.min(1000 * 2 ** retries, MAX_BACKOFF_MS);
}

function sameOriginSocket(): SocketLike {
	const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
	return new WebSocket(`${scheme}://${location.host}/ws`) as unknown as SocketLike;
}

function defaultStorage(): Storage | null {
	try {
		return globalThis.localStorage ?? null;
	} catch {
		return null;
	}
}

function defaultSessionStorage(): Storage | null {
	try {
		return globalThis.sessionStorage ?? null;
	} catch {
		return null;
	}
}

function legacyToken(value: unknown): value is { token: string } {
	return (
		typeof value === 'object' &&
		value !== null &&
		typeof (value as Record<string, unknown>).token === 'string'
	);
}

function isStringArray(value: unknown): value is string[] {
	return Array.isArray(value) && value.every((item) => typeof item === 'string' && item.length > 0);
}

/** The name in the event's seat when it happened: before this change, unless it is the arrival. */
function whoWas(event: TableEvent, before: TableView | null, after: TableView): string | null {
	if (event.seat === null || event.seat === undefined) return null;
	if (event.kind === 'seated' && event.name) return event.name;
	return before?.seats[event.seat]?.name ?? after.seats[event.seat]?.name ?? null;
}

export class NlConnection implements TableConnection {
	player = $state<Player | null>(null);
	/** Play chips in the wallet, not counting chips at the table (P4.2). */
	balance = $state<number | null>(null);
	/** Whether the current session is signed in to an account (P11.1, P14.2). */
	signedIn = $state(false);
	/** Active / focused table ID in this tab (`null` when no tables are open). */
	tableId = $state<string | null>(null);
	/** Ordered open tables in this tab (up to `MAX_OPEN_TABLES`, P13.4). */
	openTables = $state<string[]>([]);
	/** True while the lobby is shown to add another table alongside open tables (P13.4). */
	browsingLobby = $state(false);
	/** Latest server view per open table id. */
	views = $state<Record<string, TableView>>({});
	/** Recent public events per open table id, oldest first. */
	logs = $state<Record<string, LoggedEvent[]>>({});
	/** Seat -> shown reaction, per open table id. */
	reactionsByTable = $state<Record<string, Record<number, ShownReaction>>>({});
	/** In-flight action pending flag per open table id. */
	pendingByTable = $state<Record<string, boolean>>({});
	status = $state<ConnectionStatus>('idle');
	connected = $state(false);
	notice = $state<{ id: number; text: string } | null>(null);
	closedMessage = $state<string | null>(null);
	/** Local clock minus the server's, in seconds, for the turn timers. */
	clockOffset = $state(0);
	/** Everyone this player muted or blocked. */
	relations = $state<RelationItem[]>([]);
	/** A private table this page just made, whose invite the table offers at once (P6.7a). */
	madePrivate = $state<string | null>(null);
	/** Private MTT invite codes created in this session, keyed by tournament id (P12.2). */
	privateTournamentInvites = $state<Record<string, string>>({});
	retries = 0;

	/** Active table's view (backwards-compatible single-table accessor). */
	get view(): TableView | null {
		return this.tableId ? (this.views[this.tableId] ?? null) : null;
	}
	/** Active table's hand log. */
	get log(): LoggedEvent[] {
		return this.tableId ? (this.logs[this.tableId] ?? []) : [];
	}
	/** Active table's reactions. */
	get reactions(): Record<number, ShownReaction> {
		return this.tableId ? (this.reactionsByTable[this.tableId] ?? {}) : {};
	}
	/** Active table's pending flag. */
	get pending(): boolean {
		return this.tableId ? Boolean(this.pendingByTable[this.tableId]) : false;
	}

	/** Sit as soon as the held seat is ready, per table id (null buyIn: as much as fits). */
	#autoSit: Record<string, { buyIn: number | null }> = {};
	#socket: SocketLike | null = null;
	#timer: unknown = null;
	#notices = 0;
	/** The last deal commitment remembered per table id (P7.9). */
	#remembered: Record<string, string> = {};
	#reactionIds = 0;
	#connect: () => SocketLike;
	#storage: Storage | null;
	#tabStorage: Storage | null;
	#fetch: typeof fetch;
	#setTimer: (callback: () => void, ms: number) => unknown;
	#clearTimer: (handle: unknown) => void;
	#now: () => number;

	constructor(options: ConnectionOptions = {}) {
		this.#connect = options.connect ?? sameOriginSocket;
		this.#storage = options.storage === undefined ? defaultStorage() : options.storage;
		// When a caller injects a custom storage (such as unit tests) without passing
		// sessionStorage, avoid leaking across tests through global sessionStorage.
		this.#tabStorage =
			options.sessionStorage !== undefined
				? options.sessionStorage
				: options.storage === undefined
					? defaultSessionStorage()
					: null;
		this.#fetch = options.fetcher ?? ((...args) => fetch(...args));
		this.#setTimer = options.setTimer ?? ((callback, ms) => setTimeout(callback, ms));
		this.#clearTimer =
			options.clearTimer ?? ((handle) => clearTimeout(handle as ReturnType<typeof setTimeout>));
		this.#now = options.now ?? (() => Date.now() / 1000);
		// Whether the page is on screen (P11.5): a player away from the tab is pushed a
		// notification when their turn is about to run out, if they asked for that.
		if (typeof document !== 'undefined') {
			document.addEventListener('visibilitychange', () => this.#sendVisibility());
		}
	}

	#sendVisibility(): void {
		const socket = this.#socket;
		if (!socket || !this.connected || typeof document === 'undefined') return;
		const visible = document.visibilityState !== 'hidden';
		for (const tableId of this.openTables) {
			socket.send(JSON.stringify({ type: 'visibility', table_id: tableId, visible }));
		}
	}

	/**
	 * Find out who this browser is (making a player on the first visit), then
	 * rejoin either an explicit `/?table=<id>` deep link, this tab's own open
	 * tables from sessionStorage, or the fallback table saved in localStorage.
	 */
	async start(initialTableId: string | null = null): Promise<boolean> {
		if (this.#storage?.getItem(LEGACY_SEAT_KEY) != null) {
			this.#remove(this.#storage, LEGACY_SEAT_KEY);
			this.closedMessage = LEGACY_CLOSED_MESSAGE;
		}
		try {
			await this.#session();
			void this.loadRelations();
		} catch {
			// The server may be restarting; the socket retries, and its welcome names the player.
		}

		const tabTables = this.#load(this.#tabStorage, TAB_TABLES_KEY, isStringArray) ?? [];
		const tabActive = this.#load(
			this.#tabStorage,
			TAB_ACTIVE_KEY,
			(v): v is string => typeof v === 'string' && v.length > 0
		);

		const cleanInitial = initialTableId?.trim() || null;
		if (cleanInitial) {
			const merged = tabTables.includes(cleanInitial)
				? tabTables.slice(0, MAX_OPEN_TABLES)
				: [...tabTables.slice(-(MAX_OPEN_TABLES - 1)), cleanInitial];
			this.#openMany(merged, cleanInitial);
			return true;
		}

		if (tabTables.length > 0) {
			const clamped = tabTables.slice(0, MAX_OPEN_TABLES);
			const active = tabActive && clamped.includes(tabActive) ? tabActive : clamped[0];
			this.#openMany(clamped, active);
			return true;
		}

		const fallback = this.#load(
			this.#storage,
			TABLE_KEY,
			(v): v is string => typeof v === 'string'
		);
		if (!fallback) return false;
		this.#follow(fallback);
		return true;
	}

	/** Show the lobby while keeping currently open tables live in the switcher (P13.4). */
	openLobbyToAdd(): void {
		if (this.openTables.length >= MAX_OPEN_TABLES) {
			this.notify(`You can have at most ${MAX_OPEN_TABLES} tables open at once.`);
			return;
		}
		this.browsingLobby = true;
	}

	/** Return from the add-table lobby to the active open table. */
	cancelLobby(): void {
		this.browsingLobby = false;
	}

	/** Switch focus to an already-open table in this tab (P13.4). */
	focusTable(tableId: string): void {
		if (!this.openTables.includes(tableId)) return;
		this.tableId = tableId;
		this.browsingLobby = false;
		this.#persistTables();
	}

	/** Return a `TableConnection` scoped to a specific open table (for multi-table tiles). */
	slot(tableId: string): TableConnection {
		return new ScopedTableConnection(this, tableId);
	}

	/** Start a table with bots and sit at it. */
	async newTable(request: NewTableRequest): Promise<void> {
		const created = await this.#withSession(() => createTable(request, this.#fetch));
		delete this.#autoSit[created.table_id];
		this.madePrivate = request.private ? created.table_id : null;
		this.#follow(created.table_id);
		void this.refreshBalance();
	}

	/** Make a Sit-and-Go or multi-table tournament and follow its table where applicable (P11.6, P16.2). */
	async newTournament(request: ExtendedNewTournamentRequest): Promise<NewTableResponse> {
		const created = await this.#withSession(() => createTournament(request, this.#fetch));
		void this.refreshBalance();
		// A multi-table tournament has no table till it starts; keep its invite code in the lobby.
		if (request.kind === 'mtt') {
			if (request.private && created.invite) {
				this.privateTournamentInvites = {
					...this.privateTournamentInvites,
					[created.table_id]: created.invite
				};
			}
			return created;
		}
		delete this.#autoSit[created.table_id];
		this.madePrivate = request.private ? created.table_id : null;
		this.#follow(created.table_id);
		return created;
	}

	/** Drop a stored private MTT invite code once it is no longer registering. */
	clearPrivateTournamentInvite(tableId: string): void {
		if (!(tableId in this.privateTournamentInvites)) return;
		const next = { ...this.privateTournamentInvites };
		delete next[tableId];
		this.privateTournamentInvites = next;
	}

	/** Register for a tournament and follow its table (P11.6). */
	async registerTournament(tableId: string, invite: string | null = null): Promise<void> {
		await this.#withSession(() => registerTournament(tableId, invite, this.#fetch));
		void this.refreshBalance();
		if (tableId.startsWith('mtt_')) return; // its table opens at the start
		delete this.#autoSit[tableId];
		this.#follow(tableId);
	}

	/**
	 * Practise at the player's practice table (2, 6, or 9 seats; 20/40/100/200 BB):
	 * against RiverMind Easy, or the bot of `bot`'s kind (P5.7a, P15.3).
	 */
	async practice(
		bot: string | null = null,
		options: Omit<ExtendedPracticeRequest, 'bot'> = {}
	): Promise<string | null> {
		const started = await this.#withSession(() => startPractice(this.#fetch, bot, options));
		delete this.#autoSit[started.table_id];
		if (!this.openTables.includes(started.table_id) || !this.#socket) {
			this.#follow(started.table_id);
		} else {
			this.focusTable(started.table_id);
		}
		return started.next_bot ?? null;
	}

	/**
	 * Start a set-up practice hand from a finished hand decision ("Play it again
	 * from here", P8.6, P15.3) or any of the 10 focused strategy drills (P10.6, P15.3),
	 * and follow it.
	 */
	async practiceSetup(request: ExtendedPracticeSetupRequest): Promise<PracticeResponse> {
		const started = await this.#withSession(() => startPracticeSetup(request, this.#fetch));
		delete this.#autoSit[started.table_id];
		this.#follow(started.table_id);
		return started;
	}

	/** A fresh practice stack, for a player out of chips at a practice table. */
	refill(): boolean {
		return this.tableId ? this.refillAt(this.tableId) : false;
	}

	refillAt(tableId: string): boolean {
		const view = this.views[tableId];
		if (!view?.practice) return false;
		return this.rebuyAt(tableId, view.settings.max_buy_in);
	}

	/** A seat at the busiest matching table, or a new table with bots. */
	async quickSeat(request: QuickSeatRequest): Promise<void> {
		const seat = await this.#withSession(() => quickSeat(request, this.#fetch));
		this.#arrive(seat, request.buy_in ?? null);
	}

	/**
	 * Take a seat at a listed or invited table. A seat that is not free yet is
	 * held, and taken as soon as it is ready; `hold_only` just holds it.
	 */
	async takeSeat(tableId: string, request: SeatRequest = {}): Promise<void> {
		const seat = await this.#withSession(() => takeSeat(tableId, request, this.#fetch));
		if (request.hold_only) {
			if (!this.openTables.includes(tableId)) this.#follow(tableId);
			else this.focusTable(tableId);
			return;
		}
		this.#arrive(seat, request.buy_in ?? null);
	}

	/** Follow a table without a seat, or go back to the one the player has. */
	watch(tableId: string): void {
		delete this.#autoSit[tableId];
		this.#follow(tableId);
	}

	/** Replace one open table slot with another (e.g. MTT table move). */
	replaceTable(oldId: string, nextId: string): void {
		if (oldId === nextId) return;
		if (this.openTables.length <= 1) {
			this.#follow(nextId);
			return;
		}
		delete this.#autoSit[oldId];
		delete this.#autoSit[nextId];
		const already = this.openTables.includes(nextId);
		const updated = already
			? this.openTables.filter((id) => id !== oldId)
			: this.openTables.map((id) => (id === oldId ? nextId : id));
		this.#dropTableData(oldId);
		this.openTables = updated;
		if (this.tableId === oldId) this.tableId = nextId;
		this.#persistTables();
		if (this.#socket?.readyState === OPEN) {
			if (!already) this.#socket.send(JSON.stringify({ type: 'join_table', table_id: nextId }));
		} else {
			this.#open();
		}
	}

	/** From the table: hold an empty seat, to buy in with `sit`. */
	async holdSeat(seat: number): Promise<void> {
		if (this.tableId) await this.holdSeatAt(this.tableId, seat);
	}

	async holdSeatAt(tableId: string, seat: number): Promise<void> {
		await this.#withSession(() => takeSeat(tableId, { seat, hold_only: true }, this.#fetch));
	}

	/** Sit in the seat held for the player, buying in for `buyIn`. */
	sit(seat: number, buyIn: number): boolean {
		return this.tableId ? this.sitAt(this.tableId, seat, buyIn) : false;
	}

	sitAt(tableId: string, seat: number, buyIn: number): boolean {
		const sent = this.#send(
			tableId,
			{ type: 'sit', table_id: tableId, seat, buy_in: buyIn },
			false
		);
		if (sent) this.#setTimer(() => void this.refreshBalance(), 500);
		return sent;
	}

	/** Give up the seat held at `tableId` (the current table by default). */
	async giveUpHold(tableId: string | null = this.tableId): Promise<void> {
		if (!tableId) return;
		delete this.#autoSit[tableId];
		await giveUpSeat(tableId, this.#fetch);
	}

	async joinWaitlist(tableId: string, invite: string | null = null): Promise<number> {
		return (await this.#withSession(() => joinWaitlist(tableId, invite, this.#fetch))).position;
	}

	async leaveWaitlist(tableId: string): Promise<void> {
		await leaveWaitlist(tableId, this.#fetch);
	}

	#arrive(seat: SeatResponse, buyIn: number | null): void {
		if (seat.seated) delete this.#autoSit[seat.table_id];
		else this.#autoSit[seat.table_id] = { buyIn };
		this.#follow(seat.table_id);
		void this.refreshBalance();
	}

	/** Run an HTTP call, starting a new session once if the old one ended. */
	async #withSession<T>(call: () => Promise<T>): Promise<T> {
		if (!this.player) await this.#session();
		try {
			return await call();
		} catch (error) {
			if ((error as { status?: number }).status !== 401) throw error;
			// The session ended (it expired, or the server's secret changed): start a new one.
			await this.#session();
			return await call();
		}
	}

	async #session(): Promise<void> {
		const legacy = this.#load(this.#storage, LEGACY_PLAYER_KEY, legacyToken);
		const session = await startSession(legacy?.token ?? null, this.#fetch);
		this.player = { player_id: session.player_id, name: session.name };
		this.balance = session.balance;
		this.signedIn = session.signed_in === true;
		if (legacy) this.#remove(this.#storage, LEGACY_PLAYER_KEY);
	}

	/** Read the wallet again, as after leaving a table. */
	async refreshBalance(): Promise<void> {
		try {
			this.balance = (await fetchWallet(this.#fetch)).balance;
		} catch {
			// Shown again on the next successful read.
		}
	}

	/** Leave the active table (closing the socket only when the last table closes). */
	leave(): void {
		if (this.tableId) {
			this.leaveTable(this.tableId);
			return;
		}
		this.#stop();
	}

	/** Leave a specific open table (P13.4): keeps remaining open tables live on the shared socket. */
	leaveTable(tableId: string): void {
		this.#send(tableId, { type: 'leave_table', table_id: tableId }, false);
		const remaining = this.openTables.filter((id) => id !== tableId);
		if (remaining.length === 0) {
			this.#stop();
			return;
		}
		this.#dropTableData(tableId);
		this.openTables = remaining;
		if (this.tableId === tableId) this.tableId = remaining[0];
		this.browsingLobby = false;
		this.#persistTables();
		void this.refreshBalance();
	}

	act(action: ActionKind, amount?: number): boolean {
		return this.tableId ? this.actAt(this.tableId, action, amount) : false;
	}

	actAt(tableId: string, action: ActionKind, amount?: number): boolean {
		const view = this.views[tableId];
		if (!view || !view.you.legal) return false;
		const message: ActMessage = { type: 'act', table_id: view.table_id, seq: view.seq, action };
		if (amount !== undefined) message.amount = amount;
		return this.#send(tableId, message, true);
	}

	sitOut(): boolean {
		return this.tableId ? this.sitOutAt(this.tableId) : false;
	}

	sitOutAt(tableId: string): boolean {
		return this.#send(tableId, { type: 'sit_out', table_id: tableId }, false);
	}

	/** Toggle sitting out automatically right before posting the next big blind (P13.1). */
	sitOutNextBb(enabled: boolean): boolean {
		return this.tableId ? this.sitOutNextBbAt(this.tableId, enabled) : false;
	}

	sitOutNextBbAt(tableId: string, enabled: boolean): boolean {
		return this.#send(tableId, { type: 'sit_out_next_bb', table_id: tableId, enabled }, false);
	}

	sitIn(): boolean {
		return this.tableId ? this.sitInAt(this.tableId) : false;
	}

	sitInAt(tableId: string): boolean {
		return this.#send(tableId, { type: 'sit_in', table_id: tableId }, false);
	}

	rebuy(amount: number): boolean {
		return this.tableId ? this.rebuyAt(this.tableId, amount) : false;
	}

	rebuyAt(tableId: string, amount: number): boolean {
		const sent = this.#send(tableId, { type: 'rebuy', table_id: tableId, amount }, false);
		if (sent && !this.views[tableId]?.practice)
			this.#setTimer(() => void this.refreshBalance(), 500);
		return sent;
	}

	/** Configure cash-table between-hand auto-top-up (P13.3). */
	setAutoRebuy(config: AutoRebuyConfig): boolean {
		return this.tableId ? this.setAutoRebuyAt(this.tableId, config) : false;
	}

	setAutoRebuyAt(tableId: string, config: AutoRebuyConfig): boolean {
		return this.#send(
			tableId,
			{
				type: 'set_auto_rebuy',
				table_id: tableId,
				mode: config.mode,
				...(config.target != null ? { target: config.target } : {}),
				...(config.threshold != null ? { threshold: config.threshold } : {})
			},
			false
		);
	}

	/** Private table host control: pause or resume dealing between hands (P14.1). */
	hostPause(paused: boolean): boolean {
		return this.tableId ? this.hostPauseAt(this.tableId, paused) : false;
	}

	hostPauseAt(tableId: string, paused: boolean): boolean {
		return this.#send(tableId, { type: 'host_pause', table_id: tableId, paused }, false);
	}

	/** Private table host control: add, swap, or remove (null) a bot in `seat` (P14.1). */
	hostBot(seat: number, bot: string | null): boolean {
		return this.tableId ? this.hostBotAt(this.tableId, seat, bot) : false;
	}

	hostBotAt(tableId: string, seat: number, bot: string | null): boolean {
		return this.#send(tableId, { type: 'host_bot', table_id: tableId, seat, bot }, false);
	}

	/** Private table host control: cleanly remove a seated human player (P14.1). */
	hostKick(seat: number): boolean {
		return this.tableId ? this.hostKickAt(this.tableId, seat) : false;
	}

	hostKickAt(tableId: string, seat: number): boolean {
		return this.#send(tableId, { type: 'host_kick', table_id: tableId, seat }, false);
	}

	/** Vote Yes/No on unanimous Run It Twice during a private-table all-in prompt (P14.1). */
	runItTwiceVote(accept: boolean): boolean {
		return this.tableId ? this.runItTwiceVoteAt(this.tableId, accept) : false;
	}

	runItTwiceVoteAt(tableId: string, accept: boolean): boolean {
		return this.#send(tableId, { type: 'run_it_twice_vote', table_id: tableId, accept }, false);
	}

	/** Reveal the next board street after an uncontested pre-river fold on a private table (P14.1). */
	rabbitHunt(): boolean {
		return this.tableId ? this.rabbitHuntAt(this.tableId) : false;
	}

	rabbitHuntAt(tableId: string): boolean {
		return this.#send(tableId, { type: 'rabbit_hunt', table_id: tableId }, false);
	}

	/** Send a preset reaction from the player's seat. */
	react(reaction: Reaction): boolean {
		return this.tableId ? this.reactAt(this.tableId, reaction) : false;
	}

	reactAt(tableId: string, reaction: Reaction): boolean {
		return this.#send(tableId, { type: 'react', table_id: tableId, reaction }, false);
	}

	/** Voluntarily reveal hidden cards after the hand ends (P8.1). */
	showCards(): boolean {
		return this.tableId ? this.showCardsAt(this.tableId) : false;
	}

	showCardsAt(tableId: string): boolean {
		const view = this.views[tableId];
		if (!view || !view.you.can_show) return false;
		return this.#send(tableId, { type: 'show_cards', table_id: view.table_id }, false);
	}

	/** Explicitly muck hidden cards after the hand ends (P8.1). */
	muckCards(): boolean {
		return this.tableId ? this.muckCardsAt(this.tableId) : false;
	}

	muckCardsAt(tableId: string): boolean {
		const view = this.views[tableId];
		if (!view || !view.you.can_muck) return false;
		return this.#send(tableId, { type: 'muck_cards', table_id: view.table_id }, false);
	}

	/** Who this player muted or blocked, by public reference. */
	relationOf(ref: string | null): RelationKind | null {
		return ref ? (this.relations.find((r) => r.ref === ref)?.kind ?? null) : null;
	}

	async loadRelations(): Promise<void> {
		try {
			this.relations = await fetchRelations(this.#fetch);
		} catch {
			// Read again after the next change.
		}
	}

	/** Mute or block the person in a seat at this table. */
	async relate(seat: number, kind: RelationKind): Promise<void> {
		if (this.tableId) await this.relateAt(this.tableId, seat, kind);
	}

	async relateAt(tableId: string, seat: number, kind: RelationKind): Promise<void> {
		this.relations = await this.#withSession(() => setRelation(tableId, seat, kind, this.#fetch));
		if (this.reactionsByTable[tableId]?.[seat]) this.#clearReaction(tableId, seat);
	}

	/** Unmute or unblock someone. */
	async unrelate(ref: string): Promise<void> {
		this.relations = await this.#withSession(() => removeRelation(ref, this.#fetch));
	}

	/** Report the person in a seat at this table. Resolves to false if it was already reported today. */
	async report(seat: number, reason: ReportReason): Promise<boolean> {
		return this.tableId ? this.reportAt(this.tableId, seat, reason) : false;
	}

	async reportAt(tableId: string, seat: number, reason: ReportReason): Promise<boolean> {
		return this.#withSession(() => reportSeat(tableId, seat, reason, this.#fetch));
	}

	/** Show a short message, as for a refused request. */
	notify(text: string): void {
		this.notice = { id: ++this.#notices, text };
	}

	/** Close the socket without leaving, as a page unload does. */
	disconnect(): void {
		this.#closeSocket();
		this.status = 'idle';
	}

	#openMany(tableIds: string[], activeId: string): void {
		this.#closeSocket();
		this.openTables = tableIds.slice(0, MAX_OPEN_TABLES);
		this.tableId = activeId;
		this.browsingLobby = false;
		this.views = {};
		this.logs = {};
		this.reactionsByTable = {};
		this.pendingByTable = {};
		this.closedMessage = null;
		this.#persistTables();
		this.#open();
	}

	#follow(tableId: string): void {
		// Adding a table alongside already-open tables from the multi-table lobby:
		if (this.browsingLobby && this.openTables.length > 0) {
			this.browsingLobby = false;
			this.closedMessage = null;
			if (this.openTables.includes(tableId)) {
				this.tableId = tableId;
				this.#persistTables();
				if (!this.#socket) this.#open();
				return;
			}
			if (this.openTables.length >= MAX_OPEN_TABLES) {
				this.notify(`You can have at most ${MAX_OPEN_TABLES} tables open at once.`);
				return;
			}
			this.openTables = [...this.openTables, tableId];
			this.tableId = tableId;
			this.#persistTables();
			if (this.#socket?.readyState === OPEN) {
				this.#socket.send(JSON.stringify({ type: 'join_table', table_id: tableId }));
				if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
					this.#socket.send(
						JSON.stringify({ type: 'visibility', table_id: tableId, visible: false })
					);
				}
			} else if (!this.#socket) {
				this.#open();
			}
			return;
		}

		// Single-table follow (or replacing the only open table): close any old socket cleanly.
		this.#closeSocket();
		this.openTables = [tableId];
		this.tableId = tableId;
		this.browsingLobby = false;
		this.views = {};
		this.logs = {};
		this.reactionsByTable = {};
		this.pendingByTable = {};
		this.closedMessage = null;
		this.#persistTables();
		this.#open();
	}

	#stop(): void {
		this.#autoSit = {};
		this.#remembered = {};
		this.#closeSocket();
		this.#remove(this.#storage, TABLE_KEY);
		this.#remove(this.#tabStorage, TAB_TABLES_KEY);
		this.#remove(this.#tabStorage, TAB_ACTIVE_KEY);
		this.openTables = [];
		this.tableId = null;
		this.browsingLobby = false;
		this.views = {};
		this.logs = {};
		this.reactionsByTable = {};
		this.pendingByTable = {};
		this.status = 'idle';
	}

	#dropTableData(tableId: string): void {
		delete this.#autoSit[tableId];
		delete this.#remembered[tableId];
		const nextViews = { ...this.views };
		delete nextViews[tableId];
		this.views = nextViews;
		const nextLogs = { ...this.logs };
		delete nextLogs[tableId];
		this.logs = nextLogs;
		const nextReactions = { ...this.reactionsByTable };
		delete nextReactions[tableId];
		this.reactionsByTable = nextReactions;
		const nextPending = { ...this.pendingByTable };
		delete nextPending[tableId];
		this.pendingByTable = nextPending;
	}

	#persistTables(): void {
		if (this.openTables.length === 0 || !this.tableId) {
			this.#remove(this.#storage, TABLE_KEY);
			this.#remove(this.#tabStorage, TAB_TABLES_KEY);
			this.#remove(this.#tabStorage, TAB_ACTIVE_KEY);
			return;
		}
		this.#save(this.#tabStorage, TAB_TABLES_KEY, this.openTables);
		this.#save(this.#tabStorage, TAB_ACTIVE_KEY, this.tableId);
		this.#save(this.#storage, TABLE_KEY, this.tableId);
	}

	#send(tableId: string, message: ClientMessage, isAction: boolean): boolean {
		const socket = this.#socket;
		if (!socket || socket.readyState !== OPEN || (isAction && this.pendingByTable[tableId])) {
			return false;
		}
		if (isAction) {
			this.pendingByTable = { ...this.pendingByTable, [tableId]: true };
		}
		socket.send(JSON.stringify(message));
		return true;
	}

	#open(): void {
		if (this.openTables.length === 0) return;
		const socket = this.#connect();
		this.#socket = socket;
		this.status = 'connecting';
		socket.onopen = () => {
			if (this.#socket !== socket) return;
			this.connected = true;
			socket.send(JSON.stringify({ type: 'hello', protocol: 2 }));
			for (const tid of this.openTables) {
				socket.send(JSON.stringify({ type: 'join_table', table_id: tid }));
			}
			if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
				this.#sendVisibility();
			}
		};
		socket.onmessage = (event) => {
			if (this.#socket === socket) this.#receive(event.data);
		};
		socket.onclose = () => {
			if (this.#socket !== socket) return;
			this.#socket = null;
			this.connected = false;
			this.pendingByTable = {};
			if (this.openTables.length === 0) return;
			this.status = 'closed';
			const delay = backoff(this.retries);
			this.retries += 1;
			this.#timer = this.#setTimer(() => {
				this.#timer = null;
				if (this.openTables.length > 0 && !this.#socket) this.#open();
			}, delay);
		};
	}

	#receive(data: unknown): void {
		let message: ServerMessage;
		try {
			message = JSON.parse(String(data)) as ServerMessage;
		} catch {
			return;
		}
		switch (message.type) {
			case 'welcome':
				this.player = { player_id: message.player_id, name: message.name };
				return;
			case 'table': {
				const tid = message.table_id;
				if (!this.openTables.includes(tid)) return;
				this.retries = 0;
				this.status = 'open';
				if (this.pendingByTable[tid]) {
					this.pendingByTable = { ...this.pendingByTable, [tid]: false };
				}
				const before = this.views[tid] ?? null;
				this.views = { ...this.views, [tid]: message.view };
				// The deal's commitment, kept so the hand's history can say this browser saw it (P7.9).
				const hand = message.view.hand;
				if (hand?.commitment && this.#remembered[tid] !== hand.commitment) {
					this.#remembered[tid] = hand.commitment;
					rememberDeal(tid, hand.hand_no, hand.commitment);
				}
				this.clockOffset = this.#now() - message.view.server_time;
				this.#sitWhenReady(tid, message.view);
				if (message.events.length) {
					const logged: LoggedEvent[] = message.events.map((event) => {
						const entry: LoggedEvent = {
							...event,
							who: whoWas(event, before, message.view)
						};
						if (
							event.kind === 'hand_ended' &&
							message.view.hand?.result?.pots.length &&
							(event.hand_no === undefined || event.hand_no === message.view.hand.hand_no)
						) {
							entry.pots = potLines(
								message.view.hand.result,
								(seat) => nameOf(message.view, seat),
								chips
							);
						}
						return entry;
					});
					const prevLog = this.logs[tid] ?? [];
					this.logs = { ...this.logs, [tid]: [...prevLog, ...logged].slice(-LOG_LIMIT) };
				}
				return;
			}
			case 'reaction': {
				const tid = message.table_id;
				if (!this.openTables.includes(tid)) return;
				const id = ++this.#reactionIds;
				const seat = message.seat;
				const prev = this.reactionsByTable[tid] ?? {};
				this.reactionsByTable = {
					...this.reactionsByTable,
					[tid]: { ...prev, [seat]: { id, ref: message.ref, text: message.text } }
				};
				this.#setTimer(() => {
					if (this.reactionsByTable[tid]?.[seat]?.id === id) this.#clearReaction(tid, seat);
				}, REACTION_MS);
				return;
			}
			case 'left_table':
				return;
			case 'table_closed': {
				const tid = message.table_id;
				if (!this.openTables.includes(tid)) return;
				const remaining = this.openTables.filter((id) => id !== tid);
				if (remaining.length === 0) {
					this.#stop();
					this.closedMessage = message.message;
				} else {
					this.#dropTableData(tid);
					this.openTables = remaining;
					if (this.tableId === tid) this.tableId = remaining[0];
					this.#persistTables();
					this.notify(message.message);
				}
				return;
			}
			case 'error': {
				this.pendingByTable = {};
				if (message.code === 'unknown_table') {
					const target =
						message.table_id && this.openTables.includes(message.table_id)
							? message.table_id
							: this.tableId;
					const remaining = target ? this.openTables.filter((id) => id !== target) : [];
					if (remaining.length === 0) {
						this.#stop();
						this.closedMessage = CLOSED_TABLE_MESSAGE;
					} else if (target) {
						this.#dropTableData(target);
						this.openTables = remaining;
						if (this.tableId === target) this.tableId = remaining[0];
						this.#persistTables();
						this.notify(CLOSED_TABLE_MESSAGE);
					}
					return;
				}
				if (message.code === 'unauthorized') {
					this.player = null;
					this.#stop();
					this.closedMessage = message.message;
					return;
				}
				this.notice = { id: ++this.#notices, text: message.message };
				// The view may have moved on while the action was on its way
				// (but a refused reaction or a flood changed nothing).
				const refreshId = message.table_id ?? this.tableId;
				if (refreshId && message.code !== 'rate_limited' && message.code !== 'not_seated') {
					this.#send(refreshId, { type: 'refresh', table_id: refreshId }, false);
				}
				return;
			}
		}
	}

	#clearReaction(tableId: string, seat: number): void {
		const prev = this.reactionsByTable[tableId];
		if (!prev || !(seat in prev)) return;
		const rest = { ...prev };
		delete rest[seat];
		this.reactionsByTable = { ...this.reactionsByTable, [tableId]: rest };
	}

	#sitWhenReady(tableId: string, view: TableView): void {
		const auto = this.#autoSit[tableId];
		if (!auto) return;
		const hold = view.you.hold;
		if (view.you.seat !== null || !hold) {
			// Seated, or the hold is gone (it ran out, or was given up).
			delete this.#autoSit[tableId];
			return;
		}
		if (!hold.ready) return;
		delete this.#autoSit[tableId];
		const most = view.settings.max_buy_in;
		const amount = auto.buyIn ?? Math.min(most, this.balance ?? most);
		this.sitAt(tableId, hold.seat, amount);
	}

	#closeSocket(): void {
		if (this.#timer !== null) this.#clearTimer(this.#timer);
		this.#timer = null;
		const socket = this.#socket;
		this.#socket = null;
		if (socket) socket.close();
		this.connected = false;
		this.pendingByTable = {};
		this.retries = 0;
	}

	#load<T>(store: Storage | null, key: string, check: (value: unknown) => value is T): T | null {
		try {
			const value: unknown = JSON.parse(store?.getItem(key) ?? 'null');
			return check(value) ? value : null;
		} catch {
			return null;
		}
	}

	#save(store: Storage | null, key: string, value: unknown): void {
		try {
			store?.setItem(key, JSON.stringify(value));
		} catch {
			// Private windows may refuse; it then lasts only this page.
		}
	}

	#remove(store: Storage | null, key: string): void {
		try {
			store?.removeItem(key);
		} catch {
			// ignore
		}
	}
}

/** Scoped handle for one table inside a multi-table `NlConnection` (P13.4). */
class ScopedTableConnection implements TableConnection {
	#parent: NlConnection;
	#tableId: string;

	constructor(parent: NlConnection, tableId: string) {
		this.#parent = parent;
		this.#tableId = tableId;
	}

	get tableId() {
		return this.#tableId;
	}
	get view() {
		return this.#parent.views[this.#tableId] ?? null;
	}
	get log() {
		return this.#parent.logs[this.#tableId] ?? [];
	}
	get reactions() {
		return this.#parent.reactionsByTable[this.#tableId] ?? {};
	}
	get pending() {
		return Boolean(this.#parent.pendingByTable[this.#tableId]);
	}
	get connected() {
		return this.#parent.connected;
	}
	get status() {
		return this.#parent.status;
	}
	get clockOffset() {
		return this.#parent.clockOffset;
	}
	get balance() {
		return this.#parent.balance;
	}
	get signedIn() {
		return this.#parent.signedIn;
	}
	get relations() {
		return this.#parent.relations;
	}
	get madePrivate() {
		return this.#parent.madePrivate;
	}
	set madePrivate(value: string | null) {
		this.#parent.madePrivate = value;
	}
	act(action: ActionKind, amount?: number) {
		return this.#parent.actAt(this.#tableId, action, amount);
	}
	sitOut() {
		return this.#parent.sitOutAt(this.#tableId);
	}
	sitOutNextBb(enabled: boolean) {
		return this.#parent.sitOutNextBbAt(this.#tableId, enabled);
	}
	sitIn() {
		return this.#parent.sitInAt(this.#tableId);
	}
	rebuy(amount: number) {
		return this.#parent.rebuyAt(this.#tableId, amount);
	}
	setAutoRebuy(config: AutoRebuyConfig) {
		return this.#parent.setAutoRebuyAt(this.#tableId, config);
	}
	hostPause(paused: boolean) {
		return this.#parent.hostPauseAt(this.#tableId, paused);
	}
	hostBot(seat: number, bot: string | null) {
		return this.#parent.hostBotAt(this.#tableId, seat, bot);
	}
	hostKick(seat: number) {
		return this.#parent.hostKickAt(this.#tableId, seat);
	}
	runItTwiceVote(accept: boolean) {
		return this.#parent.runItTwiceVoteAt(this.#tableId, accept);
	}
	rabbitHunt() {
		return this.#parent.rabbitHuntAt(this.#tableId);
	}
	react(reaction: Reaction) {
		return this.#parent.reactAt(this.#tableId, reaction);
	}
	showCards() {
		return this.#parent.showCardsAt(this.#tableId);
	}
	muckCards() {
		return this.#parent.muckCardsAt(this.#tableId);
	}
	leave() {
		this.#parent.leaveTable(this.#tableId);
	}
	refill() {
		return this.#parent.refillAt(this.#tableId);
	}
	practice(bot: string | null = null, options: Omit<ExtendedPracticeRequest, 'bot'> = {}) {
		return this.#parent.practice(bot, options);
	}
	practiceSetup(request: ExtendedPracticeSetupRequest) {
		return this.#parent.practiceSetup(request);
	}
	holdSeat(seat: number) {
		return this.#parent.holdSeatAt(this.#tableId, seat);
	}
	sit(seat: number, buyIn: number) {
		return this.#parent.sitAt(this.#tableId, seat, buyIn);
	}
	giveUpHold(tid: string | null = this.#tableId) {
		return this.#parent.giveUpHold(tid);
	}
	takeSeat(tid: string, request?: SeatRequest) {
		return this.#parent.takeSeat(tid, request);
	}
	joinWaitlist(tid: string, invite?: string | null) {
		return this.#parent.joinWaitlist(tid, invite);
	}
	leaveWaitlist(tid: string) {
		return this.#parent.leaveWaitlist(tid);
	}
	watch(nextId: string) {
		this.#parent.replaceTable(this.#tableId, nextId);
	}
	relationOf(ref: string | null) {
		return this.#parent.relationOf(ref);
	}
	relate(seat: number, kind: RelationKind) {
		return this.#parent.relateAt(this.#tableId, seat, kind);
	}
	unrelate(ref: string) {
		return this.#parent.unrelate(ref);
	}
	report(seat: number, reason: ReportReason) {
		return this.#parent.reportAt(this.#tableId, seat, reason);
	}
	notify(text: string) {
		this.#parent.notify(text);
	}
	refreshBalance() {
		return this.#parent.refreshBalance();
	}
}
