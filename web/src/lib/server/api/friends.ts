/**
 * Friends (P11.4): requests by username between accounts, accepted or declined by the
 * one asked, and removed by either. One friendship per pair, whoever asked first; a
 * request to someone who already asked you accepts theirs. A block between two people
 * ends their friendship and refuses a new request either way (P4.5).
 */
import { and, eq, or, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { friendships } from '../db/schema.ts';
import { epochOf } from './time.ts';

/** At most this many friends and requests either way, per player. */
export const MAX_FRIENDS = 200;
export const MAX_PENDING = 50;

export type FriendStatus = 'friends' | 'incoming' | 'outgoing';

/** One of a player's friendships, from their side. */
export interface FriendLink {
	otherId: string;
	status: FriendStatus;
	/** When it was asked for, or when it was accepted for friends, in seconds since the epoch. */
	since: number;
}

/** What a request did. */
export type RequestOutcome = 'sent' | 'accepted' | 'already' | 'full';

export interface FriendStore {
	/** Every friendship of the player's, newest first. */
	links(playerId: string): Promise<FriendLink[]>;
	/** How the two stand, from `playerId`'s side, or null when they are not linked. */
	between(playerId: string, otherId: string): Promise<FriendStatus | null>;
	/** Ask `otherId` to be friends, or accept their request; the caller checks who may. */
	request(playerId: string, otherId: string, now: number): Promise<RequestOutcome>;
	/** Accept `otherId`'s request; false when there is none. */
	accept(playerId: string, otherId: string, now: number): Promise<boolean>;
	/** Decline, cancel or unfriend: whatever links the two goes. False when nothing did. */
	remove(playerId: string, otherId: string): Promise<boolean>;
	/** Everything of the player's, for {@link Site.erase}. */
	erase(playerId: string): Promise<void>;
}

function countOf(links: readonly FriendLink[]) {
	return {
		friends: links.filter((l) => l.status === 'friends').length,
		outgoing: links.filter((l) => l.status === 'outgoing').length,
		incoming: links.filter((l) => l.status === 'incoming').length
	};
}

/** Whether a new request from someone with `from` links to someone with `to` would overfill either. */
function full(from: readonly FriendLink[], to: readonly FriendLink[]): boolean {
	const a = countOf(from);
	const b = countOf(to);
	return (
		a.friends >= MAX_FRIENDS ||
		b.friends >= MAX_FRIENDS ||
		a.outgoing >= MAX_PENDING ||
		b.incoming >= MAX_PENDING
	);
}

interface Row {
	requester: string;
	addressee: string;
	accepted: boolean;
	created: number;
	acceptedAt: number | null;
}

function linkOf(row: Row, playerId: string): FriendLink {
	const mine = row.requester === playerId;
	return {
		otherId: mine ? row.addressee : row.requester,
		status: row.accepted ? 'friends' : mine ? 'outgoing' : 'incoming',
		since: row.acceptedAt ?? row.created
	};
}

/** Friendships for a server without a database. */
export class MemoryFriends implements FriendStore {
	private readonly rows: Row[] = [];

	private find(a: string, b: string): Row | undefined {
		return this.rows.find(
			(r) => (r.requester === a && r.addressee === b) || (r.requester === b && r.addressee === a)
		);
	}

	async links(playerId: string): Promise<FriendLink[]> {
		return this.rows
			.filter((r) => r.requester === playerId || r.addressee === playerId)
			.map((r) => linkOf(r, playerId))
			.sort((a, b) => b.since - a.since);
	}

	async between(playerId: string, otherId: string): Promise<FriendStatus | null> {
		const row = this.find(playerId, otherId);
		return row ? linkOf(row, playerId).status : null;
	}

	async request(playerId: string, otherId: string, now: number): Promise<RequestOutcome> {
		const row = this.find(playerId, otherId);
		if (row) {
			if (row.accepted || row.requester === playerId) return 'already';
			row.accepted = true;
			row.acceptedAt = now;
			return 'accepted';
		}
		if (full(await this.links(playerId), await this.links(otherId))) return 'full';
		this.rows.push({
			requester: playerId,
			addressee: otherId,
			accepted: false,
			created: now,
			acceptedAt: null
		});
		return 'sent';
	}

	async accept(playerId: string, otherId: string, now: number): Promise<boolean> {
		const row = this.find(playerId, otherId);
		if (!row || row.accepted || row.addressee !== playerId) return false;
		row.accepted = true;
		row.acceptedAt = now;
		return true;
	}

	async remove(playerId: string, otherId: string): Promise<boolean> {
		const row = this.find(playerId, otherId);
		if (!row) return false;
		this.rows.splice(this.rows.indexOf(row), 1);
		return true;
	}

	async erase(playerId: string): Promise<void> {
		for (let i = this.rows.length - 1; i >= 0; i--) {
			const r = this.rows[i];
			if (r.requester === playerId || r.addressee === playerId) this.rows.splice(i, 1);
		}
	}
}

/** Friendships in PostgreSQL (`friendships`). */
export class DatabaseFriends implements FriendStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	private pair(a: string, b: string) {
		return or(
			and(eq(friendships.requesterId, a), eq(friendships.addresseeId, b)),
			and(eq(friendships.requesterId, b), eq(friendships.addresseeId, a))
		);
	}

	private async rowsOf(where: ReturnType<typeof or>): Promise<Row[]> {
		const rows = await this.db
			.select({
				requester: friendships.requesterId,
				addressee: friendships.addresseeId,
				status: friendships.status,
				created: epochOf(friendships.createdAt),
				acceptedAt: epochOf(friendships.acceptedAt)
			})
			.from(friendships)
			.where(where);
		return rows.map((r) => ({
			requester: r.requester,
			addressee: r.addressee,
			accepted: r.status === 'accepted',
			created: r.created ?? 0,
			acceptedAt: r.acceptedAt
		}));
	}

	async links(playerId: string): Promise<FriendLink[]> {
		const rows = await this.rowsOf(
			or(eq(friendships.requesterId, playerId), eq(friendships.addresseeId, playerId))
		);
		return rows.map((r) => linkOf(r, playerId)).sort((a, b) => b.since - a.since);
	}

	async between(playerId: string, otherId: string): Promise<FriendStatus | null> {
		const [row] = await this.rowsOf(this.pair(playerId, otherId));
		return row ? linkOf(row, playerId).status : null;
	}

	async request(playerId: string, otherId: string, now: number): Promise<RequestOutcome> {
		const [row] = await this.rowsOf(this.pair(playerId, otherId));
		if (row) {
			if (row.accepted || row.requester === playerId) return 'already';
			return (await this.accept(playerId, otherId, now)) ? 'accepted' : 'already';
		}
		if (full(await this.links(playerId), await this.links(otherId))) return 'full';
		const inserted = await this.db.execute(sql`
			INSERT INTO friendships (requester_id, addressee_id, status, created_at)
			VALUES (${playerId}, ${otherId}, 'pending', to_timestamp(${now}))
			ON CONFLICT DO NOTHING RETURNING requester_id
		`);
		// Asked by both at once: whichever landed first stands, and this one accepts it.
		if (!inserted.rows.length) return this.request(playerId, otherId, now);
		return 'sent';
	}

	async accept(playerId: string, otherId: string, now: number): Promise<boolean> {
		const updated = await this.db
			.update(friendships)
			.set({ status: 'accepted', acceptedAt: new Date(now * 1000) })
			.where(
				and(
					eq(friendships.requesterId, otherId),
					eq(friendships.addresseeId, playerId),
					eq(friendships.status, 'pending')
				)
			)
			.returning({ id: friendships.requesterId });
		return updated.length > 0;
	}

	async remove(playerId: string, otherId: string): Promise<boolean> {
		const removed = await this.db
			.delete(friendships)
			.where(this.pair(playerId, otherId))
			.returning({ id: friendships.requesterId });
		return removed.length > 0;
	}

	async erase(playerId: string): Promise<void> {
		await this.db
			.delete(friendships)
			.where(or(eq(friendships.requesterId, playerId), eq(friendships.addresseeId, playerId)));
	}
}
