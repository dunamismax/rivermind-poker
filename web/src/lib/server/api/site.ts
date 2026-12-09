/**
 * The site's players, wallets, safety records and hand histories, shared by
 * the HTTP API and, from P4B.5b, the table server and its sockets. It ports
 * the parts of `Server` in `rivermind/server/app.py` that need no running
 * table (P4B.5a).
 *
 * With a database every store is in PostgreSQL through Drizzle; without one
 * they live in memory for as long as the process, as `serve-nl` does.
 */
import {
	boardPage,
	MIN_HANDS,
	PERIOD_SECONDS,
	ranked,
	standings,
	UNLISTED,
	type Standing
} from './leaderboard.ts';
import { and, isNull, sql } from 'drizzle-orm';
import type { LeaderboardPeriod, LeaderboardRank, LeaderboardResponse } from '../../protocol-v2.ts';
import type { Database } from '../db/index.ts';
import { players as playersTable } from '../db/schema.ts';
import type * as p from '../../protocol-v2.ts';
import { BOT_LABELS, consoleLog } from '../table/runner.ts';
import {
	DatabaseAccounts,
	MemoryAccounts,
	usernameChangeAt,
	usernameProblem,
	type AccountStore
} from './accounts.ts';
import { publicRef, readSession, type Secret } from './auth.ts';
import type { Fetch, GoogleConfig } from './google.ts';
import { revokeAppleToken, type AppleConfig } from './apple.ts';
import { ClientCounts } from './clients.ts';
import { DatabaseClubs, MemoryClubs, type ClubStore } from './clubs.ts';
import { DatabaseDrillProgress, MemoryDrillProgress, type DrillProgressStore } from './drills.ts';
import { DatabaseFriends, MemoryFriends, type FriendStore } from './friends.ts';
import { DatabaseNotes, MemoryNotes, normalizePublicRef, type NoteStore } from './notes.ts';
import {
	DatabasePushStore,
	MemoryPushStore,
	Notifier,
	type ApnsSender,
	type PushStore,
	type WebPushSender
} from './push.ts';
import { DatabaseScheduledStore, MemoryScheduledStore, type ScheduledStore } from './scheduled.ts';
import {
	boardOrder,
	DatabaseTournaments,
	MemoryTournaments,
	trophiesOf,
	type TournamentStore,
	type TournamentTotals
} from './tournaments.ts';
import { DatabaseHands, MemoryHands, type HandArchive } from './hands.ts';
import {
	DatabasePlayers,
	MemoryPlayers,
	type PlayerRecord,
	type PlayerStore,
	type UsernameResult
} from './players.ts';
import {
	addressTag,
	DatabaseSafety,
	DEFAULT_LIMITS,
	Limiters,
	MemorySafety,
	type Limits,
	type Relation,
	type RelationKind,
	type SafetyStore
} from './safety.ts';
import { wallClock } from './time.ts';
import { DatabaseWallet, MemoryWallet, type Wallet } from './wallet.ts';

/** The labels of the bots the site can offer, by kind. */
export { BOT_LABELS };
/** The bots every server runs, in the order offered. */
export const SIMPLE_BOTS: readonly string[] = ['random', 'calling_station', 'heuristic'];

/** A trained bot this server has loaded: the table sizes it plays and the model behind it (P5.7a). */
export interface TrainedBot {
	seats: readonly number[];
	/** The heads-up model, which pages before P5.7's six seats read. */
	champion: p.BotChampion;
	/** Each format's model with the table sizes it plays, when there is more than one. */
	champions?: readonly p.BotChampion[];
}
/** Table sizes as a reader says them: "2", "2 or 6", "2 to 6". */
export function sizes(seats: readonly number[]): string {
	if (seats.length <= 2) return seats.join(' or ');
	const run = seats.every((n, i) => i === 0 || n === seats[i - 1] + 1);
	return run ? `${seats[0]} to ${seats[seats.length - 1]}` : seats.join(', ');
}

export const STAKES: readonly (readonly [small: number, big: number])[] = [
	[25, 50],
	[50, 100],
	[100, 200],
	[500, 1000]
];
/** 100 big blinds of the practice blinds, given again whenever the guest runs out. */
export const PRACTICE_STACK = 10_000;
export const PRACTICE_BLINDS = [50, 100] as const;
/**
 * The oldest build of the iPhone app (`CFBundleVersion`) this server serves, sent in
 * `GET /api/config` (P5D.11). Raise it only when a change has to break older builds,
 * and drop their recorded sessions in `app-sessions/` with it. Build 12 is the 1.0.0
 * TestFlight release (D-34, P5D.17); the pre-release builds before it were retired with it.
 */
export const OLDEST_APP_BUILD = 12;

/** How long a leaderboard's standings are kept before they are worked out again (P11.3), in seconds. */
export const BOARD_SECONDS = 60;

/** Default bounds for the site's in-memory player, address and relation caches (P12.3). */
export const KNOWN_MAX = 10_000;
export const KNOWN_TTL_SECONDS = 30 * 60;
export const ADDRESSES_MAX = 10_000;
export const ADDRESSES_TTL_SECONDS = 24 * 3600;
export const RELATED_MAX = 5_000;
export const RELATED_TTL_SECONDS = 30 * 60;

export interface SiteCacheBounds {
	knownMax?: number;
	knownTtlSeconds?: number;
	addressesMax?: number;
	addressesTtlSeconds?: number;
	relatedMax?: number;
	relatedTtlSeconds?: number;
}

/**
 * A `Map` with both an LRU entry cap and a per-entry TTL measured in seconds on `clock`
 * (P12.3). Reads refresh LRU order without extending the write TTL, so stale entries expire
 * even under steady reads while hot entries stay ahead of eviction.
 */
export class BoundedMap<K, V> extends Map<K, V> {
	readonly maxSize: number;
	readonly ttlSeconds: number;
	private readonly clock: () => number;
	/** Keys in ascending write-time order, so expired entries sit at the front. */
	private readonly written = new Map<K, number>();

	constructor(maxSize: number, ttlSeconds: number, clock: () => number) {
		super();
		if (!Number.isSafeInteger(maxSize) || maxSize < 0) {
			throw new RangeError(`maxSize must be a non-negative integer, not ${maxSize}`);
		}
		if (!Number.isFinite(ttlSeconds) || ttlSeconds <= 0) {
			throw new RangeError(`ttlSeconds must be positive, not ${ttlSeconds}`);
		}
		this.maxSize = maxSize;
		this.ttlSeconds = ttlSeconds;
		this.clock = clock;
	}

	private isExpired(key: K, now: number): boolean {
		const at = this.written.get(key);
		return at !== undefined && now - at >= this.ttlSeconds;
	}

	/** Drop every entry whose TTL has elapsed; returns how many were removed. */
	prune(): number {
		const now = this.clock();
		let removed = 0;
		for (const [key, at] of this.written) {
			if (now - at < this.ttlSeconds) break;
			this.written.delete(key);
			super.delete(key);
			removed += 1;
		}
		return removed;
	}

	override has(key: K): boolean {
		if (!super.has(key)) return false;
		if (this.isExpired(key, this.clock())) {
			this.delete(key);
			return false;
		}
		return true;
	}

	override get(key: K): V | undefined {
		if (!super.has(key)) return undefined;
		if (this.isExpired(key, this.clock())) {
			this.delete(key);
			return undefined;
		}
		const value = super.get(key)!;
		super.delete(key);
		super.set(key, value);
		return value;
	}

	override set(key: K, value: V): this {
		this.prune();
		if (this.maxSize === 0) return this;
		const now = this.clock();
		super.delete(key);
		super.set(key, value);
		this.written.delete(key);
		this.written.set(key, now);
		while (super.size > this.maxSize) {
			const oldest = super.keys().next();
			if (oldest.done) break;
			super.delete(oldest.value);
			this.written.delete(oldest.value);
		}
		return this;
	}

	override delete(key: K): boolean {
		this.written.delete(key);
		return super.delete(key);
	}

	override clear(): void {
		this.written.clear();
		super.clear();
	}
}

export interface SiteOptions {
	/** Signs session cookies. Keep it private and stable: changing it signs everyone out. */
	secret: Secret;
	/** With a database every store is in PostgreSQL; without one, in memory. */
	db?: Database | null;
	players?: PlayerStore;
	/** Accounts linked to players (P11.1). */
	accounts?: AccountStore;
	/** The Google client people sign in with (P11.1); without one the site offers no sign-in. */
	google?: GoogleConfig | null;
	/** The app's Sign in with Apple (D-42); without it the app offers only Google. */
	apple?: AppleConfig | null;
	/** How the site reaches Apple to revoke a deleted account's sign-in (tests replace it). */
	fetch?: Fetch;
	wallet?: Wallet;
	safety?: SafetyStore;
	hands?: HandArchive;
	/** Friendships between accounts (P11.4). */
	friends?: FriendStore;
	/** Private player notes and color tags (P14.2). */
	notes?: NoteStore;
	/** Strategy drill mastery & spaced repetition progress (P15.3). */
	drills?: DrillProgressStore;
	/** Play-money Home-Game Clubs (P14.3). */
	clubs?: ClubStore;
	/** People's tournament finishes (P11.6). */
	tournaments?: TournamentStore;
	/** Recurring scheduled play-money MTTs (P16.2). */
	scheduled?: ScheduledStore;
	/** Push notifications (P11.5): where they are kept and how they are sent; none by default. */
	push?: { store?: PushStore; web?: WebPushSender | null; apns?: ApnsSender | null };
	/** The app's rate limits; {@link DEFAULT_LIMITS} unless tests turn them off with `UNLIMITED`. */
	limits?: Readonly<Limits>;
	/** The bot kinds offered, in order; the simple bots, then the trained ones, by default. */
	bots?: readonly string[];
	/** The trained bots among them, by kind. */
	trained?: Readonly<Record<string, TrainedBot>>;
	practiceStack?: number;
	/** The oldest app build served; {@link OLDEST_APP_BUILD} unless a test says otherwise. */
	oldestAppBuild?: number;
	/** The wall clock in seconds since the epoch. */
	clock?: () => number;
	/** Optional LRU/TTL overrides for the in-memory caches (P12.3). */
	cache?: SiteCacheBounds;
}

export class Site {
	readonly secret: Secret;
	readonly players: PlayerStore;
	readonly accounts: AccountStore;
	readonly google: GoogleConfig | null;
	readonly apple: AppleConfig | null;
	private readonly fetch: Fetch;
	readonly wallet: Wallet;
	readonly safety: SafetyStore;
	readonly hands: HandArchive;
	readonly friends: FriendStore;
	readonly notes: NoteStore;
	readonly drills: DrillProgressStore;
	readonly clubs: ClubStore;
	readonly tournaments: TournamentStore;
	readonly memoryTournaments: MemoryTournaments | null;
	readonly scheduled: ScheduledStore;
	private readonly db: Database | null;
	/** Push notifications (P11.5); sends nothing without a Web Push or APNs sender. */
	readonly push: Notifier;
	/** The in-memory archive, when there is no database: tables add their hands to it. */
	readonly memoryHands: MemoryHands | null;
	readonly limiters: Limiters;
	readonly bots: readonly string[];
	readonly trained: Readonly<Record<string, TrainedBot>>;
	readonly practiceStack: number;
	readonly oldestAppBuild: number | null;
	readonly clock: () => number;
	/** What sites and apps did, by kind of client and nothing else (P5D.11, for P7.1). */
	readonly counts = new ClientCounts();
	/** Player id -> a keyed hash of the address they last came from (P4.5), bounded by LRU/TTL (P12.3). */
	readonly addresses: BoundedMap<string, string>;
	/** Player id -> the people they muted or blocked, by id, loaded on first use and bounded (P12.3). */
	private readonly related: BoundedMap<string, Map<string, Relation>>;
	/** Cached player records, bounded by LRU/TTL and invalidated by {@link forget} on moderation rename (P12.3). */
	private readonly known: BoundedMap<string, PlayerRecord>;
	/** Each leaderboard period's standings, and when they were worked out (P11.3). */
	private readonly boards = new Map<LeaderboardPeriod, { at: number; found: Standing[] }>();
	/** Each tournament leaderboard period's standings, cached for {@link BOARD_SECONDS} (P15.2). */
	private readonly tournamentBoards = new Map<
		LeaderboardPeriod,
		{
			at: number;
			found: {
				playerId: string;
				name: string;
				played: number;
				wins: number;
				cashes: number;
				net: number;
			}[];
		}
	>();

	constructor(options: SiteOptions) {
		const practiceStack = options.practiceStack ?? PRACTICE_STACK;
		if (!Number.isSafeInteger(practiceStack) || practiceStack < PRACTICE_BLINDS[1]) {
			throw new RangeError(
				`a practice stack is a whole number of chips, at least ${PRACTICE_BLINDS[1]}`
			);
		}
		const db = options.db ?? null;
		this.db = db;
		this.secret = options.secret;
		const memoryPlayers = db ? null : new MemoryPlayers();
		this.players = options.players ?? (db ? new DatabasePlayers(db) : memoryPlayers!);
		const clock = options.clock ?? wallClock;
		const cache = options.cache ?? {};
		this.addresses = new BoundedMap(
			cache.addressesMax ?? ADDRESSES_MAX,
			cache.addressesTtlSeconds ?? ADDRESSES_TTL_SECONDS,
			clock
		);
		this.related = new BoundedMap(
			cache.relatedMax ?? RELATED_MAX,
			cache.relatedTtlSeconds ?? RELATED_TTL_SECONDS,
			clock
		);
		this.known = new BoundedMap(
			cache.knownMax ?? KNOWN_MAX,
			cache.knownTtlSeconds ?? KNOWN_TTL_SECONDS,
			clock
		);
		this.accounts = options.accounts ?? (db ? new DatabaseAccounts(db) : new MemoryAccounts(clock));
		this.google = options.google ?? null;
		this.apple = options.apple ?? null;
		this.fetch = options.fetch ?? ((input, init) => globalThis.fetch(input, init));
		this.wallet = options.wallet ?? (db ? new DatabaseWallet(db) : new MemoryWallet(clock));
		this.safety =
			options.safety ??
			(db
				? new DatabaseSafety(db)
				: new MemorySafety((id) => this.known.get(id)?.handle ?? memoryPlayers?.handleOf(id)));
		this.memoryHands = options.hands || db ? null : new MemoryHands();
		this.hands = options.hands ?? (db ? new DatabaseHands(db) : this.memoryHands!);
		this.friends = options.friends ?? (db ? new DatabaseFriends(db) : new MemoryFriends());
		this.notes = options.notes ?? (db ? new DatabaseNotes(db) : new MemoryNotes());
		this.drills =
			options.drills ?? (db ? new DatabaseDrillProgress(db) : new MemoryDrillProgress());
		this.clubs = options.clubs ?? (db ? new DatabaseClubs(db) : new MemoryClubs());
		this.memoryTournaments = options.tournaments || db ? null : new MemoryTournaments();
		this.tournaments =
			options.tournaments ?? (db ? new DatabaseTournaments(db) : this.memoryTournaments!);
		this.scheduled =
			options.scheduled ?? (db ? new DatabaseScheduledStore(db) : new MemoryScheduledStore());
		this.push = new Notifier(
			options.push?.store ?? (db ? new DatabasePushStore(db) : new MemoryPushStore()),
			{ web: options.push?.web ?? null, apns: options.push?.apns ?? null },
			clock,
			consoleLog
		);
		this.limiters = new Limiters(options.limits ?? DEFAULT_LIMITS);
		this.trained = options.trained ?? {};
		this.bots = options.bots ?? [...SIMPLE_BOTS, ...Object.keys(this.trained)];
		this.practiceStack = practiceStack;
		this.oldestAppBuild = options.oldestAppBuild ?? null;
		this.clock = clock;
	}

	/** Whether a bot of `kind` plays tables of `seats`: a trained bot plays only its format's size. */
	botPlays(kind: string, seats: number): boolean {
		return !Object.hasOwn(this.trained, kind) || this.trained[kind].seats.includes(seats);
	}

	/** The bots offered, as `GET /api/config` lists them. */
	botOptions(): p.BotOption[] {
		return this.bots.map((kind) => {
			const option: p.BotOption = { kind, label: BOT_LABELS[kind] ?? kind };
			if (Object.hasOwn(this.trained, kind)) {
				option.seats = [...this.trained[kind].seats];
				option.champion = this.trained[kind].champion;
				const champions = this.trained[kind].champions;
				if (champions) option.champions = champions.map((c) => ({ ...c }));
			}
			return option;
		});
	}

	/** The stored player with this id. */
	async player(playerId: string): Promise<PlayerRecord | null> {
		let record = this.known.get(playerId) ?? null;
		if (!record) {
			record = await this.players.get(playerId);
			if (record) this.known.set(playerId, record);
		}
		return record;
	}

	/** Cache a newly created or claimed player record in the bounded player cache. */
	remember(record: PlayerRecord): void {
		this.known.set(record.playerId, record);
	}

	/**
	 * Resolve a player by their 16-char hex public reference (`publicRef(playerId)`),
	 * checking the in-memory player cache first and PostgreSQL when backed by a database (P14.2).
	 */
	async playerByRef(ref: string): Promise<PlayerRecord | null> {
		const target = normalizePublicRef(ref);
		for (const record of this.known.values()) {
			if (publicRef(record.playerId) === target) {
				return this.player(record.playerId);
			}
		}
		if (this.db !== null) {
			const rows = await this.db
				.select({ id: playersTable.id })
				.from(playersTable)
				.where(
					and(
						isNull(playersTable.deletedAt),
						sql`left(encode(sha256(convert_to('ref:' || ${playersTable.id}, 'UTF8')), 'hex'), 16) = ${target}`
					)
				)
				.limit(1);
			if (rows.length) return this.player(rows[0].id);
		}
		return null;
	}

	/**
	 * Drop a player's cached record and leaderboard snapshots so the next lookup reloads
	 * their current handle/username from the store (P12.3, called on moderation rename).
	 */
	forget(playerId: string): void {
		this.known.delete(playerId);
		this.boards.clear();
		this.tournamentBoards.clear();
	}

	/** Clear cached tournament leaderboard standings (e.g. after a tournament ends, P15.2). */
	invalidateTournamentBoard(): void {
		this.tournamentBoards.clear();
	}

	/** Current entry counts of the bounded in-memory caches, after pruning expired items. */
	cacheSizes(): { known: number; addresses: number; related: number } {
		this.known.prune();
		this.addresses.prune();
		this.related.prune();
		return {
			known: this.known.size,
			addresses: this.addresses.size,
			related: this.related.size
		};
	}

	/** The player a genuine, unexpired session cookie belongs to, and when it was issued. */
	async sessionPlayer(
		cookie: string | null | undefined
	): Promise<{ player: PlayerRecord; issued: number } | null> {
		const session = readSession(this.secret, cookie, this.clock());
		if (!session) return null;
		const player = await this.player(session.playerId);
		if (!player) return null;
		// Signing out everywhere ends every session issued before it (P11.1).
		if (player.sessionsAfter && session.issued < player.sessionsAfter) return null;
		return { player, issued: session.issued };
	}

	/** The sign-in providers this server offers (P11.1), as `GET /api/config` lists them. */
	signInProviders(): ('google' | 'apple')[] {
		const offered: ('google' | 'apple')[] = [];
		if (this.google) offered.push('google');
		if (this.apple) offered.push('apple');
		return offered;
	}

	/**
	 * Choose or change a player's username (P11.1): refused with the reason the person
	 * is shown when the name is not allowed, during the cooldown after a change (except
	 * for a change of case alone), or when someone else has it.
	 */
	async setUsername(
		player: PlayerRecord,
		username: string
	): Promise<UsernameResult | { ok: false; reason: 'invalid' | 'cooldown'; message: string }> {
		const problem = usernameProblem(username);
		if (problem) return { ok: false, reason: 'invalid', message: problem };
		const now = this.clock();
		const caseOnly = player.username?.toLowerCase() === username.toLowerCase();
		if (player.username === username) return { ok: true, record: player };
		const wait = usernameChangeAt(player.usernameChangedAt, now);
		if (wait !== null && !caseOnly) {
			const days = Math.ceil((wait - now) / 86400);
			return {
				ok: false,
				reason: 'cooldown',
				message: `You can change your username again in ${days} day${days === 1 ? '' : 's'}.`
			};
		}
		const result = await this.players.setUsername(
			player.playerId,
			username,
			caseOnly ? (player.usernameChangedAt ?? now) : now
		);
		if (result.ok) {
			this.known.set(player.playerId, result.record);
			this.boards.clear();
			this.tournamentBoards.clear();
		}
		return result;
	}

	/** Show or hide an account on the leaderboards and its profile to others (P11.3). */
	async setListed(player: PlayerRecord, listed: boolean): Promise<PlayerRecord> {
		const record = await this.players.setListed(player.playerId, listed);
		this.known.set(player.playerId, record);
		this.boards.clear();
		this.tournamentBoards.clear();
		return record;
	}

	/** Why a player could never be listed, whatever they played (P11.3), or null. */
	async unlistedBecause(player: PlayerRecord): Promise<string | null> {
		if (!(await this.accounts.of(player.playerId))) return UNLISTED.guest;
		if (!player.username) return UNLISTED.username;
		if (player.listed === false) return UNLISTED.hidden;
		return null;
	}

	/**
	 * A page of a leaderboard (P11.3), and where `viewer` stands on it. A board is worked
	 * out at most once every {@link BOARD_SECONDS} for everyone; the viewer's own figures are fresh.
	 */
	async leaderboard(
		viewer: PlayerRecord,
		period: LeaderboardPeriod,
		rank: LeaderboardRank,
		page: number
	): Promise<LeaderboardResponse> {
		const now = this.clock();
		const seconds = PERIOD_SECONDS[period];
		const since = seconds === null ? null : now - seconds;
		let cached = this.boards.get(period);
		if (!cached || now - cached.at >= BOARD_SECONDS) {
			const groups = await this.hands.totals(since);
			const names = new Map<string, string>();
			for (const group of groups) {
				if (names.has(group.playerId)) continue;
				if (group.name !== null) {
					names.set(group.playerId, group.name);
					continue;
				}
				const record = await this.player(group.playerId);
				if (record?.username && record.listed !== false) names.set(group.playerId, record.username);
			}
			cached = { at: now, found: standings(groups, names) };
			this.boards.set(period, cached);
		}
		const board = ranked(cached.found, rank, MIN_HANDS[period]);
		const [mine] = standings(
			await this.hands.totals(since, viewer.playerId),
			new Map([[viewer.playerId, viewer.handle]])
		);
		return boardPage(board, {
			period,
			rank,
			page,
			viewer: viewer.playerId,
			mine: mine ?? null,
			barred: await this.unlistedBecause(viewer)
		});
	}

	/** A player's tournament finishes and record (P11.6). */
	async tournamentHistory(playerId: string): Promise<p.TournamentHistoryResponse> {
		const [mine] = await this.tournaments.totals(null, playerId);
		return {
			results: await this.tournaments.history(playerId),
			trophies: trophiesOf(mine ?? null)
		};
	}

	/**
	 * The tournament leaderboard (P11.6, cached for {@link BOARD_SECONDS} in P15.2): accounts
	 * with a username that have not hidden themselves, by prizes less entries over the period,
	 * then wins; the first 50.
	 */
	async tournamentBoard(
		viewer: PlayerRecord,
		period: LeaderboardPeriod
	): Promise<p.TournamentBoardResponse> {
		const now = this.clock();
		const seconds = PERIOD_SECONDS[period];
		const since = seconds === null ? null : now - seconds;
		let cached = this.tournamentBoards.get(period);
		if (!cached || now - cached.at >= BOARD_SECONDS) {
			const all = (await this.tournaments.totals(since)).sort(boardOrder);
			const found: {
				playerId: string;
				name: string;
				played: number;
				wins: number;
				cashes: number;
				net: number;
			}[] = [];
			for (const totals of all as TournamentTotals[]) {
				if (found.length >= 50) break;
				let name = totals.name ?? null;
				if (name === null) {
					const record = await this.player(totals.playerId);
					if (!record?.username || record.listed === false) continue;
					name = record.username;
				}
				const trophies = trophiesOf(totals);
				found.push({
					playerId: totals.playerId,
					name,
					played: trophies.played,
					wins: trophies.wins,
					cashes: trophies.cashes,
					net: trophies.net
				});
			}
			cached = { at: now, found };
			this.tournamentBoards.set(period, cached);
		}
		const entries: p.TournamentBoardEntry[] = cached.found.map((entry, idx) => ({
			rank: idx + 1,
			name: entry.name,
			played: entry.played,
			wins: entry.wins,
			cashes: entry.cashes,
			net: entry.net,
			you: entry.playerId === viewer.playerId
		}));
		return { period, entries, listed: (await this.unlistedBecause(viewer)) === null };
	}

	/** End every session of a player, on every device (P11.1). */
	async endSessions(playerId: string): Promise<void> {
		await this.players.endSessions(playerId, this.clock());
		this.known.delete(playerId);
	}

	/**
	 * Mark a guest as deleted (P5D.11): from now on no session or socket opens as them.
	 * Their data stays until {@link erase}, once their chips are back from every table.
	 */
	async markDeleted(playerId: string): Promise<void> {
		await this.players.markDeleted(playerId);
		const held = await this.accounts.token(playerId);
		// An account's identity can sign in afresh at once, as someone new (P11.1).
		await this.accounts.unlink(playerId);
		if (held?.provider === 'apple') await this.revokeApple(held.token);
		this.known.delete(playerId);
	}

	/**
	 * Revoke a deleted Apple account's sign-in, as Apple asks (D-42). A failure is logged and
	 * leaves the deletion done: the account and its link are gone either way.
	 */
	private async revokeApple(token: string): Promise<void> {
		if (!this.apple) return;
		try {
			await revokeAppleToken(this.apple, this.fetch, token, this.clock());
		} catch (error) {
			console.warn(
				`Revoking a deleted account's Apple sign-in failed: ${error instanceof Error ? error.message : 'error'}`
			);
		}
	}

	/**
	 * Remove a deleted guest and their data (P5D.11), in an order that can be repeated
	 * from the start after a crash part-way: their seats in stored hands become
	 * the anonymous `DELETED_PLAYER`, then the signals that name them go, and last their row,
	 * with their wallet and ledger, reports, mutes, blocks and suspension.
	 */
	async erase(playerId: string): Promise<void> {
		await this.hands.anonymize(playerId);
		await this.safety.erase(playerId);
		await this.friends.erase(playerId);
		await this.notes.erase(playerId);
		await this.drills.erase(playerId);
		await this.clubs.erase(playerId);
		await this.tournaments.erase(playerId);
		await this.push.store.erase(playerId);
		await this.wallet.erase(playerId);
		await this.players.erase(playerId);
		this.known.delete(playerId);
		this.boards.clear();
		this.tournamentBoards.clear();
		this.addresses.delete(playerId);
		this.related.delete(playerId);
		this.push.forget(playerId);
		for (const mine of this.related.values()) mine.delete(playerId);
	}

	/** Remember a keyed hash of the address a player came from, for collusion signals. */
	noteAddress(playerId: string, address: string): void {
		this.addresses.set(playerId, addressTag(this.secret, address));
	}

	/** Everyone the player muted or blocked, by id, in the order they did it. */
	async relationsOf(playerId: string): Promise<Map<string, Relation>> {
		let mine = this.related.get(playerId);
		if (!mine) {
			const listed = await this.safety.relations(playerId);
			mine = new Map(listed.map((r) => [r.targetId, r]));
			this.related.set(playerId, mine);
		}
		return mine;
	}

	/** The relations already loaded for a player, without waiting: for filtering reactions. */
	loadedRelations(playerId: string): ReadonlyMap<string, Relation> | undefined {
		return this.related.get(playerId);
	}

	async setRelation(playerId: string, target: PlayerRecord, kind: RelationKind): Promise<void> {
		await this.safety.setRelation(playerId, target.playerId, kind);
		// A block ends a friendship, and any request either way (P11.4).
		if (kind === 'block') await this.friends.remove(playerId, target.playerId);
		const mine = await this.relationsOf(playerId);
		// A changed relation keeps its place, as a dict entry does.
		mine.set(target.playerId, { targetId: target.playerId, handle: target.handle, kind });
	}

	/** Unmute or unblock the player with public reference `ref`. False if there was none. */
	async removeRelation(playerId: string, ref: string): Promise<boolean> {
		const mine = await this.relationsOf(playerId);
		for (const targetId of mine.keys()) {
			if (publicRef(targetId) === ref) {
				await this.safety.removeRelation(playerId, targetId);
				mine.delete(targetId);
				return true;
			}
		}
		return false;
	}
}
