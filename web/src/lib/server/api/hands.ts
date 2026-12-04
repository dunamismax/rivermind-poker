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
import { desc, eq, inArray, lt, and, asc, gt, isNull, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { handHistories, handPlayers, hands, pokerTables } from '../db/schema.ts';
import { handRecord, replayRecord, type JsonObject } from '../engine/history.ts';
import { withDeal } from '../table/deal.ts';
import type { HandState } from '../engine/state.ts';
import type { StatsResponse } from '../../protocol-v2.ts';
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
		at = wallClock()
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
			practice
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
				practice: pokerTables.practice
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
				practice: row.practice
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
				SELECT hp.hand_id, hp.net, hp.big_blind, hp.vpip, hp.pfr, t.practice
				FROM hand_players hp
				JOIN hands h ON h.id = hp.hand_id
				JOIN poker_tables t ON t.id = h.table_id
				WHERE hp.player_id = ${playerId}
			), wallet AS (
				SELECT net, big_blind, vpip, pfr FROM mine
				WHERE NOT practice AND big_blind IS NOT NULL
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

	async anonymize(playerId: string): Promise<void> {
		await this.db
			.update(handPlayers)
			.set({ playerId: DELETED_PLAYER, displayName: DELETED_NAME })
			.where(eq(handPlayers.playerId, playerId));
	}
}

/**
 * Fill the stats columns (P6A.4) of `hand_players` rows stored before them, by
 * replaying each hand once, `batch` hands at a time. `build/migrate.js` runs it after
 * migrating, and the server once more as it starts, for hands the release before
 * stored in between. Safe to run beside a live server: it only fills empty rows.
 * Returns the number of hands filled; a hand whose record does not replay is logged
 * by its id and left for the next run.
 */
export async function fillSeatStats(
	db: Database,
	options: { batch?: number; log?: (message: string) => void } = {}
): Promise<number> {
	const batch = options.batch ?? 500;
	let after = 0;
	let filled = 0;
	for (;;) {
		const due = await db
			.selectDistinct({ handId: handPlayers.handId })
			.from(handPlayers)
			.where(and(isNull(handPlayers.bigBlind), gt(handPlayers.handId, after)))
			.orderBy(asc(handPlayers.handId))
			.limit(batch);
		if (!due.length) return filled;
		const ids = due.map((row) => row.handId);
		after = ids[ids.length - 1];
		const records = await db
			.select({ handId: handHistories.handId, record: handHistories.record })
			.from(handHistories)
			.where(inArray(handHistories.handId, ids));
		const rows = await db
			.select({ handId: handPlayers.handId, seat: handPlayers.seatNo })
			.from(handPlayers)
			.where(and(inArray(handPlayers.handId, ids), isNull(handPlayers.bigBlind)));
		const states = new Map<number, HandState>();
		for (const { handId, record } of records) {
			try {
				states.set(handId, replayRecord(record as JsonObject));
			} catch (error) {
				options.log?.(`hand ${handId} did not replay: ${(error as Error).message}`);
			}
		}
		const values = rows.flatMap(({ handId, seat }) => {
			const state = states.get(handId);
			if (!state) return [];
			const { bigBlind, vpip, pfr } = seatStats(state, seat);
			return [
				sql`(${handId}::bigint, ${seat}::smallint, ${bigBlind}::bigint, ${vpip}::boolean, ${pfr}::boolean)`
			];
		});
		if (values.length) {
			await db.execute(sql`
				UPDATE hand_players AS hp SET big_blind = v.big_blind, vpip = v.vpip, pfr = v.pfr
				FROM (VALUES ${sql.join(values, sql`, `)}) AS v(hand_id, seat_no, big_blind, vpip, pfr)
				WHERE hp.hand_id = v.hand_id AND hp.seat_no = v.seat_no AND hp.big_blind IS NULL
			`);
		}
		filled += states.size;
	}
}
