/**
 * The hands each player played, for their hand history (P4.6), ported from
 * `rivermind/server/hands.py` (P4B.5a).
 *
 * When a hand ends the table records who was dealt into each seat. With a
 * database the table store writes those seats to `hand_players` beside the
 * hand's replayable history (P4B.5b), and {@link DatabaseHands} reads them
 * back. Without one, {@link MemoryHands} keeps the newest hands in memory.
 * Either way a player is shown only hands they were dealt into, and
 * `views.handDetail` leaves out every card they may not see. Hands from a
 * practice table (P6.0b) are marked `practice`.
 */
import { desc, eq, inArray, lt, and, asc, sql, type SQL } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { handHistories, handPlayers, hands, pokerTables } from '../db/schema.ts';
import { handRecord, replayRecord, type JsonObject } from '../engine/history.ts';
import { withDeal } from '../table/deal.ts';
import type { HandState } from '../engine/state.ts';
import type { AnalyticsResponse, StatsResponse } from '../../protocol-v2.ts';
import { analyticsOf, playerAnalytics, type AnalyticsHand } from './analytics.ts';
import type { Position } from './stats.ts';
import { playerStats, seatStats, statsFromGroups, STATS_HANDS, type SeatStats } from './stats.ts';
import { epochOf, wallClock } from './time.ts';

/** Hands a server without a database keeps, newest first. */
export const MEMORY_HANDS = 5_000;
export const MEMORY_PER_PLAYER = 200;

/** A seat dealt into a finished hand. `playerId` is null for a bot. */
export interface HandSeatRecord {
	seat: number;
	playerId: string | null;
	name: string;
	bot: string | null;
	/** Chips won (positive) or lost in the hand. */
	net: number;
	/** What the stats read (P6A.4), when the hand was just finished; never read back. */
	stats?: SeatStats;
}

/** A player's results at one big blind, for the leaderboards (P11.3). */
export interface TotalsGroup {
	playerId: string;
	/** The name a leaderboard lists them by, when the archive knows they may be listed. */
	name: string | null;
	bigBlind: number;
	hands: number;
	net: number;
}

export interface PlayedHand {
	handId: string;
	tableId: string;
	tableName: string;
	handNo: number;
	/** When the hand ended, in seconds since the epoch. */
	at: number;
	/** The `history.handRecord` document. */
	record: JsonObject;
	seats: readonly HandSeatRecord[];
	/** Played at a practice table (P6.0b), so not counted in competitive stats. */
	practice: boolean;
	/** Played at a tournament table (P11.6, P12.1): excluded from cash stats without being practice. */
	tournament?: boolean;
}

/**
 * Who a deleted guest becomes in the hands they played (P5D.11). Every deleted guest
 * becomes the same one, so their hands cannot be tied to each other. No session can
 * be this player: session ids start `p_`.
 */
export const DELETED_PLAYER = 'deleted';
export const DELETED_NAME = 'Former guest';

export function seatOf(hand: PlayedHand, playerId: string): number | null {
	return hand.seats.find((s) => s.playerId === playerId)?.seat ?? null;
}

/** Who sat in a seat dealt into a hand. */
export interface SeatedPlayer {
	playerId: string;
	name: string;
	bot: string | null;
}

/** A hand as the table finished it: its number, final state and who sat in each seat. */
export interface FinishedHand {
	handNo: number;
	state: HandState;
	seats: readonly (SeatedPlayer | null)[];
	/** The deal's salts, when it was dealt with a commitment (P7.9). */
	salts?: readonly string[];
}

/** Who played each seat dealt into the hand, and what they won or lost. */
export function seatRecords(finished: FinishedHand): HandSeatRecord[] {
	const { state } = finished;
	const records: HandSeatRecord[] = [];
	finished.seats.forEach((who, seat) => {
		if (who === null) return;
		records.push({
			seat,
			playerId: who.bot ? null : who.playerId,
			name: who.name,
			bot: who.bot,
			net: state.stacks[seat] - (state.startingStacks[seat] ?? 0),
			stats: seatStats(state, seat)
		});
	});
	return records;
}

export interface HandArchive {
	/** The player's hands, newest first, older than `before` if given. */
	played(playerId: string, limit: number, before?: string | null): Promise<PlayedHand[]>;
	get(handId: string): Promise<PlayedHand | null>;
	/** The player's competitive stats (P6.2), from their newest `limit` wallet hands. */
	stats(playerId: string, limit?: number): Promise<StatsResponse>;
	/** The player's deeper figures (P11.3), from the same hands as {@link stats}. */
	analytics(playerId: string, limit?: number): Promise<AnalyticsResponse>;
	/**
	 * What people won at wallet tables in hands that ended at or after `since` (seconds
	 * since the epoch; null for all time), by player and big blind (P11.3). With
	 * `playerId`, that player's alone; without, only those a leaderboard may list, when
	 * the archive knows (`name` set), or everyone dealt in (`name` null).
	 */
	totals(since: number | null, playerId?: string): Promise<TotalsGroup[]>;
	/** The wallet hands two people were both dealt into, and the tables those were at (P11.4). */
	mutual(playerId: string, otherId: string): Promise<{ hands: number; tables: number }>;
	/**
	 * Make a deleted guest anonymous in every hand they played (P5D.11): their seat
	 * becomes {@link DELETED_PLAYER} with the name {@link DELETED_NAME}. The hands
	 * themselves stay whole, so the others dealt into them can still replay them.
	 */
	anonymize(playerId: string): Promise<void>;
}

/** A hand id as a number, or null if it is not one. */
function number(value: string | null | undefined): number | null {
	if (value === null || value === undefined || !/^[0-9]{1,18}$/.test(value)) return null;
	const n = Number(value);
	return Number.isSafeInteger(n) ? n : null;
}

/** The newest finished hands, for a server without a database. */
export class MemoryHands implements HandArchive {
	private readonly kept = new Map<number, PlayedHand>();
	private readonly byPlayer = new Map<string, number[]>();
	private readonly limit: number;
	private readonly perPlayer: number;
	private next = 1;

	constructor(limit = MEMORY_HANDS, perPlayer = MEMORY_PER_PLAYER) {
		this.limit = limit;
		this.perPlayer = perPlayer;
	}

	add(
		tableId: string,
		tableName: string,
		finished: FinishedHand,
		practice = false,
		at = wallClock(),
		tournament = false
	): PlayedHand {
		const seats = seatRecords(finished);
		const handId = this.next++;
		const hand: PlayedHand = {
			handId: String(handId),
			tableId,
			tableName,
			handNo: finished.handNo,
			at,
			record: withDeal(handRecord(finished.state), finished.salts),
			seats,
			practice,
			tournament
		};
		this.kept.set(handId, hand);
		for (const seat of seats) {
			if (seat.playerId === null) continue;
			let mine = this.byPlayer.get(seat.playerId);
			if (!mine) this.byPlayer.set(seat.playerId, (mine = []));
			mine.push(handId);
			if (mine.length > this.perPlayer) mine.shift();
		}
		while (this.kept.size > this.limit) {
			this.kept.delete(this.kept.keys().next().value as number);
		}
		return hand;
	}

	/** Persist voluntary post-hand reveals on an already-stored hand (P8.1). */
	reveal(tableId: string, handNo: number, seats: readonly number[]): void {
		for (const hand of this.kept.values()) {
			if (hand.tableId === tableId && hand.handNo === handNo) {
				hand.record.voluntary_shown = [...seats];
				break;
			}
		}
	}

	async played(playerId: string, limit: number, before?: string | null): Promise<PlayedHand[]> {
		const cutoff = number(before);
		const ids = this.byPlayer.get(playerId) ?? [];
		const found: PlayedHand[] = [];
		for (let i = ids.length - 1; i >= 0 && found.length < limit; i--) {
			const hand = this.kept.get(ids[i]);
			if (hand && (cutoff === null || ids[i] < cutoff)) found.push(hand);
		}
		return found;
	}

	async get(handId: string): Promise<PlayedHand | null> {
		const n = number(handId);
		return n === null ? null : (this.kept.get(n) ?? null);
	}

	async stats(playerId: string, limit = STATS_HANDS): Promise<StatsResponse> {
		return playerStats(await this.played(playerId, Number.MAX_SAFE_INTEGER), playerId, limit);
	}

	async analytics(playerId: string, limit = STATS_HANDS): Promise<AnalyticsResponse> {
		const played = await this.played(playerId, Number.MAX_SAFE_INTEGER);
		return playerAnalytics(played, playerId, playerStats(played, playerId, limit), limit);
	}

	async mutual(playerId: string, otherId: string): Promise<{ hands: number; tables: number }> {
		let hands = 0;
		const tables = new Set<string>();
		for (const hand of this.kept.values()) {
			if (hand.practice || hand.tournament) continue;
			const ids = hand.seats.map((s) => s.playerId);
			if (ids.includes(playerId) && ids.includes(otherId)) {
				hands += 1;
				tables.add(hand.tableId);
			}
		}
		return { hands, tables: tables.size };
	}

	async totals(since: number | null, playerId?: string): Promise<TotalsGroup[]> {
		const groups = new Map<string, TotalsGroup>();
		for (const hand of this.kept.values()) {
			if (hand.practice || hand.tournament || (since !== null && hand.at < since)) continue;
			const bigBlind = Number((hand.record.config as JsonObject).big_blind);
			for (const seat of hand.seats) {
				if (seat.playerId === null || seat.playerId === DELETED_PLAYER) continue;
				if (playerId !== undefined && seat.playerId !== playerId) continue;
				const key = `${seat.playerId} ${bigBlind}`;
				let group = groups.get(key);
				if (!group) {
					groups.set(
						key,
						(group = { playerId: seat.playerId, name: null, bigBlind, hands: 0, net: 0 })
					);
				}
				group.hands += 1;
				group.net += seat.net;
			}
		}
		return [...groups.values()];
	}

	async anonymize(playerId: string): Promise<void> {
		for (const id of this.byPlayer.get(playerId) ?? []) {
			const hand = this.kept.get(id);
			if (!hand) continue;
			const seats = hand.seats.map((seat) =>
				seat.playerId === playerId
					? { ...seat, playerId: DELETED_PLAYER, name: DELETED_NAME }
					: seat
			);
			this.kept.set(id, { ...hand, seats });
		}
		this.byPlayer.delete(playerId);
	}
}

/** Finished hands in PostgreSQL (`hands`, `hand_histories` and `hand_players`). */
export class DatabaseHands implements HandArchive {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	private async load(handIds: number[]): Promise<PlayedHand[]> {
		if (!handIds.length) return [];
		const rows = await this.db
			.select({
				id: hands.id,
				tableId: hands.tableId,
				name: pokerTables.name,
				handNo: hands.handNo,
				endedAt: epochOf(hands.endedAt),
				record: handHistories.record,
				practice: pokerTables.practice,
				tournament: pokerTables.tournament
			})
			.from(hands)
			.innerJoin(handHistories, eq(handHistories.handId, hands.id))
			.innerJoin(pokerTables, eq(pokerTables.id, hands.tableId))
			.where(inArray(hands.id, handIds));
		const seatRows = await this.db
			.select({
				handId: handPlayers.handId,
				seat: handPlayers.seatNo,
				playerId: handPlayers.playerId,
				name: handPlayers.displayName,
				bot: handPlayers.botKind,
				net: handPlayers.net
			})
			.from(handPlayers)
			.where(inArray(handPlayers.handId, handIds))
			.orderBy(asc(handPlayers.seatNo));
		const seats = new Map<number, HandSeatRecord[]>();
		for (const { handId, ...seat } of seatRows) {
			let mine = seats.get(handId);
			if (!mine) seats.set(handId, (mine = []));
			mine.push(seat);
		}
		const found = new Map<number, PlayedHand>();
		for (const row of rows) {
			found.set(row.id, {
				handId: String(row.id),
				tableId: row.tableId,
				tableName: row.name,
				handNo: row.handNo,
				at: row.endedAt ?? 0,
				record: row.record as JsonObject,
				seats: seats.get(row.id) ?? [],
				practice: row.practice,
				tournament: row.tournament
			});
		}
		return handIds.flatMap((id) => found.get(id) ?? []);
	}

	async played(playerId: string, limit: number, before?: string | null): Promise<PlayedHand[]> {
		const cutoff = number(before);
		const mine = eq(handPlayers.playerId, playerId);
		const rows = await this.db
			.select({ id: handPlayers.handId })
			.from(handPlayers)
			.where(cutoff === null ? mine : and(mine, lt(handPlayers.handId, cutoff)))
			.orderBy(desc(handPlayers.handId))
			.limit(limit);
		return this.load(rows.map((r) => r.id));
	}

	async get(handId: string): Promise<PlayedHand | null> {
		const n = number(handId);
		if (n === null) return null;
		const [found] = await this.load([n]);
		return found ?? null;
	}

	/**
	 * One aggregate over the columns the table store writes with each hand (P6A.4): the
	 * newest `limit` wallet hands, summed by big blind, and the number of
	 * practice hands, up to as many. A row not yet filled by `fillSeatStats` waits out.
	 */
	async stats(playerId: string, limit = STATS_HANDS): Promise<StatsResponse> {
		const result = await this.db.execute<{
			big_blind: number | null;
			hands: number;
			net: number;
			vpip: number;
			pfr: number;
		}>(sql`
			WITH mine AS NOT MATERIALIZED (
				SELECT hp.hand_id, hp.net, hp.big_blind, hp.vpip, hp.pfr, t.practice, t.tournament
				FROM hand_players hp
				JOIN hands h ON h.id = hp.hand_id
				JOIN poker_tables t ON t.id = h.table_id
				WHERE hp.player_id = ${playerId}
			), wallet AS (
				SELECT net, big_blind, vpip, pfr FROM mine
				WHERE NOT practice AND NOT tournament AND big_blind IS NOT NULL
				ORDER BY hand_id DESC LIMIT ${limit}
			)
			SELECT big_blind::float8 AS big_blind, count(*)::int AS hands, sum(net)::float8 AS net,
				(count(*) FILTER (WHERE vpip))::int AS vpip, (count(*) FILTER (WHERE pfr))::int AS pfr
			FROM wallet GROUP BY big_blind
			UNION ALL
			SELECT NULL, (SELECT count(*) FROM (SELECT 1 FROM mine WHERE practice LIMIT ${limit}) p)::int, 0, 0, 0
		`);
		let practice = 0;
		const groups = [];
		for (const row of result.rows) {
			if (row.big_blind === null) practice = row.hands;
			else groups.push({ ...row, bigBlind: row.big_blind });
		}
		return statsFromGroups(groups, practice);
	}

	/** The analytics (P11.3) from the columns stored with each hand, newest wallet hands first. */
	async analytics(playerId: string, limit = STATS_HANDS): Promise<AnalyticsResponse> {
		const result = await this.db.execute<{
			hand_id: number;
			at: number | null;
			net: number;
			big_blind: number;
			vpip: boolean;
			pfr: boolean;
			position: Position;
			three_bet_chance: boolean;
			three_bet: boolean;
			street_seen: number;
			showdown: boolean;
			showdown_won: boolean;
			pot: number;
			flop_bets: number;
			flop_calls: number;
			turn_bets: number;
			turn_calls: number;
			river_bets: number;
			river_calls: number;
		}>(sql`
			SELECT hp.hand_id::float8 AS hand_id, extract(epoch FROM h.ended_at)::float8 AS at,
				hp.net::float8 AS net, hp.big_blind::float8 AS big_blind, hp.vpip, hp.pfr, hp.position,
				hp.three_bet_chance, hp.three_bet, hp.street_seen, hp.showdown, hp.showdown_won,
				hp.pot::float8 AS pot, hp.flop_bets, hp.flop_calls, hp.turn_bets, hp.turn_calls,
				hp.river_bets, hp.river_calls
			FROM hand_players hp
			JOIN hands h ON h.id = hp.hand_id
			JOIN poker_tables t ON t.id = h.table_id
			WHERE hp.player_id = ${playerId} AND NOT t.practice AND NOT t.tournament AND hp.street_seen IS NOT NULL
				AND hp.big_blind IS NOT NULL
			ORDER BY hp.hand_id DESC LIMIT ${limit}
		`);
		const rows: AnalyticsHand[] = result.rows.map((r) => ({
			handId: String(r.hand_id),
			at: r.at ?? 0,
			net: r.net,
			stats: {
				bigBlind: r.big_blind,
				vpip: r.vpip,
				pfr: r.pfr,
				position: r.position,
				threeBetChance: r.three_bet_chance,
				threeBet: r.three_bet,
				streetSeen: r.street_seen,
				showdown: r.showdown,
				showdownWon: r.showdown_won,
				pot: r.pot,
				bets: [r.flop_bets, r.turn_bets, r.river_bets],
				calls: [r.flop_calls, r.turn_calls, r.river_calls]
			}
		}));
		return analyticsOf(rows, await this.stats(playerId, limit));
	}

	async mutual(playerId: string, otherId: string): Promise<{ hands: number; tables: number }> {
		const result = await this.db.execute<{ hands: number; tables: number }>(sql`
			SELECT count(*)::int AS hands, count(DISTINCT h.table_id)::int AS tables
			FROM hand_players a
			JOIN hand_players b ON b.hand_id = a.hand_id AND b.player_id = ${otherId}
			JOIN hands h ON h.id = a.hand_id
			JOIN poker_tables t ON t.id = h.table_id
			WHERE a.player_id = ${playerId} AND NOT t.practice AND NOT t.tournament
		`);
		return result.rows[0] ?? { hands: 0, tables: 0 };
	}

	/**
	 * The leaderboards' sums (P11.3). Without `playerId`, only accounts that may be listed:
	 * a username, not hidden, not deleted.
	 */
	async totals(since: number | null, playerId?: string): Promise<TotalsGroup[]> {
		const window = since === null ? sql`TRUE` : sql`h.ended_at >= to_timestamp(${since})`;
		const who =
			playerId === undefined
				? sql`p.username IS NOT NULL AND p.listed AND p.deleted_at IS NULL`
				: sql`hp.player_id = ${playerId}`;
		const result = await this.db.execute<{
			player_id: string;
			name: string | null;
			big_blind: number;
			hands: number;
			net: number;
		}>(sql`
			SELECT hp.player_id, p.username AS name, h_bb.big_blind::float8 AS big_blind,
				count(*)::int AS hands, sum(hp.net)::float8 AS net
			FROM hand_players hp
			JOIN hands h ON h.id = hp.hand_id
			JOIN poker_tables t ON t.id = h.table_id
			JOIN players p ON p.id = hp.player_id
			CROSS JOIN LATERAL (SELECT coalesce(hp.big_blind, t.big_blind) AS big_blind) h_bb
			WHERE NOT t.practice AND NOT t.tournament AND h.ended_at IS NOT NULL AND ${window} AND ${who}
			GROUP BY hp.player_id, p.username, h_bb.big_blind
		`);
		return result.rows.map((r) => ({
			playerId: r.player_id,
			name: playerId === undefined ? r.name : null,
			bigBlind: r.big_blind,
			hands: r.hands,
			net: r.net
		}));
	}

	async anonymize(playerId: string): Promise<void> {
		await this.db
			.update(handPlayers)
			.set({ playerId: DELETED_PLAYER, displayName: DELETED_NAME })
			.where(eq(handPlayers.playerId, playerId));
	}
}

/** The analytics columns of a seat's `hand_players` row (P11.3), or nulls without stats. */
export function detailColumns(stats: SeatStats | undefined) {
	return {
		position: stats?.position ?? null,
		threeBetChance: stats?.threeBetChance ?? null,
		threeBet: stats?.threeBet ?? null,
		streetSeen: stats?.streetSeen ?? null,
		showdown: stats?.showdown ?? null,
		showdownWon: stats?.showdownWon ?? null,
		pot: stats?.pot ?? null,
		flopBets: stats?.bets[0] ?? null,
		flopCalls: stats?.calls[0] ?? null,
		turnBets: stats?.bets[1] ?? null,
		turnCalls: stats?.calls[1] ?? null,
		riverBets: stats?.bets[2] ?? null,
		riverCalls: stats?.calls[2] ?? null
	};
}

/**
 * Fill the stats columns (P6A.4) of `hand_players` rows stored before them, and the
 * analytics columns (P11.3) of people's rows stored before those, by replaying each
 * hand once, `batch` hands at a time. `build/migrate.js` runs it after migrating, and
 * the server once more as it starts, for hands the release before stored in between.
 * Safe to run beside a live server: it only fills empty rows. Returns the number of
 * hands filled; a hand whose record does not replay is logged by its id and left for
 * the next run.
 */
export async function fillSeatStats(
	db: Database,
	options: { batch?: number; log?: (message: string) => void } = {}
): Promise<number> {
	const stats = await fillPass(db, sql`hp.big_blind IS NULL`, options);
	const detail = await fillPass(
		db,
		sql`hp.street_seen IS NULL AND hp.player_id IS NOT NULL`,
		options
	);
	return stats + detail;
}

/** One pass of {@link fillSeatStats} over the rows `empty` (on `hp`) picks. */
async function fillPass(
	db: Database,
	empty: SQL,
	options: { batch?: number; log?: (message: string) => void }
): Promise<number> {
	const batch = options.batch ?? 500;
	let after = 0;
	let filled = 0;
	for (;;) {
		const due = await db.execute<{ hand_id: number }>(sql`
			SELECT DISTINCT hp.hand_id::float8 AS hand_id FROM hand_players hp
			WHERE ${empty} AND hp.hand_id > ${after}
			ORDER BY 1 LIMIT ${batch}
		`);
		if (!due.rows.length) return filled;
		const ids = due.rows.map((row) => Number(row.hand_id));
		after = ids[ids.length - 1];
		const records = await db
			.select({ handId: handHistories.handId, record: handHistories.record })
			.from(handHistories)
			.where(inArray(handHistories.handId, ids));
		const rows = await db.execute<{ hand_id: number; seat_no: number }>(sql`
			SELECT hp.hand_id::float8 AS hand_id, hp.seat_no FROM hand_players hp
			WHERE hp.hand_id IN (${sql.join(
				ids.map((id) => sql`${id}`),
				sql`, `
			)}) AND ${empty}
		`);
		const states = new Map<number, HandState>();
		for (const { handId, record } of records) {
			try {
				states.set(handId, replayRecord(record as JsonObject));
			} catch (error) {
				options.log?.(`hand ${handId} did not replay: ${(error as Error).message}`);
			}
		}
		const values = rows.rows.flatMap((row) => {
			const handId = Number(row.hand_id);
			const seat = row.seat_no;
			const state = states.get(handId);
			if (!state) return [];
			const s = seatStats(state, seat);
			return [
				sql`(${handId}::bigint, ${seat}::smallint, ${s.bigBlind}::bigint, ${s.vpip}::boolean,
					${s.pfr}::boolean, ${s.position}::varchar, ${s.threeBetChance}::boolean,
					${s.threeBet}::boolean, ${s.streetSeen}::smallint, ${s.showdown}::boolean,
					${s.showdownWon}::boolean, ${s.pot}::bigint, ${s.bets[0]}::smallint,
					${s.calls[0]}::smallint, ${s.bets[1]}::smallint, ${s.calls[1]}::smallint,
					${s.bets[2]}::smallint, ${s.calls[2]}::smallint)`
			];
		});
		if (values.length) {
			// The stats columns keep what is already there: only the empty ones are filled.
			await db.execute(sql`
				UPDATE hand_players AS hp SET
					big_blind = coalesce(hp.big_blind, v.big_blind), vpip = coalesce(hp.vpip, v.vpip),
					pfr = coalesce(hp.pfr, v.pfr), position = v.position,
					three_bet_chance = v.three_bet_chance, three_bet = v.three_bet,
					street_seen = v.street_seen, showdown = v.showdown, showdown_won = v.showdown_won,
					pot = v.pot, flop_bets = v.flop_bets, flop_calls = v.flop_calls,
					turn_bets = v.turn_bets, turn_calls = v.turn_calls, river_bets = v.river_bets,
					river_calls = v.river_calls
				FROM (VALUES ${sql.join(values, sql`, `)}) AS v(hand_id, seat_no, big_blind, vpip, pfr,
					position, three_bet_chance, three_bet, street_seen, showdown, showdown_won, pot,
					flop_bets, flop_calls, turn_bets, turn_calls, river_bets, river_calls)
				WHERE hp.hand_id = v.hand_id AND hp.seat_no = v.seat_no AND ${empty}
			`);
		}
		filled += states.size;
	}
}
