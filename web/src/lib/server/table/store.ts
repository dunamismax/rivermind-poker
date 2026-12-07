// Durable tables in PostgreSQL: a port of rivermind/server/store.py (P4B.5b),
// writing the same rows, so either server restores the other's tables.
//
// `TableStore` keeps each open table's snapshot (`tableToDict`) in
// `poker_tables.state`, mirrors its occupied seats into `seats`, records every
// hand dealt in `hands` and stores each finished hand's replayable history in
// `hand_histories`, with who played each seat in `hand_players` (P4.6).
// `TableSaver` is the runner hook that saves a table after every change and
// before anyone hears of it, so a player never sees a state the server could
// lose. At start-up `loadOpen` returns the tables to restore. A closed table
// keeps its row and hands but drops its state.
//
// If a save fails the table keeps playing from memory, the failure is logged
// and the next save catches up, finished hands included.
//
// Chips that leave a table for a wallet (P4.2) are paid in the same
// transaction as the save that took them off the table, so a crash can never
// pay them twice or lose them. A practice table (P6.0b) pays nothing: its
// chips never came from a wallet. Its row is marked `practice`, so its hands
// stay out of competitive stats. A tournament table's row is marked `tournament`
// (P11.6, P12.1), keeping its tournament-chip hands out of cash stats without
// mislabeling them as practice; its prizes and entries given back are paid, and
// each person's finish stored in `tournament_results`, with the save that set them.

import { and, asc, eq, isNotNull, notInArray, sql } from 'drizzle-orm';
import {
	detailColumns,
	formatKindOf,
	handProjection,
	seatRecords,
	type HandProjection,
	type HandSeatRecord
} from '../api/hands.ts';
import {
	applyEntry,
	creditsFor,
	UnknownPlayer,
	type Credit,
	type Executor
} from '../api/wallet.ts';
import type { Database } from '../db/index.ts';
import {
	handHistories,
	handPlayers,
	hands,
	pokerTables,
	seats,
	tournamentResults,
	tournaments
} from '../db/schema.ts';
import { FORMAT as HISTORY_FORMAT, handRecord, type JsonObject } from '../engine/history.ts';
import { withDeal } from './deal.ts';
import type { Log, TableRunner, TournamentCredit, TournamentResult } from './runner.ts';
import { consoleLog } from './runner.ts';
import { FORMAT as SNAPSHOT_FORMAT, READABLE, tableToDict } from './snapshot.ts';
import type { HandRabbitHunt, HandReveal, Table, TableEvent } from './table.ts';

export interface FinishedHand {
	handNo: number;
	button: number;
	/** A `history.handRecord` document. */
	record: JsonObject;
	/** Who played each seat dealt in (P4.6). */
	seats: readonly HandSeatRecord[];
	/** Indexed summary projection written with the hand (P15.1). */
	projection?: HandProjection;
}

export interface SavedTable {
	tableId: string;
	name: string;
	state: Record<string, unknown>;
}

export interface SeatRow {
	seatNo: number;
	displayName: string;
	botKind: string | null;
	stack: number;
	sittingOut: boolean;
}

export function seatRows(table: Table): SeatRow[] {
	return table.players().map(([seat, player]) => ({
		seatNo: seat,
		displayName: player.name,
		botKind: player.bot,
		stack: table.stackOf(seat),
		sittingOut: player.sittingOut
	}));
}

export interface Save {
	tableId: string;
	name: string;
	/** The snapshot, with the lobby settings under `lobby`. */
	state: Record<string, unknown>;
	seats: readonly SeatRow[];
	/** The hand in the snapshot, if any. */
	current: { handNo: number; button: number } | null;
	/** Hands that ended since the last save. */
	finished?: readonly FinishedHand[];
	/** Voluntary post-hand reveals since the last save (P8.1). */
	reveals?: readonly HandReveal[];
	/** Post-hand rabbit-hunt reveals since the last save (P14.1, D-8 deal proof). */
	rabbitHunts?: readonly HandRabbitHunt[];
	/** Chips people took away since the last save, and tournaments' prizes and refunds. */
	credits?: readonly Credit[];
	/** People's tournament finishes since the last save (P11.6). */
	results?: readonly TournamentResult[];
}

/** What a runner's saver needs from a store; tests substitute their own. */
export interface TableStorage {
	save(save: Save): Promise<void>;
	close(
		tableId: string,
		credits?: readonly Credit[],
		finished?: readonly FinishedHand[],
		results?: readonly TournamentResult[]
	): Promise<void>;
	loadOpen(): Promise<SavedTable[]>;
}

export class TableStore implements TableStorage {
	readonly db: Database;
	private readonly log: Log;

	constructor(db: Database, log: Log = consoleLog) {
		this.db = db;
		this.log = log;
	}

	/** Save a table's snapshot, its seats, its hands and its wallet credits in one transaction. */
	async save(save: Save): Promise<void> {
		const { tableId, name, state } = save;
		const config = state.config as Record<string, number>;
		const lobby = (state.lobby ?? {}) as Record<string, unknown>;
		await this.db.transaction(async (tx) => {
			await this.pay(tx, save.credits ?? []);
			await tx
				.insert(pokerTables)
				.values({
					id: tableId,
					name,
					seatCount: config.seat_count,
					smallBlind: config.small_blind,
					bigBlind: config.big_blind,
					ante: config.ante,
					minBuyIn: config.min_buy_in,
					maxBuyIn: config.max_buy_in,
					status: 'open',
					state,
					stateFormat: SNAPSHOT_FORMAT,
					practice: typeof lobby.practice === 'string',
					tournament: lobby.tournament !== undefined,
					clubId: typeof lobby.club_id === 'string' ? lobby.club_id : null
				})
				.onConflictDoUpdate({
					target: pokerTables.id,
					set: { name, state, stateFormat: SNAPSHOT_FORMAT, updatedAt: sql`now()` },
					setWhere: eq(pokerTables.status, 'open')
				});
			const occupied = save.seats.map((row) => row.seatNo);
			await tx
				.delete(seats)
				.where(
					occupied.length
						? and(eq(seats.tableId, tableId), notInArray(seats.seatNo, occupied))
						: eq(seats.tableId, tableId)
				);
			// Every seat in one statement (P6A.6), not a round trip each.
			if (save.seats.length) {
				await tx
					.insert(seats)
					.values(
						save.seats.map((row) => ({
							tableId,
							seatNo: row.seatNo,
							displayName: row.displayName,
							isBot: row.botKind !== null,
							botKind: row.botKind,
							stack: row.stack,
							sittingOut: row.sittingOut
						}))
					)
					.onConflictDoUpdate({
						target: [seats.tableId, seats.seatNo],
						set: {
							// A different occupant is a new arrival. SET sees the old row.
							joinedAt: sql`CASE WHEN ${seats.displayName} = excluded.display_name THEN ${seats.joinedAt} ELSE now() END`,
							displayName: sql`excluded.display_name`,
							isBot: sql`excluded.is_bot`,
							botKind: sql`excluded.bot_kind`,
							stack: sql`excluded.stack`,
							sittingOut: sql`excluded.sitting_out`
						}
					});
			}
			await this.storeHands(tx, tableId, save.finished ?? []);
			await this.storeResults(tx, save.results ?? []);
			for (const reveal of save.reveals ?? []) {
				await tx.execute(sql`
					UPDATE hand_histories AS hh
					SET record = jsonb_set(hh.record, '{voluntary_shown}', ${JSON.stringify(reveal.shown)}::jsonb, true)
					FROM hands AS h
					WHERE hh.hand_id = h.id AND h.table_id = ${tableId} AND h.hand_no = ${reveal.handNo}
				`);
			}
			for (const hunt of save.rabbitHunts ?? []) {
				await tx.execute(sql`
					UPDATE hand_histories AS hh
					SET record = jsonb_set(hh.record, '{rabbit_hunt_cards}', ${JSON.stringify(hunt.cards)}::jsonb, true)
					FROM hands AS h
					WHERE hh.hand_id = h.id AND h.table_id = ${tableId} AND h.hand_no = ${hunt.handNo}
				`);
			}
			if (save.current !== null) {
				await tx
					.insert(hands)
					.values({ tableId, handNo: save.current.handNo, button: save.current.button })
					.onConflictDoNothing({ target: [hands.tableId, hands.handNo] });
			}
		});
	}

	/**
	 * Mark a table closed: it is not restored again, and its state is dropped.
	 * `credits` pay back the chips of anyone still seated, in the same transaction.
	 */
	async close(
		tableId: string,
		credits: readonly Credit[] = [],
		finished: readonly FinishedHand[] = [],
		results: readonly TournamentResult[] = []
	): Promise<void> {
		await this.db.transaction(async (tx) => {
			await this.pay(tx, credits);
			await this.storeResults(tx, results);
			// Hands that ended after the last save that succeeded (P6A.6).
			await this.storeHands(tx, tableId, finished);
			await tx
				.update(pokerTables)
				.set({ status: 'closed', state: null, stateFormat: null, updatedAt: sql`now()` })
				.where(eq(pokerTables.id, tableId));
			await tx.delete(seats).where(eq(seats.tableId, tableId));
		});
	}

	/** Every open table with a saved state, oldest first. */
	async loadOpen(): Promise<SavedTable[]> {
		const rows = await this.db
			.select({
				id: pokerTables.id,
				name: pokerTables.name,
				state: pokerTables.state,
				stateFormat: pokerTables.stateFormat
			})
			.from(pokerTables)
			.where(and(eq(pokerTables.status, 'open'), isNotNull(pokerTables.state)))
			.orderBy(asc(pokerTables.createdAt), asc(pokerTables.id));
		const saved: SavedTable[] = [];
		for (const row of rows) {
			if (row.stateFormat === null || !READABLE.has(row.stateFormat) || row.state === null) {
				this.log.warn(
					`Table ${row.id} has snapshot format ${row.stateFormat}, which this server cannot restore`
				);
				continue;
			}
			saved.push({ tableId: row.id, name: row.name, state: row.state });
		}
		return saved;
	}

	/**
	 * Save a multi-table tournament's coordinator state (P11.6), paying its prizes or
	 * refunds and storing its finishes in the same transaction. A cancelled one's row goes.
	 */
	async saveTournament(
		state: { id: string; status: string; club_id?: string | null },
		credits: readonly TournamentCredit[],
		results: readonly TournamentResult[]
	): Promise<void> {
		await this.db.transaction(async (tx) => {
			await this.pay(tx, credits);
			await this.storeResults(tx, results);
			if (state.status === 'cancelled') {
				await tx.delete(tournaments).where(eq(tournaments.id, state.id));
				return;
			}
			const json = state as unknown as Record<string, unknown>;
			const clubId = typeof state.club_id === 'string' ? state.club_id : null;
			await tx
				.insert(tournaments)
				.values({ id: state.id, status: state.status, state: json, clubId })
				.onConflictDoUpdate({
					target: tournaments.id,
					set: { status: state.status, state: json, clubId, updatedAt: sql`now()` }
				});
		});
	}

	/** The tournaments still registering or running, and finished ones less than a day old. */
	async loadTournaments(): Promise<unknown[]> {
		const rows = await this.db
			.select({ state: tournaments.state })
			.from(tournaments)
			.where(
				sql`${tournaments.status} IN ('registering', 'running') OR (${tournaments.status} = 'finished' AND ${tournaments.updatedAt} > now() - interval '1 day')`
			)
			.orderBy(asc(tournaments.createdAt));
		return rows.map((row) => row.state);
	}

	/** The stored history document of a finished hand. */
	async history(tableId: string, handNo: number): Promise<Record<string, unknown> | null> {
		const rows = await this.db
			.select({ record: handHistories.record })
			.from(handHistories)
			.innerJoin(hands, eq(hands.id, handHistories.handId))
			.where(and(eq(hands.tableId, tableId), eq(hands.handNo, handNo)));
		return rows[0]?.record ?? null;
	}

	/** Store finished hands and their histories; a hand stored already is left as it is. */
	private async storeHands(
		tx: Executor,
		tableId: string,
		finished: readonly FinishedHand[]
	): Promise<void> {
		if (!finished.length) return;
		const [tableRow] = await tx
			.select({ practice: pokerTables.practice, tournament: pokerTables.tournament })
			.from(pokerTables)
			.where(eq(pokerTables.id, tableId));
		const formatKind = tableRow ? formatKindOf(tableRow.practice, tableRow.tournament) : null;
		for (const hand of finished) {
			const proj = hand.projection;
			const [{ id: handId }] = await tx
				.insert(hands)
				.values({
					tableId,
					handNo: hand.handNo,
					button: hand.button,
					endedAt: sql`now()`,
					seatCount: proj?.seatCount ?? null,
					smallBlind: proj?.smallBlind ?? null,
					boardCards: proj?.boardCards ?? null,
					showdown: proj?.showdown ?? null,
					formatKind: proj ? formatKind : null,
					pot: proj?.pot ?? null
				})
				.onConflictDoUpdate({
					target: [hands.tableId, hands.handNo],
					set: {
						endedAt: sql`coalesce(${hands.endedAt}, now())`,
						...(proj
							? {
									seatCount: sql`coalesce(${hands.seatCount}, ${proj.seatCount})`,
									smallBlind: sql`coalesce(${hands.smallBlind}, ${proj.smallBlind})`,
									boardCards: sql`coalesce(${hands.boardCards}, ${proj.boardCards})`,
									showdown: sql`coalesce(${hands.showdown}, ${proj.showdown})`,
									formatKind: sql`coalesce(${hands.formatKind}, ${formatKind})`,
									pot: sql`coalesce(${hands.pot}, ${proj.pot})`
								}
							: {})
					}
				})
				.returning({ id: hands.id });
			await tx
				.insert(handHistories)
				.values({ handId, format: HISTORY_FORMAT, record: hand.record })
				.onConflictDoNothing({ target: handHistories.handId });
			if (hand.seats.length) {
				await tx
					.insert(handPlayers)
					.values(
						hand.seats.map((seat) => ({
							handId,
							seatNo: seat.seat,
							playerId: seat.playerId,
							displayName: seat.name,
							botKind: seat.bot,
							net: seat.net,
							bigBlind: seat.stats?.bigBlind ?? null,
							vpip: seat.stats?.vpip ?? null,
							pfr: seat.stats?.pfr ?? null,
							...detailColumns(seat.stats),
							holeCards: seat.holeCards ?? null
						}))
					)
					.onConflictDoNothing({ target: [handPlayers.handId, handPlayers.seatNo] });
			}
		}
	}

	/** Store people's tournament finishes (P11.6); a finish stored already is left as it is. */
	private async storeResults(tx: Executor, results: readonly TournamentResult[]): Promise<void> {
		if (!results.length) return;
		await tx
			.insert(tournamentResults)
			.values(
				results.map((r) => ({
					tableId: r.tableId,
					playerId: r.playerId,
					place: r.place,
					prize: r.prize,
					entrants: r.entrants,
					buyIn: r.buyIn,
					finishedAt: sql`to_timestamp(${r.finishedAt})`,
					clubId: r.clubId ?? null
				}))
			)
			.onConflictDoNothing({ target: [tournamentResults.tableId, tournamentResults.playerId] });
	}

	private async pay(tx: Executor, credits: readonly Credit[]): Promise<void> {
		for (const credit of credits) {
			try {
				await tx.transaction((nested) =>
					applyEntry(nested, credit.playerId, credit.amount, credit.kind, credit.tableId)
				);
			} catch (error) {
				if (!(error instanceof UnknownPlayer)) throw error;
				// Seated before wallets existed (P4.2) and never back since: nobody to pay.
				this.log.warn(
					`No wallet for ${credit.playerId}; ${credit.amount} chips from table ${credit.tableId} dropped`
				);
			}
		}
	}
}

/** A `beforePublish` hook that saves its table before each change is published. */
export class TableSaver {
	readonly store: TableStorage;
	/** Finished hands not yet stored, kept until a save succeeds. */
	pending: FinishedHand[] = [];
	/** Post-hand voluntary reveals not yet stored, kept until a save succeeds (P8.1). */
	pendingReveals: HandReveal[] = [];
	/** Post-hand rabbit-hunt reveals not yet stored, kept until a save succeeds (P14.1). */
	pendingRabbitHunts: HandRabbitHunt[] = [];
	/** Chips owed to wallets, kept until a save succeeds. */
	credits: Credit[] = [];
	/** Tournament finishes not yet stored, kept until a save succeeds (P11.6). */
	results: TournamentResult[] = [];
	failures = 0;
	/** Per-action DB snapshot writes skipped on bot-only MTT tables (P16.1). */
	skippedSaves = 0;
	private savedOnce = false;
	private readonly log: Log;

	constructor(store: TableStorage, log: Log = consoleLog) {
		this.store = store;
		this.log = log;
	}

	/** Move the table's newly finished hands and post-hand reveals into pending queues. */
	private collect(table: Table): void {
		const houseRules = table.allowRunItTwice || table.allowRabbitHunt;
		for (const finished of table.drainFinished()) {
			const record = withDeal(handRecord(finished.state), finished.salts);
			if (houseRules) record.house_rules = true;
			this.pending.push({
				handNo: finished.handNo,
				button: finished.state.button,
				record,
				seats: seatRecords(finished),
				projection: handProjection(finished.state)
			});
		}
		for (const reveal of table.drainReveals()) {
			const unsaved = this.pending.find((h) => h.handNo === reveal.handNo);
			if (unsaved) {
				unsaved.record.voluntary_shown = [...reveal.shown];
			} else {
				const existing = this.pendingReveals.findIndex((r) => r.handNo === reveal.handNo);
				if (existing >= 0) this.pendingReveals[existing] = reveal;
				else this.pendingReveals.push(reveal);
			}
		}
		for (const hunt of table.drainRabbitHunts()) {
			const unsaved = this.pending.find((h) => h.handNo === hunt.handNo);
			if (unsaved) {
				unsaved.record.rabbit_hunt_cards = [...hunt.cards];
			} else {
				const existing = this.pendingRabbitHunts.findIndex((r) => r.handNo === hunt.handNo);
				if (existing >= 0) this.pendingRabbitHunts[existing] = hunt;
				else this.pendingRabbitHunts.push(hunt);
			}
		}
	}

	/**
	 * What a closing table still owes the database (P6A.6): the hands that finished and
	 * the chips people took away since the last save that succeeded. A close stores and
	 * pays them with the chips of those still seated; dropped, a failed save's departures
	 * were never paid.
	 */
	leftover(runner: TableRunner): {
		finished: FinishedHand[];
		credits: Credit[];
		results: TournamentResult[];
	} {
		this.collect(runner.table);
		this.credits.push(...runner.takeTournamentCredits());
		this.results.push(...runner.takeTournamentResults());
		return {
			finished: this.pending.splice(0),
			credits: this.credits.splice(0),
			results: this.results.splice(0)
		};
	}

	readonly hook = async (
		runner: TableRunner,
		events: readonly TableEvent[] = []
	): Promise<void> => {
		const table = runner.table;
		this.collect(table);
		const departures = table.drainDepartures();
		if (runner.practice === null && runner.tournament === null) {
			this.credits.push(...creditsFor(runner.tableId, departures));
		}
		this.credits.push(...runner.takeTournamentCredits());
		this.results.push(...runner.takeTournamentResults());
		// Optimization (P16.1): skip per-action mid-hand DB snapshot writes on bot-only MTT
		// tables while no human sits there; still saves on hand start/end, eliminations,
		// moves, level changes, credits, results, and finish.
		if (
			runner.tournament?.mtt !== undefined &&
			this.savedOnce &&
			table.people() === 0 &&
			table.handInProgress &&
			this.pending.length === 0 &&
			this.pendingReveals.length === 0 &&
			this.credits.length === 0 &&
			this.results.length === 0 &&
			departures.length === 0 &&
			table.movedOut.length === 0 &&
			events.length > 0 &&
			events.every(
				(e) =>
					e.kind === 'action' || e.kind === 'street' || e.kind === 'turn' || e.kind === 'time_bank'
			)
		) {
			this.skippedSaves += 1;
			return;
		}
		const state: Record<string, unknown> = tableToDict(table);
		state.lobby = runner.lobbyState();
		const finished = [...this.pending];
		const reveals = [...this.pendingReveals];
		const rabbitHunts = [...this.pendingRabbitHunts];
		const credits = [...this.credits];
		const results = [...this.results];
		try {
			await this.store.save({
				tableId: runner.tableId,
				name: runner.name,
				state,
				seats: seatRows(table),
				current: table.hand === null ? null : { handNo: table.handNo, button: table.hand.button },
				finished,
				reveals,
				rabbitHunts,
				credits,
				results
			});
		} catch (error) {
			this.failures += 1;
			this.log.error(`Could not save table ${runner.tableId}; it plays on from memory`, error);
			return;
		}
		this.savedOnce = true;
		this.pending.splice(0, finished.length);
		this.pendingReveals.splice(0, reveals.length);
		this.pendingRabbitHunts.splice(0, rabbitHunts.length);
		this.credits.splice(0, credits.length);
		this.results.splice(0, results.length);
	};
}
