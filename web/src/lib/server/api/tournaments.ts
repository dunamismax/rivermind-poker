/**
 * People's tournament finishes (P11.6): their history, their record (trophies) and the
 * tournament leaderboard. With a database, finishes are written by the table's saver in
 * the save that ended the tournament (`tournament_results`), so this store only reads
 * them; without one, `Tables` adds them here. Play money only (D-1): a record is places
 * and play chips, nothing else.
 */
import { and, desc, eq, gte, isNotNull, isNull, sql } from 'drizzle-orm';
import type * as p from '../../protocol-v2.ts';
import type { Database } from '../db/index.ts';
import { players, tournamentResults } from '../db/schema.ts';
import type { TournamentResult } from '../table/runner.ts';
import { epochOf } from './time.ts';

/** How many finishes a history lists. */
export const HISTORY_LIMIT = 50;

/** One player's record over a period, for the board. */
export interface TournamentTotals {
	playerId: string;
	/** Listed username when resolved by the store (P15.2); null when caller resolves it. */
	name?: string | null;
	played: number;
	wins: number;
	cashes: number;
	prizes: number;
	entries: number;
}

export function trophiesOf(totals: TournamentTotals | null): p.TournamentTrophies {
	if (totals === null) return { played: 0, wins: 0, cashes: 0, prizes: 0, net: 0 };
	return {
		played: totals.played,
		wins: totals.wins,
		cashes: totals.cashes,
		prizes: totals.prizes,
		net: totals.prizes - totals.entries
	};
}

/** Best first: net, then wins, then fewest played, then id for a stable order. */
export function boardOrder(a: TournamentTotals, b: TournamentTotals): number {
	return (
		b.prizes - b.entries - (a.prizes - a.entries) ||
		b.wins - a.wins ||
		a.played - b.played ||
		(a.playerId < b.playerId ? -1 : a.playerId > b.playerId ? 1 : 0)
	);
}

export interface TournamentStore {
	/** Record a finish (without a database; the saver writes them with one). */
	add(result: TournamentResult): void;
	/** A player's finishes, newest first. */
	history(playerId: string, limit?: number): Promise<p.TournamentResultItem[]>;
	/** Every player's totals since `since` (seconds), or `playerId`'s alone. */
	totals(since: number | null, playerId?: string): Promise<TournamentTotals[]>;
	erase(playerId: string): Promise<void>;
}

function totalsOf(rows: readonly TournamentResult[]): TournamentTotals[] {
	const by = new Map<string, TournamentTotals>();
	for (const r of rows) {
		let t = by.get(r.playerId);
		if (t === undefined) {
			t = { playerId: r.playerId, played: 0, wins: 0, cashes: 0, prizes: 0, entries: 0 };
			by.set(r.playerId, t);
		}
		t.played += 1;
		if (r.place === 1) t.wins += 1;
		if (r.prize > 0) t.cashes += 1;
		t.prizes += r.prize;
		t.entries += r.buyIn;
	}
	return [...by.values()];
}

export class MemoryTournaments implements TournamentStore {
	readonly rows: TournamentResult[] = [];

	add(result: TournamentResult): void {
		const known = this.rows.some(
			(r) => r.tableId === result.tableId && r.playerId === result.playerId
		);
		if (!known) this.rows.push(result);
	}

	async history(playerId: string, limit = HISTORY_LIMIT): Promise<p.TournamentResultItem[]> {
		return this.rows
			.filter((r) => r.playerId === playerId)
			.sort((a, b) => b.finishedAt - a.finishedAt)
			.slice(0, limit)
			.map((r) => ({
				table_id: r.tableId,
				place: r.place,
				entrants: r.entrants,
				buy_in: r.buyIn,
				prize: r.prize,
				at: r.finishedAt
			}));
	}

	async totals(since: number | null, playerId?: string): Promise<TournamentTotals[]> {
		return totalsOf(
			this.rows.filter(
				(r) =>
					(since === null || r.finishedAt >= since) &&
					(playerId === undefined || r.playerId === playerId)
			)
		);
	}

	async erase(playerId: string): Promise<void> {
		for (let i = this.rows.length - 1; i >= 0; i--) {
			if (this.rows[i].playerId === playerId) this.rows.splice(i, 1);
		}
	}
}

/** Finishes in PostgreSQL (`tournament_results`), which go with the player. */
export class DatabaseTournaments implements TournamentStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	add(): void {}

	async history(playerId: string, limit = HISTORY_LIMIT): Promise<p.TournamentResultItem[]> {
		const rows = await this.db
			.select({
				tableId: tournamentResults.tableId,
				place: tournamentResults.place,
				entrants: tournamentResults.entrants,
				buyIn: tournamentResults.buyIn,
				prize: tournamentResults.prize,
				at: epochOf(tournamentResults.finishedAt)
			})
			.from(tournamentResults)
			.where(eq(tournamentResults.playerId, playerId))
			.orderBy(desc(tournamentResults.finishedAt))
			.limit(limit);
		return rows.map((r) => ({
			table_id: r.tableId,
			place: r.place,
			entrants: r.entrants,
			buy_in: Number(r.buyIn),
			prize: Number(r.prize),
			at: r.at ?? 0
		}));
	}

	async totals(since: number | null, playerId?: string): Promise<TournamentTotals[]> {
		const conditions = [];
		if (since !== null)
			conditions.push(gte(tournamentResults.finishedAt, sql`to_timestamp(${since})`));
		if (playerId !== undefined) {
			conditions.push(eq(tournamentResults.playerId, playerId));
			const rows = await this.db
				.select({
					playerId: tournamentResults.playerId,
					played: sql<number>`count(*)::int`,
					wins: sql<number>`count(*) FILTER (WHERE ${tournamentResults.place} = 1)::int`,
					cashes: sql<number>`count(*) FILTER (WHERE ${tournamentResults.prize} > 0)::int`,
					prizes: sql<string>`coalesce(sum(${tournamentResults.prize}), 0)::bigint`,
					entries: sql<string>`coalesce(sum(${tournamentResults.buyIn}), 0)::bigint`
				})
				.from(tournamentResults)
				.where(and(...conditions))
				.groupBy(tournamentResults.playerId);
			return rows.map((r) => ({
				playerId: r.playerId,
				name: null,
				played: Number(r.played),
				wins: Number(r.wins),
				cashes: Number(r.cashes),
				prizes: Number(r.prizes),
				entries: Number(r.entries)
			}));
		}
		// Leaderboard query (P15.2): join `players` in SQL so only listed named accounts are
		// scanned and returned, avoiding per-row player lookups.
		conditions.push(
			isNotNull(players.username),
			eq(players.listed, true),
			isNull(players.deletedAt)
		);
		const rows = await this.db
			.select({
				playerId: tournamentResults.playerId,
				name: players.username,
				played: sql<number>`count(*)::int`,
				wins: sql<number>`count(*) FILTER (WHERE ${tournamentResults.place} = 1)::int`,
				cashes: sql<number>`count(*) FILTER (WHERE ${tournamentResults.prize} > 0)::int`,
				prizes: sql<string>`coalesce(sum(${tournamentResults.prize}), 0)::bigint`,
				entries: sql<string>`coalesce(sum(${tournamentResults.buyIn}), 0)::bigint`
			})
			.from(tournamentResults)
			.innerJoin(players, eq(players.id, tournamentResults.playerId))
			.where(and(...conditions))
			.groupBy(tournamentResults.playerId, players.username);
		return rows.map((r) => ({
			playerId: r.playerId,
			name: r.name,
			played: Number(r.played),
			wins: Number(r.wins),
			cashes: Number(r.cashes),
			prizes: Number(r.prizes),
			entries: Number(r.entries)
		}));
	}

	/** Rows go with the player's own (ON DELETE CASCADE). */
	async erase(): Promise<void> {}
}
