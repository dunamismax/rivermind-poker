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
import { card, cardStr } from '../../engine/cards.ts';
import type { Database } from '../db/index.ts';
import { handBookmarks, handHistories, handPlayers, hands, pokerTables } from '../db/schema.ts';
import { handRecord, replayRecord, type JsonObject } from '../engine/history.ts';
import { withDeal } from '../table/deal.ts';
import type { HandState } from '../engine/state.ts';
import type { HandSummary, StatsResponse } from '../../protocol-v2.ts';
import { allInEvWinnings } from './allin-ev.ts';
import {
	deepAnalyticsOf,
	playerAnalytics,
	statsFromAnalyticsHands,
	type AnalyticsHand,
	type ExtendedAnalyticsResponse
} from './analytics.ts';
import type { Position, StatsFilter } from './stats.ts';
import { playerStats, seatStats, statsFromGroups, STATS_HANDS, type SeatStats } from './stats.ts';
import { epochOf, wallClock } from './time.ts';
import { handSummary, toCards } from './views.ts';

/** Hands a server without a database keeps, newest first. */
export const MEMORY_HANDS = 5_000;
export const MEMORY_PER_PLAYER = 200;

/** Format classification stored on `hands.format_kind` (P15.1). */
export const HAND_FORMAT_KINDS = ['cash', 'tournament', 'practice'] as const;
export type HandFormatKind = (typeof HAND_FORMAT_KINDS)[number];

/** Result filters supported by `GET /api/hands` (P15.1). */
export const HAND_RESULT_FILTERS = ['won', 'lost', 'big'] as const;
export type HandResultFilter = (typeof HAND_RESULT_FILTERS)[number];

/** Big-pot threshold for `result=big`: >= 20 BB pot or >= 10 BB swing. */
export const BIG_POT_BB = 20;
export const BIG_SWING_BB = 10;

/** Hand-level projected summary columns written when a hand ends (P15.1). */
export interface HandProjection {
	seatCount: number;
	smallBlind: number;
	boardCards: string;
	showdown: boolean;
	pot: number;
}

/** Encode engine card indices into compact space-separated codes (`"As Kd"` or `""`). */
export function encodeCards(cards: readonly number[] | null | undefined): string {
	return cards && cards.length ? cards.map(cardStr).join(' ') : '';
}

/** Decode compact space-separated card codes back into engine card indices. */
export function decodeCards(text: string | null | undefined): number[] {
	if (!text) return [];
	return text
		.split(' ')
		.filter(Boolean)
		.map((code) => card(code));
}

/** Derive the indexed hand-level summary columns directly from a finished `HandState` (zero replay). */
export function handProjection(state: HandState): HandProjection {
	const result = state.result;
	if (result === null) throw new Error('cannot project a hand that is not over');
	return {
		seatCount: state.startingStacks.length,
		smallBlind: state.config.smallBlind,
		boardCards: encodeCards(state.board),
		showdown: result.showdown,
		pot: result.pots.reduce((total, pot) => total + pot.amount, 0)
	};
}

export function formatKindOf(practice: boolean, tournament = false): HandFormatKind {
	if (practice) return 'practice';
	if (tournament) return 'tournament';
	return 'cash';
}

/** A player's private study bookmark on a hand (P15.1). */
export interface HandBookmark {
	tags: string[];
	note: string;
	updatedAt: number;
}

/** Filters for `GET /api/hands` and batch `GET /api/hands/export` (P15.1). */
export interface HandQuery {
	limit: number;
	before?: string | null;
	kind?: HandFormatKind | null;
	stakesSmall?: number | null;
	stakesBig?: number | null;
	seats?: number | null;
	result?: HandResultFilter | null;
	showdown?: boolean | null;
	position?: Position | null;
	opponent?: string | null;
	from?: number | null;
	to?: number | null;
	bookmarked?: boolean | null;
	tag?: string | null;
}

/** Backwards-compatible `HandSummary` with optional P15.1 tournament/bookmark extensions. */
export type HandSummaryItem = HandSummary & {
	tournament?: boolean;
	bookmark?: { tags: string[]; note: string };
};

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
	/** Compact dealt hole cards (`"As Kd"`), projected on write (P15.1). */
	holeCards?: string;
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
	/** Optional Home-Game Club id owning the table where this hand was played (P14.3). */
	clubId?: string | null;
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
	const hasHuman = finished.seats.some((who) => who !== null && who.bot === null);
	const evWinnings = hasHuman ? allInEvWinnings(state) : (state.result?.winnings ?? undefined);
	const records: HandSeatRecord[] = [];
	finished.seats.forEach((who, seat) => {
		if (who === null) return;
		records.push({
			seat,
			playerId: who.bot ? null : who.playerId,
			name: who.name,
			bot: who.bot,
			net: state.stacks[seat] - (state.startingStacks[seat] ?? 0),
			stats: seatStats(state, seat, evWinnings),
			holeCards: encodeCards(state.holeCards[seat])
		});
	});
	return records;
}

export interface HandArchive {
	/** The player's hands, newest first, older than `before` if given. */
	played(playerId: string, limit: number, before?: string | null): Promise<PlayedHand[]>;
	/**
	 * Projected hand summaries for `GET /api/hands` with optional filters and bookmark
	 * metadata (P15.1). On PostgreSQL this reads indexed columns without replaying histories.
	 */
	summaries(
		playerId: string,
		query: HandQuery
	): Promise<{ items: HandSummaryItem[]; more: boolean }>;
	/** Full `PlayedHand` records matching `query`, for personal batch export (P15.1). */
	matching(playerId: string, query: HandQuery): Promise<PlayedHand[]>;
	get(handId: string): Promise<PlayedHand | null>;
	/** Private bookmark for `(playerId, handId)`, or null (P15.1). */
	getBookmark(playerId: string, handId: string): Promise<HandBookmark | null>;
	/** Private bookmarks for a batch of hand ids (P15.1). */
	bookmarksOf(playerId: string, handIds: readonly string[]): Promise<Map<string, HandBookmark>>;
	/** Create or update a private bookmark for `(playerId, handId)` (P15.1). */
	setBookmark(
		playerId: string,
		handId: string,
		tags: readonly string[],
		note: string,
		now?: number
	): Promise<HandBookmark>;
	/** Delete a private bookmark for `(playerId, handId)`. True if one existed (P15.1). */
	deleteBookmark(playerId: string, handId: string): Promise<boolean>;
	/** The player's competitive stats (P6.2, P15.2), from their newest `limit` wallet hands. */
	stats(playerId: string, limit?: number, filter?: StatsFilter): Promise<StatsResponse>;
	/** The player's deeper figures (P11.3, P15.2), from the same hands as {@link stats}. */
	analytics(
		playerId: string,
		limit?: number,
		filter?: StatsFilter
	): Promise<ExtendedAnalyticsResponse>;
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

/** Escape `%`, `_` and `\` for a SQL `LIKE ... ESCAPE '\'` pattern. */
function escapeLike(text: string): string {
	return text.replace(/[\\%_]/g, (c) => `\\${c}`);
}

/** Whether a hand matches `result=won|lost|big`. */
function matchesResult(
	filter: HandResultFilter,
	net: number,
	pot: number,
	bigBlind: number
): boolean {
	if (filter === 'won') return net > 0;
	if (filter === 'lost') return net < 0;
	return Math.abs(net) >= BIG_SWING_BB * bigBlind || pot >= BIG_POT_BB * bigBlind;
}

/** The newest finished hands, for a server without a database. */
export class MemoryHands implements HandArchive {
	private readonly kept = new Map<number, PlayedHand>();
	private readonly byPlayer = new Map<string, number[]>();
	private readonly bookmarks = new Map<string, Map<number, HandBookmark>>();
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
		tournament = false,
		clubId: string | null = null,
		houseRules = false
	): PlayedHand {
		const seats = seatRecords(finished);
		const handId = this.next++;
		const record = withDeal(handRecord(finished.state), finished.salts);
		if (houseRules) record.house_rules = true;
		const hand: PlayedHand = {
			handId: String(handId),
			tableId,
			tableName,
			handNo: finished.handNo,
			at,
			record,
			seats,
			practice,
			tournament,
			...(clubId !== null ? { clubId } : {})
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

	/** Persist rabbit-hunted cards on an already-stored hand so deal proofs open them (P14.1, D-8). */
	rabbitHunt(tableId: string, handNo: number, cards: readonly string[]): void {
		for (const hand of this.kept.values()) {
			if (hand.tableId === tableId && hand.handNo === handNo) {
				hand.record.rabbit_hunt_cards = [...cards];
				break;
			}
		}
	}

	/** All hands currently kept in memory (for club leaderboard aggregation without a database). */
	all(): readonly PlayedHand[] {
		return [...this.kept.values()];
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

	private filterMemory(
		playerId: string,
		query: HandQuery,
		limit: number
	): { hand: PlayedHand; seat: number; summary: HandSummaryItem }[] {
		const cutoff = number(query.before);
		const ids = this.byPlayer.get(playerId) ?? [];
		const mine = this.bookmarks.get(playerId);
		const oppNeedle = query.opponent ? query.opponent.toLowerCase() : null;
		const tagNeedle = query.tag ? query.tag.toLowerCase() : null;
		const found: { hand: PlayedHand; seat: number; summary: HandSummaryItem }[] = [];
		for (let i = ids.length - 1; i >= 0 && found.length < limit; i--) {
			const id = ids[i];
			if (cutoff !== null && id >= cutoff) continue;
			const hand = this.kept.get(id);
			if (!hand) continue;
			const seat = seatOf(hand, playerId);
			if (seat === null) continue;
			const kind = formatKindOf(hand.practice, hand.tournament);
			if (query.kind && kind !== query.kind) continue;
			if (query.from != null && hand.at < query.from) continue;
			if (query.to != null && hand.at > query.to) continue;
			const bookmark = mine?.get(id) ?? null;
			if (query.bookmarked === true && bookmark === null) continue;
			if (query.bookmarked === false && bookmark !== null) continue;
			if (tagNeedle !== null) {
				if (!bookmark || !bookmark.tags.some((t) => t.toLowerCase() === tagNeedle)) continue;
			}
			if (oppNeedle !== null) {
				const hasOpp = hand.seats.some(
					(s) => s.seat !== seat && s.name.toLowerCase().includes(oppNeedle)
				);
				if (!hasOpp) continue;
			}
			const base = handSummary(hand, seat);
			if (query.stakesSmall != null && base.small_blind !== query.stakesSmall) continue;
			if (query.stakesBig != null && base.big_blind !== query.stakesBig) continue;
			if (query.seats != null && base.seat_count !== query.seats) continue;
			if (query.showdown != null && base.showdown !== query.showdown) continue;
			if (query.result && !matchesResult(query.result, base.net, base.pot, base.big_blind)) {
				continue;
			}
			if (query.position) {
				const seatRec = hand.seats.find((s) => s.seat === seat);
				const pos = seatRec?.stats?.position ?? seatStats(replayRecord(hand.record), seat).position;
				if (pos !== query.position) continue;
			}
			const item: HandSummaryItem = { ...base };
			if (hand.tournament) item.tournament = true;
			if (bookmark) item.bookmark = { tags: [...bookmark.tags], note: bookmark.note };
			found.push({ hand, seat, summary: item });
		}
		return found;
	}

	async summaries(
		playerId: string,
		query: HandQuery
	): Promise<{ items: HandSummaryItem[]; more: boolean }> {
		const found = this.filterMemory(playerId, query, query.limit + 1);
		return {
			items: found.slice(0, query.limit).map((x) => x.summary),
			more: found.length > query.limit
		};
	}

	async matching(playerId: string, query: HandQuery): Promise<PlayedHand[]> {
		return this.filterMemory(playerId, query, query.limit).map((x) => x.hand);
	}

	async getBookmark(playerId: string, handId: string): Promise<HandBookmark | null> {
		const n = number(handId);
		if (n === null) return null;
		const found = this.bookmarks.get(playerId)?.get(n);
		return found ? { tags: [...found.tags], note: found.note, updatedAt: found.updatedAt } : null;
	}

	async bookmarksOf(
		playerId: string,
		handIds: readonly string[]
	): Promise<Map<string, HandBookmark>> {
		const out = new Map<string, HandBookmark>();
		const mine = this.bookmarks.get(playerId);
		if (!mine) return out;
		for (const id of handIds) {
			const n = number(id);
			const found = n === null ? undefined : mine.get(n);
			if (found)
				out.set(id, { tags: [...found.tags], note: found.note, updatedAt: found.updatedAt });
		}
		return out;
	}

	async setBookmark(
		playerId: string,
		handId: string,
		tags: readonly string[],
		note: string,
		now = wallClock()
	): Promise<HandBookmark> {
		const n = number(handId);
		if (n === null) throw new Error(`bad hand id ${handId}`);
		let mine = this.bookmarks.get(playerId);
		if (!mine) this.bookmarks.set(playerId, (mine = new Map()));
		const stored: HandBookmark = { tags: [...tags], note, updatedAt: now };
		mine.set(n, stored);
		return { tags: [...stored.tags], note: stored.note, updatedAt: stored.updatedAt };
	}

	async deleteBookmark(playerId: string, handId: string): Promise<boolean> {
		const n = number(handId);
		if (n === null) return false;
		return this.bookmarks.get(playerId)?.delete(n) ?? false;
	}

	async get(handId: string): Promise<PlayedHand | null> {
		const n = number(handId);
		return n === null ? null : (this.kept.get(n) ?? null);
	}

	async stats(playerId: string, limit = STATS_HANDS, filter?: StatsFilter): Promise<StatsResponse> {
		return playerStats(
			await this.played(playerId, Number.MAX_SAFE_INTEGER),
			playerId,
			limit,
			filter
		);
	}

	async analytics(
		playerId: string,
		limit = STATS_HANDS,
		filter?: StatsFilter
	): Promise<ExtendedAnalyticsResponse> {
		const played = await this.played(playerId, Number.MAX_SAFE_INTEGER);
		return playerAnalytics(
			played,
			playerId,
			playerStats(played, playerId, limit, filter),
			limit,
			filter
		);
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
			const cfg = hand.record.config as JsonObject;
			if (cfg.run_it_twice === true || hand.record.house_rules === true) continue;
			const bigBlind = Number(cfg.big_blind);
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
		this.bookmarks.delete(playerId);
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

	private buildFilterWhere(playerId: string, query: HandQuery): SQL[] {
		const conditions: SQL[] = [sql`hp.player_id = ${playerId}`];
		const cutoff = number(query.before);
		if (cutoff !== null) conditions.push(sql`hp.hand_id < ${cutoff}`);
		if (query.kind) {
			conditions.push(
				sql`coalesce(h.format_kind, CASE WHEN t.practice THEN 'practice' WHEN t.tournament THEN 'tournament' ELSE 'cash' END) = ${query.kind}`
			);
		}
		if (query.stakesSmall != null) {
			conditions.push(sql`coalesce(h.small_blind, t.small_blind) = ${query.stakesSmall}`);
		}
		if (query.stakesBig != null) {
			conditions.push(sql`coalesce(hp.big_blind, t.big_blind) = ${query.stakesBig}`);
		}
		if (query.seats != null) {
			conditions.push(sql`coalesce(h.seat_count, t.seat_count) = ${query.seats}`);
		}
		if (query.result === 'won') {
			conditions.push(sql`hp.net > 0`);
		} else if (query.result === 'lost') {
			conditions.push(sql`hp.net < 0`);
		} else if (query.result === 'big') {
			conditions.push(
				sql`(abs(hp.net) >= ${BIG_SWING_BB} * coalesce(hp.big_blind, t.big_blind) OR coalesce(h.pot, hp.pot, 0) >= ${BIG_POT_BB} * coalesce(hp.big_blind, t.big_blind))`
			);
		}
		if (query.showdown != null) {
			conditions.push(sql`h.showdown = ${query.showdown}`);
		}
		if (query.position) {
			conditions.push(sql`hp.position = ${query.position}`);
		}
		if (query.opponent) {
			const pattern = `%${escapeLike(query.opponent.toLowerCase())}%`;
			conditions.push(
				sql`EXISTS (SELECT 1 FROM hand_players opp WHERE opp.hand_id = hp.hand_id AND opp.seat_no <> hp.seat_no AND lower(opp.display_name) LIKE ${pattern} ESCAPE '\\')`
			);
		}
		if (query.from != null) {
			conditions.push(sql`h.ended_at >= to_timestamp(${query.from})`);
		}
		if (query.to != null) {
			conditions.push(sql`h.ended_at <= to_timestamp(${query.to})`);
		}
		if (query.bookmarked === true) {
			conditions.push(sql`hb.hand_id IS NOT NULL`);
		} else if (query.bookmarked === false) {
			conditions.push(sql`hb.hand_id IS NULL`);
		}
		if (query.tag) {
			conditions.push(
				sql`hb.hand_id IS NOT NULL AND EXISTS (SELECT 1 FROM jsonb_array_elements_text(hb.tags) AS tag_val WHERE lower(tag_val) = lower(${query.tag}))`
			);
		}
		return conditions;
	}

	/**
	 * Indexed summary listing (P15.1): reads projected columns on `hands` and `hand_players`
	 * directly without loading `hand_histories` or calling `replayRecord`. Any legacy row
	 * not yet backfilled falls back to loading just that row's record.
	 */
	async summaries(
		playerId: string,
		query: HandQuery
	): Promise<{ items: HandSummaryItem[]; more: boolean }> {
		const conditions = this.buildFilterWhere(playerId, query);
		const result = await this.db.execute<{
			hand_id: number;
			table_id: string;
			table_name: string;
			hand_no: number;
			at: number | null;
			seat: number;
			seat_count: number | null;
			small_blind: number | null;
			big_blind: number | null;
			hole_cards: string | null;
			board_cards: string | null;
			pot: number | null;
			net: number;
			showdown: boolean | null;
			practice: boolean;
			tournament: boolean;
			format_kind: HandFormatKind | null;
			bm_tags: string[] | null;
			bm_note: string | null;
		}>(sql`
			SELECT
				hp.hand_id::float8 AS hand_id,
				h.table_id,
				t.name AS table_name,
				h.hand_no,
				extract(epoch FROM h.ended_at)::float8 AS at,
				hp.seat_no AS seat,
				h.seat_count,
				h.small_blind::float8 AS small_blind,
				hp.big_blind::float8 AS big_blind,
				hp.hole_cards,
				h.board_cards,
				coalesce(h.pot, hp.pot)::float8 AS pot,
				hp.net::float8 AS net,
				h.showdown,
				t.practice,
				t.tournament,
				h.format_kind,
				hb.tags AS bm_tags,
				hb.note AS bm_note
			FROM hand_players hp
			JOIN hands h ON h.id = hp.hand_id
			JOIN poker_tables t ON t.id = h.table_id
			LEFT JOIN hand_bookmarks hb ON hb.player_id = hp.player_id AND hb.hand_id = hp.hand_id
			WHERE ${sql.join(conditions, sql` AND `)}
			ORDER BY hp.hand_id DESC
			LIMIT ${query.limit + 1}
		`);
		const more = result.rows.length > query.limit;
		const page = result.rows.slice(0, query.limit);
		const missingIds = page
			.filter(
				(r) =>
					r.seat_count === null ||
					r.small_blind === null ||
					r.big_blind === null ||
					r.hole_cards === null ||
					r.board_cards === null ||
					r.pot === null ||
					r.showdown === null
			)
			.map((r) => Number(r.hand_id));
		const fallback = new Map<string, PlayedHand>();
		if (missingIds.length) {
			for (const played of await this.load(missingIds)) fallback.set(played.handId, played);
		}
		const items: HandSummaryItem[] = [];
		for (const row of page) {
			const handId = String(row.hand_id);
			let summary: HandSummaryItem;
			if (
				row.seat_count !== null &&
				row.small_blind !== null &&
				row.big_blind !== null &&
				row.hole_cards !== null &&
				row.board_cards !== null &&
				row.pot !== null &&
				row.showdown !== null
			) {
				summary = {
					hand_id: handId,
					table_id: row.table_id,
					table_name: row.table_name,
					hand_no: row.hand_no,
					at: row.at ?? 0,
					seat: row.seat,
					seat_count: row.seat_count,
					small_blind: row.small_blind,
					big_blind: row.big_blind,
					cards: toCards(decodeCards(row.hole_cards)),
					board: toCards(decodeCards(row.board_cards)),
					pot: row.pot,
					net: row.net,
					showdown: row.showdown,
					practice: row.practice
				};
			} else {
				const played = fallback.get(handId);
				if (!played) continue;
				summary = { ...handSummary(played, row.seat) };
			}
			if (row.tournament || row.format_kind === 'tournament') summary.tournament = true;
			if (row.bm_tags !== null) {
				summary.bookmark = { tags: [...row.bm_tags], note: row.bm_note ?? '' };
			}
			items.push(summary);
		}
		return { items, more };
	}

	async matching(playerId: string, query: HandQuery): Promise<PlayedHand[]> {
		const conditions = this.buildFilterWhere(playerId, query);
		const result = await this.db.execute<{ hand_id: number }>(sql`
			SELECT hp.hand_id::float8 AS hand_id
			FROM hand_players hp
			JOIN hands h ON h.id = hp.hand_id
			JOIN poker_tables t ON t.id = h.table_id
			LEFT JOIN hand_bookmarks hb ON hb.player_id = hp.player_id AND hb.hand_id = hp.hand_id
			WHERE ${sql.join(conditions, sql` AND `)}
			ORDER BY hp.hand_id DESC
			LIMIT ${query.limit}
		`);
		return this.load(result.rows.map((r) => Number(r.hand_id)));
	}

	async getBookmark(playerId: string, handId: string): Promise<HandBookmark | null> {
		const n = number(handId);
		if (n === null) return null;
		const [row] = await this.db
			.select({
				tags: handBookmarks.tags,
				note: handBookmarks.note,
				updatedAt: epochOf(handBookmarks.updatedAt)
			})
			.from(handBookmarks)
			.where(and(eq(handBookmarks.playerId, playerId), eq(handBookmarks.handId, n)));
		return row ? { tags: [...row.tags], note: row.note, updatedAt: row.updatedAt ?? 0 } : null;
	}

	async bookmarksOf(
		playerId: string,
		handIds: readonly string[]
	): Promise<Map<string, HandBookmark>> {
		const out = new Map<string, HandBookmark>();
		const nums = handIds.map((id) => number(id)).filter((n): n is number => n !== null);
		if (!nums.length) return out;
		const rows = await this.db
			.select({
				handId: handBookmarks.handId,
				tags: handBookmarks.tags,
				note: handBookmarks.note,
				updatedAt: epochOf(handBookmarks.updatedAt)
			})
			.from(handBookmarks)
			.where(and(eq(handBookmarks.playerId, playerId), inArray(handBookmarks.handId, nums)));
		for (const row of rows) {
			out.set(String(row.handId), {
				tags: [...row.tags],
				note: row.note,
				updatedAt: row.updatedAt ?? 0
			});
		}
		return out;
	}

	async setBookmark(
		playerId: string,
		handId: string,
		tags: readonly string[],
		note: string,
		now = wallClock()
	): Promise<HandBookmark> {
		const n = number(handId);
		if (n === null) throw new Error(`bad hand id ${handId}`);
		const updatedAt = new Date(now * 1000);
		await this.db
			.insert(handBookmarks)
			.values({
				playerId,
				handId: n,
				tags: [...tags],
				note,
				createdAt: updatedAt,
				updatedAt
			})
			.onConflictDoUpdate({
				target: [handBookmarks.playerId, handBookmarks.handId],
				set: { tags: [...tags], note, updatedAt }
			});
		return { tags: [...tags], note, updatedAt: now };
	}

	async deleteBookmark(playerId: string, handId: string): Promise<boolean> {
		const n = number(handId);
		if (n === null) return false;
		const gone = await this.db
			.delete(handBookmarks)
			.where(and(eq(handBookmarks.playerId, playerId), eq(handBookmarks.handId, n)))
			.returning({ handId: handBookmarks.handId });
		return gone.length > 0;
	}

	async get(handId: string): Promise<PlayedHand | null> {
		const n = number(handId);
		if (n === null) return null;
		const [found] = await this.load([n]);
		return found ?? null;
	}

	private statsFilterSql(filter?: StatsFilter): SQL[] {
		const conditions: SQL[] = [];
		if (!filter) return conditions;
		if (filter.since != null) {
			conditions.push(sql`h.ended_at >= to_timestamp(${filter.since})`);
		}
		if (filter.stakesSmall != null) {
			conditions.push(sql`coalesce(h.small_blind, t.small_blind) = ${filter.stakesSmall}`);
		}
		if (filter.stakesBig != null) {
			conditions.push(sql`hp.big_blind = ${filter.stakesBig}`);
		}
		if (filter.size === 'hu') {
			conditions.push(sql`coalesce(hp.dealt_count, h.seat_count, t.seat_count) = 2`);
		} else if (filter.size === '6max') {
			conditions.push(sql`coalesce(hp.dealt_count, h.seat_count, t.seat_count) BETWEEN 3 AND 6`);
		} else if (filter.size === '9max') {
			conditions.push(sql`coalesce(hp.dealt_count, h.seat_count, t.seat_count) >= 7`);
		}
		if (filter.opponents === 'humans') {
			conditions.push(
				sql`EXISTS (SELECT 1 FROM hand_players opp WHERE opp.hand_id = hp.hand_id AND opp.seat_no <> hp.seat_no AND opp.player_id IS NOT NULL)`
			);
		} else if (filter.opponents === 'bots') {
			conditions.push(
				sql`NOT EXISTS (SELECT 1 FROM hand_players opp WHERE opp.hand_id = hp.hand_id AND opp.seat_no <> hp.seat_no AND opp.player_id IS NOT NULL)`
			);
		}
		return conditions;
	}

	/**
	 * One aggregate over the columns the table store writes with each hand (P6A.4, P15.2): the
	 * newest `limit` wallet hands matching `filter`, summed by big blind, and the number of
	 * practice hands, up to as many. A row not yet filled by `fillSeatStats` waits out.
	 */
	async stats(playerId: string, limit = STATS_HANDS, filter?: StatsFilter): Promise<StatsResponse> {
		const extra = this.statsFilterSql(filter);
		const walletWhere = sql.join(
			[
				sql`hp.player_id = ${playerId}`,
				sql`NOT t.practice`,
				sql`NOT t.tournament`,
				sql`hp.big_blind IS NOT NULL`,
				...extra
			],
			sql` AND `
		);
		const result = await this.db.execute<{
			big_blind: number | null;
			hands: number;
			net: number;
			vpip: number;
			pfr: number;
		}>(sql`
			WITH wallet AS (
				SELECT hp.net, hp.big_blind, hp.vpip, hp.pfr
				FROM hand_players hp
				JOIN hands h ON h.id = hp.hand_id
				JOIN poker_tables t ON t.id = h.table_id
				WHERE ${walletWhere}
				ORDER BY hp.hand_id DESC LIMIT ${limit}
			)
			SELECT big_blind::float8 AS big_blind, count(*)::int AS hands, sum(net)::float8 AS net,
				(count(*) FILTER (WHERE vpip))::int AS vpip, (count(*) FILTER (WHERE pfr))::int AS pfr
			FROM wallet GROUP BY big_blind
			UNION ALL
			SELECT NULL, (
				SELECT count(*) FROM (
					SELECT 1 FROM hand_players hp
					JOIN hands h ON h.id = hp.hand_id
					JOIN poker_tables t ON t.id = h.table_id
					WHERE hp.player_id = ${playerId} AND t.practice
					LIMIT ${limit}
				) p
			)::int, 0, 0, 0
		`);
		let practice = 0;
		const groups = [];
		for (const row of result.rows) {
			if (row.big_blind === null) practice = row.hands;
			else groups.push({ ...row, bigBlind: row.big_blind });
		}
		return statsFromGroups(groups, practice);
	}

	/**
	 * The analytics (P11.3, P15.2) from the columns stored with each hand, newest wallet hands
	 * first, in a single wallet-hand scan (computing `stats` from the same loaded rows instead
	 * of scanning 10k rows twice).
	 */
	async analytics(
		playerId: string,
		limit = STATS_HANDS,
		filter?: StatsFilter
	): Promise<ExtendedAnalyticsResponse> {
		const extra = this.statsFilterSql(filter);
		const where = sql.join(
			[
				sql`hp.player_id = ${playerId}`,
				sql`NOT t.practice`,
				sql`NOT t.tournament`,
				sql`hp.street_seen IS NOT NULL`,
				sql`hp.big_blind IS NOT NULL`,
				...extra
			],
			sql` AND `
		);
		const [result, practiceRes] = await Promise.all([
			this.db.execute<{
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
				all_in_ev_net: number | null;
				showdown_net: number | null;
				non_showdown_net: number | null;
				dealt_count: number | null;
				cbet_chance: boolean | null;
				cbet: boolean | null;
				fold_to_cbet_chance: boolean | null;
				fold_to_cbet: boolean | null;
				fold_to_3bet_chance: boolean | null;
				fold_to_3bet: boolean | null;
				four_bet_chance: boolean | null;
				four_bet: boolean | null;
				steal_chance: boolean | null;
				steal: boolean | null;
				fold_to_steal_chance: boolean | null;
				fold_to_steal: boolean | null;
				wwsf_won: boolean | null;
				limp_chance: boolean | null;
				limp: boolean | null;
				check_raise_chances: number | null;
				check_raises: number | null;
				folded_street: number | null;
				seat_count: number | null;
			}>(sql`
				SELECT hp.hand_id::float8 AS hand_id, extract(epoch FROM h.ended_at)::float8 AS at,
					hp.net::float8 AS net, hp.big_blind::float8 AS big_blind, hp.vpip, hp.pfr, hp.position,
					hp.three_bet_chance, hp.three_bet, hp.street_seen, hp.showdown, hp.showdown_won,
					hp.pot::float8 AS pot, hp.flop_bets, hp.flop_calls, hp.turn_bets, hp.turn_calls,
					hp.river_bets, hp.river_calls,
					hp.all_in_ev_net::float8 AS all_in_ev_net,
					hp.showdown_net::float8 AS showdown_net,
					hp.non_showdown_net::float8 AS non_showdown_net,
					hp.dealt_count, hp.cbet_chance, hp.cbet, hp.fold_to_cbet_chance, hp.fold_to_cbet,
					hp.fold_to_3bet_chance, hp.fold_to_3bet, hp.four_bet_chance, hp.four_bet,
					hp.steal_chance, hp.steal, hp.fold_to_steal_chance, hp.fold_to_steal,
					hp.wwsf_won, hp.limp_chance, hp.limp, hp.check_raise_chances, hp.check_raises,
					hp.folded_street, coalesce(h.seat_count, t.seat_count) AS seat_count
				FROM hand_players hp
				JOIN hands h ON h.id = hp.hand_id
				JOIN poker_tables t ON t.id = h.table_id
				WHERE ${where}
				ORDER BY hp.hand_id DESC LIMIT ${limit}
			`),
			this.db.execute<{ n: number }>(sql`
				SELECT count(*)::int AS n FROM (
					SELECT 1 FROM hand_players hp
					JOIN hands h ON h.id = hp.hand_id
					JOIN poker_tables t ON t.id = h.table_id
					WHERE hp.player_id = ${playerId} AND t.practice
					LIMIT ${limit}
				) p
			`)
		]);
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
				calls: [r.flop_calls, r.turn_calls, r.river_calls],
				allInEvNet: r.all_in_ev_net ?? r.net,
				showdownNet: r.showdown_net ?? (r.showdown ? r.net : 0),
				nonShowdownNet: r.non_showdown_net ?? (r.showdown ? 0 : r.net),
				dealtCount: r.dealt_count ?? r.seat_count ?? 6,
				cbetChance: r.cbet_chance ?? false,
				cbet: r.cbet ?? false,
				foldToCbetChance: r.fold_to_cbet_chance ?? false,
				foldToCbet: r.fold_to_cbet ?? false,
				foldToThreeBetChance: r.fold_to_3bet_chance ?? false,
				foldToThreeBet: r.fold_to_3bet ?? false,
				fourBetChance: r.four_bet_chance ?? false,
				fourBet: r.four_bet ?? false,
				stealChance: r.steal_chance ?? false,
				steal: r.steal ?? false,
				foldToStealChance: r.fold_to_steal_chance ?? false,
				foldToSteal: r.fold_to_steal ?? false,
				wwsfWon: r.wwsf_won ?? (r.street_seen >= 1 && r.net > 0),
				limpChance: r.limp_chance ?? false,
				limp: r.limp ?? false,
				checkRaiseChances: r.check_raise_chances ?? 0,
				checkRaises: r.check_raises ?? 0,
				foldedStreet: r.folded_street
			}
		}));
		const practice = practiceRes.rows[0]?.n ?? 0;
		return deepAnalyticsOf(rows, statsFromAnalyticsHands(rows, practice));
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
				AND NOT EXISTS (
					SELECT 1 FROM hand_histories hh
					WHERE hh.hand_id = h.id
						AND (hh.record->'config'->>'run_it_twice' = 'true' OR hh.record->>'house_rules' = 'true')
				)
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
		await this.db.delete(handBookmarks).where(eq(handBookmarks.playerId, playerId));
		await this.db
			.update(handPlayers)
			.set({ playerId: DELETED_PLAYER, displayName: DELETED_NAME })
			.where(eq(handPlayers.playerId, playerId));
	}
}

/** The analytics columns of a seat's `hand_players` row (P11.3, P15.2), or nulls without stats. */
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
		riverCalls: stats?.calls[2] ?? null,
		allInEvNet: stats?.allInEvNet ?? null,
		showdownNet: stats?.showdownNet ?? null,
		nonShowdownNet: stats?.nonShowdownNet ?? null,
		dealtCount: stats?.dealtCount ?? null,
		cbetChance: stats?.cbetChance ?? null,
		cbet: stats?.cbet ?? null,
		foldToCbetChance: stats?.foldToCbetChance ?? null,
		foldToCbet: stats?.foldToCbet ?? null,
		foldToThreeBetChance: stats?.foldToThreeBetChance ?? null,
		foldToThreeBet: stats?.foldToThreeBet ?? null,
		fourBetChance: stats?.fourBetChance ?? null,
		fourBet: stats?.fourBet ?? null,
		stealChance: stats?.stealChance ?? null,
		steal: stats?.steal ?? null,
		foldToStealChance: stats?.foldToStealChance ?? null,
		foldToSteal: stats?.foldToSteal ?? null,
		wwsfWon: stats?.wwsfWon ?? null,
		limpChance: stats?.limpChance ?? null,
		limp: stats?.limp ?? null,
		checkRaiseChances: stats?.checkRaiseChances ?? null,
		checkRaises: stats?.checkRaises ?? null,
		foldedStreet: stats?.foldedStreet ?? null
	};
}

/**
 * Fill the stats columns (P6A.4) of `hand_players` rows stored before them, the analytics
 * columns (P11.3, P15.2) of people's rows stored before those, and the P15.1 summary
 * projection columns, by replaying each hand once, `batch` hands at a time.
 * `build/migrate.js` runs it after migrating, and the server once more as it starts, for
 * hands the release before stored in between. Safe to run beside a live server: it only
 * fills empty rows. Returns the number of hands filled; a hand whose record does not
 * replay is logged by its id and left for the next run.
 */
export async function fillSeatStats(
	db: Database,
	options: { batch?: number; log?: (message: string) => void } = {}
): Promise<number> {
	const touched = new Set<number>();
	await fillPass(db, sql`hp.big_blind IS NULL`, options, touched);
	await fillPass(db, sql`hp.street_seen IS NULL AND hp.player_id IS NOT NULL`, options, touched);
	await fillPass(db, sql`hp.all_in_ev_net IS NULL AND hp.player_id IS NOT NULL`, options, touched);
	await fillHandSummaries(db, options, touched);
	return touched.size;
}

/**
 * Backfill the P15.1 summary projection columns on `hands` (`seat_count`, `small_blind`,
 * `board_cards`, `showdown`, `format_kind`, `pot`) and `hand_players.hole_cards` for
 * finished hands stored before P15.1. Safe to run beside a live server: touches only
 * unfilled rows in batches.
 */
export async function fillHandSummaries(
	db: Database,
	options: { batch?: number; log?: (message: string) => void } = {},
	touched: Set<number> = new Set()
): Promise<number> {
	const batch = options.batch ?? 500;
	let after = 0;
	let filled = 0;
	for (;;) {
		const due = await db.execute<{ hand_id: number; practice: boolean; tournament: boolean }>(sql`
			SELECT h.id::float8 AS hand_id, t.practice, t.tournament
			FROM hands h
			JOIN poker_tables t ON t.id = h.table_id
			WHERE h.ended_at IS NOT NULL
				AND h.id > ${after}
				AND (
					h.format_kind IS NULL
					OR h.seat_count IS NULL
					OR EXISTS (
						SELECT 1 FROM hand_players hp
						WHERE hp.hand_id = h.id AND hp.hole_cards IS NULL AND hp.player_id IS NOT NULL
					)
				)
			ORDER BY h.id
			LIMIT ${batch}
		`);
		if (!due.rows.length) return filled;
		const ids = due.rows.map((row) => Number(row.hand_id));
		const flags = new Map<number, { practice: boolean; tournament: boolean }>(
			due.rows.map((row) => [
				Number(row.hand_id),
				{ practice: row.practice, tournament: row.tournament }
			])
		);
		after = ids[ids.length - 1];
		const records = await db
			.select({ handId: handHistories.handId, record: handHistories.record })
			.from(handHistories)
			.where(inArray(handHistories.handId, ids));
		const states = new Map<number, HandState>();
		for (const { handId, record } of records) {
			try {
				states.set(handId, replayRecord(record as JsonObject));
			} catch (error) {
				options.log?.(`hand ${handId} did not replay: ${(error as Error).message}`);
			}
		}
		const handValues = [];
		const seatValues = [];
		for (const [handId, state] of states) {
			if (state.result === null) continue;
			const proj = handProjection(state);
			const f = flags.get(handId) ?? { practice: false, tournament: false };
			const kind = formatKindOf(f.practice, f.tournament);
			handValues.push(
				sql`(${handId}::bigint, ${proj.seatCount}::smallint, ${proj.smallBlind}::bigint,
					${proj.boardCards}::text, ${proj.showdown}::boolean, ${kind}::varchar,
					${proj.pot}::bigint)`
			);
			for (let seat = 0; seat < state.holeCards.length; seat++) {
				if (!state.dealtIn[seat]) continue;
				const hole = encodeCards(state.holeCards[seat]);
				seatValues.push(sql`(${handId}::bigint, ${seat}::smallint, ${hole}::text)`);
			}
			touched.add(handId);
		}
		if (handValues.length) {
			await db.execute(sql`
				UPDATE hands AS h SET
					seat_count = coalesce(h.seat_count, v.seat_count),
					small_blind = coalesce(h.small_blind, v.small_blind),
					board_cards = coalesce(h.board_cards, v.board_cards),
					showdown = coalesce(h.showdown, v.showdown),
					format_kind = coalesce(h.format_kind, v.format_kind),
					pot = coalesce(h.pot, v.pot)
				FROM (VALUES ${sql.join(handValues, sql`, `)}) AS v(
					id, seat_count, small_blind, board_cards, showdown, format_kind, pot
				)
				WHERE h.id = v.id
			`);
		}
		if (seatValues.length) {
			await db.execute(sql`
				UPDATE hand_players AS hp SET
					hole_cards = coalesce(hp.hole_cards, v.hole_cards)
				FROM (VALUES ${sql.join(seatValues, sql`, `)}) AS v(hand_id, seat_no, hole_cards)
				WHERE hp.hand_id = v.hand_id AND hp.seat_no = v.seat_no AND hp.hole_cards IS NULL
			`);
		}
		filled += states.size;
	}
}

/** One pass of {@link fillSeatStats} over the rows `empty` (on `hp`) picks. */
async function fillPass(
	db: Database,
	empty: SQL,
	options: { batch?: number; log?: (message: string) => void },
	touched: Set<number> = new Set()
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
		const states = new Map<number, { state: HandState; ev: number[] }>();
		for (const { handId, record } of records) {
			try {
				const state = replayRecord(record as JsonObject);
				states.set(handId, { state, ev: allInEvWinnings(state) });
			} catch (error) {
				options.log?.(`hand ${handId} did not replay: ${(error as Error).message}`);
			}
		}
		const values = rows.rows.flatMap((row) => {
			const handId = Number(row.hand_id);
			const seat = row.seat_no;
			const entry = states.get(handId);
			if (!entry) return [];
			const s = seatStats(entry.state, seat, entry.ev);
			return [
				sql`(${handId}::bigint, ${seat}::smallint, ${s.bigBlind}::bigint, ${s.vpip}::boolean,
					${s.pfr}::boolean, ${s.position}::varchar, ${s.threeBetChance}::boolean,
					${s.threeBet}::boolean, ${s.streetSeen}::smallint, ${s.showdown}::boolean,
					${s.showdownWon}::boolean, ${s.pot}::bigint, ${s.bets[0]}::smallint,
					${s.calls[0]}::smallint, ${s.bets[1]}::smallint, ${s.calls[1]}::smallint,
					${s.bets[2]}::smallint, ${s.calls[2]}::smallint, ${s.allInEvNet}::double precision,
					${s.showdownNet}::bigint, ${s.nonShowdownNet}::bigint, ${s.dealtCount}::smallint,
					${s.cbetChance}::boolean, ${s.cbet}::boolean, ${s.foldToCbetChance}::boolean,
					${s.foldToCbet}::boolean, ${s.foldToThreeBetChance}::boolean,
					${s.foldToThreeBet}::boolean, ${s.fourBetChance}::boolean, ${s.fourBet}::boolean,
					${s.stealChance}::boolean, ${s.steal}::boolean, ${s.foldToStealChance}::boolean,
					${s.foldToSteal}::boolean, ${s.wwsfWon}::boolean, ${s.limpChance}::boolean,
					${s.limp}::boolean, ${s.checkRaiseChances}::smallint, ${s.checkRaises}::smallint,
					${s.foldedStreet}::smallint)`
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
					river_calls = v.river_calls, all_in_ev_net = v.all_in_ev_net,
					showdown_net = v.showdown_net, non_showdown_net = v.non_showdown_net,
					dealt_count = v.dealt_count, cbet_chance = v.cbet_chance, cbet = v.cbet,
					fold_to_cbet_chance = v.fold_to_cbet_chance, fold_to_cbet = v.fold_to_cbet,
					fold_to_3bet_chance = v.fold_to_3bet_chance, fold_to_3bet = v.fold_to_3bet,
					four_bet_chance = v.four_bet_chance, four_bet = v.four_bet,
					steal_chance = v.steal_chance, steal = v.steal,
					fold_to_steal_chance = v.fold_to_steal_chance, fold_to_steal = v.fold_to_steal,
					wwsf_won = v.wwsf_won, limp_chance = v.limp_chance, limp = v.limp,
					check_raise_chances = v.check_raise_chances, check_raises = v.check_raises,
					folded_street = v.folded_street
				FROM (VALUES ${sql.join(values, sql`, `)}) AS v(hand_id, seat_no, big_blind, vpip, pfr,
					position, three_bet_chance, three_bet, street_seen, showdown, showdown_won, pot,
					flop_bets, flop_calls, turn_bets, turn_calls, river_bets, river_calls,
					all_in_ev_net, showdown_net, non_showdown_net, dealt_count, cbet_chance, cbet,
					fold_to_cbet_chance, fold_to_cbet, fold_to_3bet_chance, fold_to_3bet,
					four_bet_chance, four_bet, steal_chance, steal, fold_to_steal_chance,
					fold_to_steal, wwsf_won, limp_chance, limp, check_raise_chances, check_raises,
					folded_street)
				WHERE hp.hand_id = v.hand_id AND hp.seat_no = v.seat_no AND ${empty}
			`);
		}
		for (const handId of states.keys()) touched.add(handId);
		filled += states.size;
	}
}
