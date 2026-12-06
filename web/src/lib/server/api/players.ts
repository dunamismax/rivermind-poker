/**
 * Anonymous players and their display handles (P4.1), ported from
 * `rivermind/server/players.py` (P4B.5a).
 *
 * A first visit makes a player with a random handle such as `Quiet Heron 42`.
 * {@link MemoryPlayers} keeps them for a server without a database, and
 * {@link DatabasePlayers} stores them in the `players` table.
 */
import { randomInt } from 'node:crypto';
import { and, eq, isNotNull, isNull, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { players } from '../db/schema.ts';
import { guestName, newPlayerId } from './auth.ts';
import { epochOf } from './time.ts';
import { handleAllowed } from './safety.ts';

export const ADJECTIVES = [
	'Amber', 'Arctic', 'Bold', 'Brave', 'Bright', 'Calm', 'Clever', 'Cosmic', 'Crimson', 'Daring',
	'Dusky', 'Eager', 'Fabled', 'Fierce', 'Gentle', 'Gilded', 'Golden', 'Grand', 'Happy', 'Hidden',
	'Humble', 'Iron', 'Jade', 'Jolly', 'Keen', 'Lucky', 'Lunar', 'Mellow', 'Merry', 'Misty',
	'Noble', 'Nimble', 'Patient', 'Plucky', 'Proud', 'Quick', 'Quiet', 'Rapid', 'Royal', 'Rustic',
	'Sharp', 'Silent', 'Silver', 'Sly', 'Solar', 'Steady', 'Stormy', 'Sunny', 'Swift', 'Tidy',
	'Valiant', 'Velvet', 'Vivid', 'Wandering', 'Wild', 'Wily', 'Wise', 'Witty', 'Young', 'Zesty'
] as const; // prettier-ignore
export const ANIMALS = [
	'Badger', 'Bear', 'Bison', 'Cobra', 'Condor', 'Coyote', 'Crane', 'Dolphin', 'Eagle', 'Falcon',
	'Ferret', 'Finch', 'Fox', 'Gecko', 'Gull', 'Hare', 'Hawk', 'Heron', 'Ibis', 'Jackal',
	'Jaguar', 'Kestrel', 'Koala', 'Lark', 'Lemur', 'Leopard', 'Lion', 'Lynx', 'Magpie', 'Marten',
	'Mink', 'Moose', 'Newt', 'Ocelot', 'Orca', 'Osprey', 'Otter', 'Owl', 'Panda', 'Panther',
	'Pelican', 'Puffin', 'Puma', 'Raven', 'Robin', 'Salmon', 'Seal', 'Shark', 'Sparrow', 'Stag',
	'Stoat', 'Swan', 'Tiger', 'Toucan', 'Trout', 'Turtle', 'Viper', 'Walrus', 'Wolf', 'Wren'
] as const; // prettier-ignore
const HANDLE_ATTEMPTS = 8;

/** A handle like `Quiet Heron 42`: one of 360,000, chosen with `node:crypto`, never a blocked word (P4.5). */
export function randomHandle(): string {
	for (;;) {
		const handle = `${ADJECTIVES[randomInt(ADJECTIVES.length)]} ${ANIMALS[randomInt(ANIMALS.length)]} ${randomInt(100)}`;
		if (handleAllowed(handle)) return handle;
	}
}

export interface PlayerRecord {
	readonly playerId: string;
	readonly handle: string;
	/** The username a player with an account chose, which is then their handle (P11.1). */
	readonly username?: string | null;
	/** When the username last changed, in seconds since the epoch (P11.1). */
	readonly usernameChangedAt?: number | null;
	/** Sessions issued before this, in whole seconds since the epoch, are refused (P11.1). */
	readonly sessionsAfter?: number | null;
	/** False when the account hid itself from leaderboards and others (P11.3); absent when shown. */
	readonly listed?: boolean;
	/** When a moderator suspended this player, in seconds since the epoch (P12.3). */
	readonly suspendedAt?: number | null;
}

/** What {@link PlayerStore.setUsername} did. */
export type UsernameResult = { ok: true; record: PlayerRecord } | { ok: false; reason: 'taken' };

export interface PlayerStore {
	/** A new player with a handle no one else has. */
	create(): Promise<PlayerRecord>;
	/** The player with this id, made with their Phase 3 guest handle if missing. */
	claim(playerId: string): Promise<PlayerRecord>;
	get(playerId: string): Promise<PlayerRecord | null>;
	/** Record a visit. */
	seen(playerId: string): Promise<void>;
	/**
	 * Give a player a new random handle, as moderation does for a reported one (P4.5).
	 * A chosen username goes with the old handle (P11.1).
	 */
	rename(playerId: string): Promise<PlayerRecord>;
	/**
	 * Make `username` the player's username and handle (P11.1), unless another player has
	 * it in any case. The caller checks the name and the cooldown.
	 */
	setUsername(playerId: string, username: string, now: number): Promise<UsernameResult>;
	/**
	 * Refuse every session issued up to `now`, this whole second included: signing out
	 * everywhere (P11.1). A session issued afterwards is issued no earlier than the next second.
	 */
	endSessions(playerId: string, now: number): Promise<void>;
	/** Show or hide the player on leaderboards and their profile to others (P11.3). */
	setListed(playerId: string, listed: boolean): Promise<PlayerRecord>;
	/** Suspend a player's account (P12.3). False if no active player has that id. */
	suspend(playerId: string, now: number): Promise<boolean>;
	/** Lift an account suspension (P12.3). False if the player is not suspended. */
	unsuspend(playerId: string): Promise<boolean>;
	/** The player whose username is `username`, whatever its case (P11.4), or null. */
	byUsername(username: string): Promise<PlayerRecord | null>;
	/**
	 * Mark a guest as asking to be deleted (P5D.11): from now on `get` does not find
	 * them, so no session opens as them, until `erase` removes them.
	 */
	markDeleted(playerId: string): Promise<void>;
	/** The guests marked deleted and not yet erased, as at start-up after a restart. */
	pendingDeletions(): Promise<string[]>;
	/**
	 * Remove a guest marked deleted. Their ledger goes with them, so every wallet left
	 * still adds up; their mutes, blocks, reports and suspension go too. Does nothing
	 * for a guest already erased.
	 */
	erase(playerId: string): Promise<void>;
}

/** Players for a server without a database: they last as long as the process. */
export class MemoryPlayers implements PlayerStore {
	private readonly byId = new Map<string, PlayerRecord>();
	private readonly handles = new Set<string>();
	/** Usernames in lower case. */
	private readonly usernames = new Set<string>();
	private readonly deleted = new Set<string>();

	private add(playerId: string, handle: string): PlayerRecord | null {
		if (this.handles.has(handle)) return null;
		const record = { playerId, handle };
		this.byId.set(playerId, record);
		this.handles.add(handle);
		return record;
	}

	async create(): Promise<PlayerRecord> {
		for (let i = 0; i < HANDLE_ATTEMPTS; i++) {
			const record = this.add(newPlayerId(), randomHandle());
			if (record) return record;
		}
		throw new Error('could not find a free handle');
	}

	async claim(playerId: string): Promise<PlayerRecord> {
		// A legacy guest who has since deleted themself starts again as someone new.
		if (this.deleted.has(playerId)) return this.create();
		const existing = this.byId.get(playerId);
		if (existing) return existing;
		let handle = guestName(playerId);
		if (this.handles.has(handle)) handle = `${handle} ${playerId.slice(2, 6)}`;
		const record = this.add(playerId, handle);
		if (!record) throw new Error(`handle ${handle} is taken`);
		return record;
	}

	async get(playerId: string): Promise<PlayerRecord | null> {
		return this.deleted.has(playerId) ? null : (this.byId.get(playerId) ?? null);
	}

	/** The handle of a known player, without waiting: for {@link MemorySafety}. */
	handleOf(playerId: string): string | null {
		return this.byId.get(playerId)?.handle ?? null;
	}

	async markDeleted(playerId: string): Promise<void> {
		if (this.byId.has(playerId)) this.deleted.add(playerId);
	}

	async pendingDeletions(): Promise<string[]> {
		return [...this.deleted].filter((id) => this.byId.has(id));
	}

	async erase(playerId: string): Promise<void> {
		const record = this.byId.get(playerId);
		if (!record || !this.deleted.has(playerId)) return;
		this.byId.delete(playerId);
		this.handles.delete(record.handle);
		if (record.username) this.usernames.delete(record.username.toLowerCase());
	}

	async seen(): Promise<void> {}

	async setUsername(playerId: string, username: string, now: number): Promise<UsernameResult> {
		const old = this.byId.get(playerId);
		if (!old) throw new Error(`unknown player ${playerId}`);
		const lower = username.toLowerCase();
		const mine = old.username?.toLowerCase() === lower;
		if (!mine && (this.usernames.has(lower) || this.handles.has(username))) {
			return { ok: false, reason: 'taken' };
		}
		this.handles.delete(old.handle);
		if (old.username) this.usernames.delete(old.username.toLowerCase());
		this.handles.add(username);
		this.usernames.add(lower);
		const record = { ...old, handle: username, username, usernameChangedAt: now };
		this.byId.set(playerId, record);
		return { ok: true, record };
	}

	async endSessions(playerId: string, now: number): Promise<void> {
		const old = this.byId.get(playerId);
		if (old) this.byId.set(playerId, { ...old, sessionsAfter: Math.floor(now) + 1 });
	}

	async setListed(playerId: string, listed: boolean): Promise<PlayerRecord> {
		const old = this.byId.get(playerId);
		if (!old) throw new Error(`unknown player ${playerId}`);
		const record: PlayerRecord = { ...old, listed: false };
		if (listed) delete (record as { listed?: boolean }).listed;
		this.byId.set(playerId, record);
		return record;
	}

	async suspend(playerId: string, now: number): Promise<boolean> {
		if (this.deleted.has(playerId)) return false;
		const old = this.byId.get(playerId);
		if (!old) return false;
		this.byId.set(playerId, { ...old, suspendedAt: now });
		return true;
	}

	async unsuspend(playerId: string): Promise<boolean> {
		if (this.deleted.has(playerId)) return false;
		const old = this.byId.get(playerId);
		if (!old || !old.suspendedAt) return false;
		const record = { ...old };
		delete (record as { suspendedAt?: number | null }).suspendedAt;
		this.byId.set(playerId, record);
		return true;
	}

	async byUsername(username: string): Promise<PlayerRecord | null> {
		const lower = username.toLowerCase();
		for (const record of this.byId.values()) {
			if (record.username?.toLowerCase() === lower && !this.deleted.has(record.playerId)) {
				return record;
			}
		}
		return null;
	}

	async rename(playerId: string): Promise<PlayerRecord> {
		const old = this.byId.get(playerId);
		if (!old) throw new Error(`unknown player ${playerId}`);
		for (let i = 0; i < HANDLE_ATTEMPTS; i++) {
			const handle = randomHandle();
			if (this.handles.has(handle)) continue;
			this.handles.delete(old.handle);
			if (old.username) this.usernames.delete(old.username.toLowerCase());
			this.handles.add(handle);
			const record = { ...old, handle, username: null };
			this.byId.set(playerId, record);
			return record;
		}
		throw new Error('could not find a free handle');
	}
}

/** Players in the `players` table. */
export class DatabasePlayers implements PlayerStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	private async insert(playerId: string, handle: string): Promise<boolean> {
		const inserted = await this.db
			.insert(players)
			.values({ id: playerId, handle })
			.onConflictDoNothing()
			.returning({ id: players.id });
		return inserted.length > 0;
	}

	async create(): Promise<PlayerRecord> {
		for (let i = 0; i < HANDLE_ATTEMPTS; i++) {
			const playerId = newPlayerId();
			const handle = randomHandle();
			if (await this.insert(playerId, handle)) return { playerId, handle };
		}
		throw new Error('could not find a free handle');
	}

	async claim(playerId: string): Promise<PlayerRecord> {
		const existing = await this.get(playerId);
		if (existing) return existing;
		// A legacy guest who has since deleted themself starts again as someone new.
		const gone = await this.db
			.select({ id: players.id })
			.from(players)
			.where(and(eq(players.id, playerId), isNotNull(players.deletedAt)));
		if (gone.length) return this.create();
		const handle = guestName(playerId);
		if (!(await this.insert(playerId, handle))) {
			await this.insert(playerId, `${handle} ${playerId.slice(2, 6)}`);
		}
		const record = await this.get(playerId);
		if (!record) throw new Error(`could not store player ${playerId}`);
		return record;
	}

	async get(playerId: string): Promise<PlayerRecord | null> {
		const rows = await this.db
			.select({
				handle: players.handle,
				username: players.username,
				usernameChangedAt: epochOf(players.usernameChangedAt),
				sessionsAfter: epochOf(players.sessionsAfter),
				listed: players.listed,
				suspendedAt: epochOf(players.suspendedAt)
			})
			.from(players)
			.where(and(eq(players.id, playerId), isNull(players.deletedAt)));
		if (!rows.length) return null;
		const row = rows[0];
		// A guest's record is just its id and handle; an account's carries what it set.
		return {
			playerId,
			handle: row.handle,
			...(row.username !== null && { username: row.username }),
			...(row.usernameChangedAt !== null && { usernameChangedAt: row.usernameChangedAt }),
			...(row.sessionsAfter !== null && { sessionsAfter: Math.floor(row.sessionsAfter) }),
			...(!row.listed && { listed: false }),
			...(row.suspendedAt !== null && { suspendedAt: row.suspendedAt })
		};
	}

	async setListed(playerId: string, listed: boolean): Promise<PlayerRecord> {
		await this.db.update(players).set({ listed }).where(eq(players.id, playerId));
		const record = await this.get(playerId);
		if (!record) throw new Error(`unknown player ${playerId}`);
		return record;
	}

	async suspend(playerId: string, now: number): Promise<boolean> {
		const updated = await this.db
			.update(players)
			.set({ suspendedAt: new Date(now * 1000) })
			.where(and(eq(players.id, playerId), isNull(players.deletedAt)))
			.returning({ id: players.id });
		return updated.length > 0;
	}

	async unsuspend(playerId: string): Promise<boolean> {
		const updated = await this.db
			.update(players)
			.set({ suspendedAt: null })
			.where(
				and(eq(players.id, playerId), isNull(players.deletedAt), isNotNull(players.suspendedAt))
			)
			.returning({ id: players.id });
		return updated.length > 0;
	}

	async byUsername(username: string): Promise<PlayerRecord | null> {
		const rows = await this.db
			.select({ id: players.id })
			.from(players)
			.where(and(sql`lower(${players.username}) = lower(${username})`, isNull(players.deletedAt)));
		return rows.length ? this.get(rows[0].id) : null;
	}

	async setUsername(playerId: string, username: string, now: number): Promise<UsernameResult> {
		const old = await this.get(playerId);
		if (!old) throw new Error(`unknown player ${playerId}`);
		try {
			await this.db
				.update(players)
				.set({ handle: username, username, usernameChangedAt: new Date(now * 1000) })
				.where(eq(players.id, playerId));
		} catch (error) {
			// Another player has the name, in some case (uq_players_username_lower), or as a handle.
			const failed = error as { code?: string; cause?: { code?: string } };
			if (failed.code === '23505' || failed.cause?.code === '23505') {
				return { ok: false, reason: 'taken' };
			}
			throw error;
		}
		return {
			ok: true,
			record: { ...old, handle: username, username, usernameChangedAt: now }
		};
	}

	async endSessions(playerId: string, now: number): Promise<void> {
		await this.db
			.update(players)
			.set({ sessionsAfter: new Date((Math.floor(now) + 1) * 1000) })
			.where(eq(players.id, playerId));
	}

	async markDeleted(playerId: string): Promise<void> {
		await this.db
			.update(players)
			.set({ deletedAt: sql`now()` })
			.where(and(eq(players.id, playerId), isNull(players.deletedAt)));
	}

	async pendingDeletions(): Promise<string[]> {
		const rows = await this.db
			.select({ id: players.id })
			.from(players)
			.where(isNotNull(players.deletedAt))
			.orderBy(players.deletedAt);
		return rows.map((r) => r.id);
	}

	async erase(playerId: string): Promise<void> {
		// ON DELETE CASCADE takes the ledger, reports, mutes, blocks and suspension in the
		// same statement, so a wallet and its entries go together.
		await this.db
			.delete(players)
			.where(and(eq(players.id, playerId), isNotNull(players.deletedAt)));
	}

	async seen(playerId: string): Promise<void> {
		await this.db
			.update(players)
			.set({ lastSeenAt: sql`now()` })
			.where(eq(players.id, playerId));
	}

	async rename(playerId: string): Promise<PlayerRecord> {
		if (!(await this.get(playerId))) throw new Error(`unknown player ${playerId}`);
		for (let i = 0; i < HANDLE_ATTEMPTS; i++) {
			const handle = randomHandle();
			const renamed = await this.db.transaction(async (tx) => {
				const taken = await tx
					.select({ id: players.id })
					.from(players)
					.where(eq(players.handle, handle));
				if (taken.length) return false;
				await tx.update(players).set({ handle, username: null }).where(eq(players.id, playerId));
				return true;
			});
			if (renamed) return { ...(await this.get(playerId))!, handle };
		}
		throw new Error('could not find a free handle');
	}
}
