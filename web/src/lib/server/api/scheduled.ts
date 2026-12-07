/**
 * Recurring scheduled play-money MTTs (P16.2, D-1 play money only):
 * persisted in PostgreSQL (`scheduled_tournaments`, or in memory without a database)
 * with a lightweight server scheduler that opens registration lobbies 30 minutes before
 * start, sends opt-in 5-minute-before-start push alerts (`tournamentStartNotice`),
 * auto-starts events with registered players, and rolls recurring daily/weekly schedules
 * forward automatically.
 */
import { randomBytes } from 'node:crypto';
import { asc, eq, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { scheduledTournaments } from '../db/schema.ts';
import type { Log } from '../table/runner.ts';
import { Lock } from '../table/runner.ts';
import {
	ALLOWED_LEVEL_SECONDS,
	ANTE_MODES,
	BUY_INS,
	STRUCTURE_PRESETS,
	TOURNAMENT_STRUCTURES,
	type AnteMode,
	type TournamentStructure
} from '../table/tournament.ts';
import { HttpError } from './errors.ts';
import { MTT_BOTS, MTT_FIELDS, MTT_SEATS, SHOOTOUT_FIELDS } from './mtt.ts';
import { tournamentStartNotice } from './push.ts';
import type { Tables } from './tables.ts';
import { epochOf } from './time.ts';

export const SCHEDULED_PREFIX = 'sched_';
export const RECURRENCES = ['once', 'daily', 'weekly'] as const;
export type ScheduledRecurrence = (typeof RECURRENCES)[number];

/** Open the registering MTT lobby this many seconds before scheduled start (30 min). */
export const OPEN_BEFORE_SECONDS = 30 * 60;
/** Send opt-in "5 min before start" push alert this many seconds before start. */
export const WARN_BEFORE_SECONDS = 5 * 60;
/** Scheduler poll cadence on wall clock, in seconds. */
export const SCHEDULER_TICK_SECONDS = 15;
const DAY_SECONDS = 24 * 3600;
const WEEK_SECONDS = 7 * DAY_SECONDS;

export interface ScheduledTournamentRecord {
	id: string;
	name: string;
	recurrence: ScheduledRecurrence;
	/** Next scheduled start time in epoch seconds. */
	nextStartAt: number;
	dayOfWeek: number | null;
	minuteOfDay: number | null;
	seats: number;
	field: number;
	buyIn: number;
	levelSeconds: number;
	structure: TournamentStructure;
	anteMode: AnteMode;
	bots: string | null;
	lateRegLevels: number;
	reentryAllowed: boolean;
	addonAllowed: boolean;
	pko: boolean;
	breakEveryLevels: number;
	clubId: string | null;
	createdBy: string | null;
	activeTournamentId: string | null;
	notifiedStartAt: number | null;
	enabled: boolean;
}

export interface ScheduledTournamentView {
	id: string;
	name: string;
	recurrence: ScheduledRecurrence;
	next_start_at: number;
	starts_in_seconds: number;
	seats: number;
	field: number;
	buy_in: number;
	level_seconds: number;
	structure: TournamentStructure;
	ante_mode: AnteMode;
	bots: string | null;
	late_reg_levels: number;
	reentry_allowed: boolean;
	addon_allowed: boolean;
	pko: boolean;
	break_every_levels: number;
	club_id: string | null;
	active_tournament_id: string | null;
	registered_count: number;
	registered: boolean;
	can_delete: boolean;
}

export interface CreateScheduledInput {
	name: string;
	recurrence: ScheduledRecurrence;
	next_start_at: number;
	seats: number;
	field: number;
	buy_in: number;
	level_seconds: number;
	structure?: TournamentStructure;
	ante_mode?: AnteMode;
	bots: string | null;
	late_reg_levels?: number;
	reentry_allowed?: boolean;
	addon_allowed?: boolean;
	pko?: boolean;
	break_every_levels?: number;
	club_id?: string | null;
}

/** Advance a recurring schedule's next start time past `now`, or null for `'once'`. */
export function nextOccurrence(
	recurrence: ScheduledRecurrence,
	currentStart: number,
	now: number
): number | null {
	if (recurrence === 'once') return null;
	const step = recurrence === 'daily' ? DAY_SECONDS : WEEK_SECONDS;
	let next = currentStart + step;
	while (next <= now) next += step;
	return next;
}

/** Compute the next UTC timestamp matching `minuteOfDay` (and optional `dayOfWeek` 0=Sun..6=Sat). */
function nextUtcSlot(nowSeconds: number, minuteOfDay: number, dayOfWeek: number | null): number {
	const d = new Date(nowSeconds * 1000);
	const base = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate()) / 1000;
	let target = base + minuteOfDay * 60;
	if (dayOfWeek !== null) {
		const diff = (dayOfWeek - d.getUTCDay() + 7) % 7;
		target += diff * DAY_SECONDS;
		if (target <= nowSeconds + 60) target += WEEK_SECONDS;
	} else if (target <= nowSeconds + 60) {
		target += DAY_SECONDS;
	}
	return target;
}

/** Default recurring public play-money MTTs seeded when no schedules exist yet (D-1). */
export function defaultScheduledTournaments(now: number): ScheduledTournamentRecord[] {
	return [
		{
			id: 'sched_daily_freeroll',
			name: 'Daily Play-Chip Freeroll',
			recurrence: 'daily',
			nextStartAt: nextUtcSlot(now, 19 * 60, null),
			dayOfWeek: null,
			minuteOfDay: 19 * 60,
			seats: 6,
			field: 12,
			buyIn: 0,
			levelSeconds: 180,
			structure: 'turbo',
			anteMode: 'bba',
			bots: 'heuristic',
			lateRegLevels: 2,
			reentryAllowed: false,
			addonAllowed: false,
			pko: false,
			breakEveryLevels: 4,
			clubId: null,
			createdBy: null,
			activeTournamentId: null,
			notifiedStartAt: null,
			enabled: true
		},
		{
			id: 'sched_daily_pko',
			name: 'Daily 1,000-Chip PKO',
			recurrence: 'daily',
			nextStartAt: nextUtcSlot(now, 21 * 60, null),
			dayOfWeek: null,
			minuteOfDay: 21 * 60,
			seats: 6,
			field: 18,
			buyIn: 1000,
			levelSeconds: 180,
			structure: 'turbo',
			anteMode: 'bba',
			bots: 'heuristic',
			lateRegLevels: 3,
			reentryAllowed: true,
			addonAllowed: false,
			pko: true,
			breakEveryLevels: 4,
			clubId: null,
			createdBy: null,
			activeTournamentId: null,
			notifiedStartAt: null,
			enabled: true
		},
		{
			id: 'sched_weekly_championship',
			name: 'Weekly 5,000-Chip Championship',
			recurrence: 'weekly',
			nextStartAt: nextUtcSlot(now, 20 * 60, 0),
			dayOfWeek: 0,
			minuteOfDay: 20 * 60,
			seats: 9,
			field: 27,
			buyIn: 5000,
			levelSeconds: 300,
			structure: 'standard',
			anteMode: 'bba',
			bots: 'heuristic',
			lateRegLevels: 3,
			reentryAllowed: false,
			addonAllowed: true,
			pko: false,
			breakEveryLevels: 4,
			clubId: null,
			createdBy: null,
			activeTournamentId: null,
			notifiedStartAt: null,
			enabled: true
		}
	];
}

export interface ScheduledStore {
	list(): Promise<ScheduledTournamentRecord[]>;
	get(id: string): Promise<ScheduledTournamentRecord | null>;
	create(record: ScheduledTournamentRecord): Promise<void>;
	update(
		id: string,
		patch: Partial<
			Pick<
				ScheduledTournamentRecord,
				'nextStartAt' | 'activeTournamentId' | 'notifiedStartAt' | 'enabled'
			>
		>
	): Promise<void>;
	remove(id: string): Promise<boolean>;
	seedDefaults(now: number): Promise<void>;
}

export class MemoryScheduledStore implements ScheduledStore {
	private readonly rows = new Map<string, ScheduledTournamentRecord>();

	async list(): Promise<ScheduledTournamentRecord[]> {
		return [...this.rows.values()]
			.filter((r) => r.enabled)
			.sort((a, b) => a.nextStartAt - b.nextStartAt || (a.id < b.id ? -1 : 1));
	}

	async get(id: string): Promise<ScheduledTournamentRecord | null> {
		return this.rows.get(id) ?? null;
	}

	async create(record: ScheduledTournamentRecord): Promise<void> {
		this.rows.set(record.id, { ...record });
	}

	async update(
		id: string,
		patch: Partial<
			Pick<
				ScheduledTournamentRecord,
				'nextStartAt' | 'activeTournamentId' | 'notifiedStartAt' | 'enabled'
			>
		>
	): Promise<void> {
		const row = this.rows.get(id);
		if (!row) return;
		Object.assign(row, patch);
	}

	async remove(id: string): Promise<boolean> {
		return this.rows.delete(id);
	}

	async seedDefaults(now: number): Promise<void> {
		if (this.rows.size > 0) return;
		for (const item of defaultScheduledTournaments(now)) {
			this.rows.set(item.id, { ...item });
		}
	}
}

export class DatabaseScheduledStore implements ScheduledStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async list(): Promise<ScheduledTournamentRecord[]> {
		const rows = await this.db
			.select({
				id: scheduledTournaments.id,
				name: scheduledTournaments.name,
				recurrence: scheduledTournaments.recurrence,
				nextStartAt: epochOf(scheduledTournaments.nextStartAt),
				dayOfWeek: scheduledTournaments.dayOfWeek,
				minuteOfDay: scheduledTournaments.minuteOfDay,
				seats: scheduledTournaments.seats,
				field: scheduledTournaments.field,
				buyIn: scheduledTournaments.buyIn,
				levelSeconds: scheduledTournaments.levelSeconds,
				structure: scheduledTournaments.structure,
				anteMode: scheduledTournaments.anteMode,
				bots: scheduledTournaments.bots,
				lateRegLevels: scheduledTournaments.lateRegLevels,
				reentryAllowed: scheduledTournaments.reentryAllowed,
				addonAllowed: scheduledTournaments.addonAllowed,
				pko: scheduledTournaments.pko,
				breakEveryLevels: scheduledTournaments.breakEveryLevels,
				clubId: scheduledTournaments.clubId,
				createdBy: scheduledTournaments.createdBy,
				activeTournamentId: scheduledTournaments.activeTournamentId,
				notifiedStartAt: epochOf(scheduledTournaments.notifiedStartAt),
				enabled: scheduledTournaments.enabled
			})
			.from(scheduledTournaments)
			.where(eq(scheduledTournaments.enabled, true))
			.orderBy(asc(scheduledTournaments.nextStartAt), asc(scheduledTournaments.id));
		return rows.map((r) => ({
			...r,
			nextStartAt: r.nextStartAt ?? 0,
			buyIn: Number(r.buyIn),
			notifiedStartAt: r.notifiedStartAt ?? null
		}));
	}

	async get(id: string): Promise<ScheduledTournamentRecord | null> {
		const [r] = await this.db
			.select({
				id: scheduledTournaments.id,
				name: scheduledTournaments.name,
				recurrence: scheduledTournaments.recurrence,
				nextStartAt: epochOf(scheduledTournaments.nextStartAt),
				dayOfWeek: scheduledTournaments.dayOfWeek,
				minuteOfDay: scheduledTournaments.minuteOfDay,
				seats: scheduledTournaments.seats,
				field: scheduledTournaments.field,
				buyIn: scheduledTournaments.buyIn,
				levelSeconds: scheduledTournaments.levelSeconds,
				structure: scheduledTournaments.structure,
				anteMode: scheduledTournaments.anteMode,
				bots: scheduledTournaments.bots,
				lateRegLevels: scheduledTournaments.lateRegLevels,
				reentryAllowed: scheduledTournaments.reentryAllowed,
				addonAllowed: scheduledTournaments.addonAllowed,
				pko: scheduledTournaments.pko,
				breakEveryLevels: scheduledTournaments.breakEveryLevels,
				clubId: scheduledTournaments.clubId,
				createdBy: scheduledTournaments.createdBy,
				activeTournamentId: scheduledTournaments.activeTournamentId,
				notifiedStartAt: epochOf(scheduledTournaments.notifiedStartAt),
				enabled: scheduledTournaments.enabled
			})
			.from(scheduledTournaments)
			.where(eq(scheduledTournaments.id, id));
		if (!r) return null;
		return {
			...r,
			nextStartAt: r.nextStartAt ?? 0,
			buyIn: Number(r.buyIn),
			notifiedStartAt: r.notifiedStartAt ?? null
		};
	}

	async create(record: ScheduledTournamentRecord): Promise<void> {
		await this.db.insert(scheduledTournaments).values({
			id: record.id,
			name: record.name,
			recurrence: record.recurrence,
			nextStartAt: sql`to_timestamp(${record.nextStartAt})`,
			dayOfWeek: record.dayOfWeek,
			minuteOfDay: record.minuteOfDay,
			seats: record.seats,
			field: record.field,
			buyIn: record.buyIn,
			levelSeconds: record.levelSeconds,
			structure: record.structure,
			anteMode: record.anteMode,
			bots: record.bots,
			lateRegLevels: record.lateRegLevels,
			reentryAllowed: record.reentryAllowed,
			addonAllowed: record.addonAllowed,
			pko: record.pko,
			breakEveryLevels: record.breakEveryLevels,
			clubId: record.clubId,
			createdBy: record.createdBy,
			activeTournamentId: record.activeTournamentId,
			notifiedStartAt:
				record.notifiedStartAt === null ? null : sql`to_timestamp(${record.notifiedStartAt})`,
			enabled: record.enabled
		});
	}

	async update(
		id: string,
		patch: Partial<
			Pick<
				ScheduledTournamentRecord,
				'nextStartAt' | 'activeTournamentId' | 'notifiedStartAt' | 'enabled'
			>
		>
	): Promise<void> {
		const set: Record<string, unknown> = { updatedAt: sql`now()` };
		if (patch.nextStartAt !== undefined) set.nextStartAt = sql`to_timestamp(${patch.nextStartAt})`;
		if (patch.activeTournamentId !== undefined) set.activeTournamentId = patch.activeTournamentId;
		if (patch.notifiedStartAt !== undefined) {
			set.notifiedStartAt =
				patch.notifiedStartAt === null ? null : sql`to_timestamp(${patch.notifiedStartAt})`;
		}
		if (patch.enabled !== undefined) set.enabled = patch.enabled;
		await this.db.update(scheduledTournaments).set(set).where(eq(scheduledTournaments.id, id));
	}

	async remove(id: string): Promise<boolean> {
		const deleted = await this.db
			.delete(scheduledTournaments)
			.where(eq(scheduledTournaments.id, id))
			.returning({ id: scheduledTournaments.id });
		return deleted.length > 0;
	}

	async seedDefaults(now: number): Promise<void> {
		const existing = await this.db
			.select({ id: scheduledTournaments.id })
			.from(scheduledTournaments)
			.limit(1);
		if (existing.length > 0) return;
		for (const item of defaultScheduledTournaments(now)) {
			await this.db
				.insert(scheduledTournaments)
				.values({
					id: item.id,
					name: item.name,
					recurrence: item.recurrence,
					nextStartAt: sql`to_timestamp(${item.nextStartAt})`,
					dayOfWeek: item.dayOfWeek,
					minuteOfDay: item.minuteOfDay,
					seats: item.seats,
					field: item.field,
					buyIn: item.buyIn,
					levelSeconds: item.levelSeconds,
					structure: item.structure,
					anteMode: item.anteMode,
					bots: item.bots,
					lateRegLevels: item.lateRegLevels,
					reentryAllowed: item.reentryAllowed,
					addonAllowed: item.addonAllowed,
					pko: item.pko,
					breakEveryLevels: item.breakEveryLevels,
					clubId: item.clubId,
					createdBy: item.createdBy,
					activeTournamentId: item.activeTournamentId,
					notifiedStartAt: null,
					enabled: item.enabled
				})
				.onConflictDoNothing({ target: scheduledTournaments.id });
		}
	}
}

/** Validate a new scheduled tournament request and produce a persisted record. */
export function buildScheduledRecord(
	input: CreateScheduledInput,
	createdBy: string | null,
	now: number,
	availableBots: Readonly<Record<string, unknown>>
): ScheduledTournamentRecord {
	const name = input.name.trim();
	if (name.length < 3 || name.length > 64) {
		throw new HttpError(400, 'Tournament name must be 3 to 64 characters.');
	}
	if (!RECURRENCES.includes(input.recurrence)) {
		throw new HttpError(400, `recurrence must be one of ${RECURRENCES.join(', ')}`);
	}
	if (!Number.isFinite(input.next_start_at) || input.next_start_at <= now) {
		throw new HttpError(400, 'next_start_at must be in the future.');
	}
	const structure: TournamentStructure = input.structure ?? 'standard';
	if (!TOURNAMENT_STRUCTURES.includes(structure)) {
		throw new HttpError(400, `structure must be one of ${TOURNAMENT_STRUCTURES.join(', ')}`);
	}
	const seats = structure === 'shootout' ? 2 : input.seats;
	const allowedSeats = structure === 'shootout' ? [2] : MTT_SEATS;
	if (!allowedSeats.includes(seats)) {
		throw new HttpError(400, `seats must be one of ${allowedSeats.join(', ')}`);
	}
	const allowedFields = structure === 'shootout' ? SHOOTOUT_FIELDS : MTT_FIELDS;
	if (!allowedFields.includes(input.field)) {
		throw new HttpError(400, `field must be one of ${allowedFields.join(', ')}`);
	}
	if (!BUY_INS.includes(input.buy_in)) {
		throw new HttpError(400, `buy_in must be one of [${BUY_INS.join(', ')}]`);
	}
	const levelSeconds = input.level_seconds || STRUCTURE_PRESETS[structure].levelSeconds;
	if (!ALLOWED_LEVEL_SECONDS.includes(levelSeconds)) {
		throw new HttpError(400, `level_seconds must be one of [${ALLOWED_LEVEL_SECONDS.join(', ')}]`);
	}
	const anteMode: AnteMode = input.ante_mode ?? 'classic';
	if (!ANTE_MODES.includes(anteMode)) {
		throw new HttpError(400, `ante_mode must be one of ${ANTE_MODES.join(', ')}`);
	}
	if (input.pko && input.buy_in <= 0) {
		throw new HttpError(400, 'PKO bounties require a play-chip buy-in.');
	}
	if (
		input.bots !== null &&
		!(MTT_BOTS.includes(input.bots) && Object.hasOwn(availableBots, input.bots))
	) {
		throw new HttpError(400, `Unknown MTT bot kind ${JSON.stringify(input.bots)}`);
	}
	const d = new Date(input.next_start_at * 1000);
	const minuteOfDay = d.getUTCHours() * 60 + d.getUTCMinutes();
	const dayOfWeek = input.recurrence === 'weekly' ? d.getUTCDay() : null;
	return {
		id: SCHEDULED_PREFIX + randomBytes(8).toString('base64url'),
		name,
		recurrence: input.recurrence,
		nextStartAt: Math.floor(input.next_start_at),
		dayOfWeek,
		minuteOfDay,
		seats,
		field: input.field,
		buyIn: input.buy_in,
		levelSeconds,
		structure,
		anteMode,
		bots: input.bots,
		lateRegLevels: Math.max(0, Math.min(10, input.late_reg_levels ?? 0)),
		reentryAllowed: input.reentry_allowed === true,
		addonAllowed: input.addon_allowed === true,
		pko: input.pko === true,
		breakEveryLevels: Math.max(0, Math.min(10, input.break_every_levels ?? 0)),
		clubId: input.club_id ?? null,
		createdBy,
		activeTournamentId: null,
		notifiedStartAt: null,
		enabled: true
	};
}

/** Lightweight server scheduler driving recurring scheduled MTTs (P16.2). */
export class ScheduledMttRunner {
	readonly tables: Tables;
	readonly store: ScheduledStore;
	private readonly log: Log;
	private readonly lock = new Lock();
	private timer: ReturnType<typeof setInterval> | null = null;

	constructor(tables: Tables, store: ScheduledStore, log: Log) {
		this.tables = tables;
		this.store = store;
		this.log = log;
	}

	async start(options: { seedDefaults?: boolean; poll?: boolean } = {}): Promise<void> {
		if (options.seedDefaults) {
			await this.store.seedDefaults(this.tables.options.clock.now());
		}
		if (options.poll !== false && this.timer === null) {
			this.timer = setInterval(() => {
				void this.tick(this.tables.options.clock.now()).catch((error: unknown) =>
					this.log.error('Scheduled MTT tick failed', error)
				);
			}, SCHEDULER_TICK_SECONDS * 1000);
			this.timer.unref?.();
		}
	}

	stop(): void {
		if (this.timer !== null) {
			clearInterval(this.timer);
			this.timer = null;
		}
	}

	/** List scheduled MTTs visible to `playerId` with live registration countdowns (P16.2). */
	async listFor(
		playerId: string,
		now = this.tables.options.clock.now()
	): Promise<ScheduledTournamentView[]> {
		const rows = await this.store.list();
		const out: ScheduledTournamentView[] = [];
		for (const row of rows) {
			if (row.clubId !== null) {
				const member = await this.tables.site.clubs.isMember(row.clubId, playerId);
				if (!member) continue;
			}
			const active = row.activeTournamentId
				? (this.tables.mtts.states.get(row.activeTournamentId) ?? null)
				: null;
			const activeId =
				active && active.status !== 'cancelled' && active.status !== 'finished' ? active.id : null;
			const registeredCount = active
				? active.status === 'registering'
					? active.registered.length
					: active.entrants.length
				: 0;
			const registered = active
				? active.registered.some((e) => e.player_id === playerId) ||
					active.entrants.some((e) => e.player_id === playerId)
				: false;
			out.push({
				id: row.id,
				name: row.name,
				recurrence: row.recurrence,
				next_start_at: row.nextStartAt,
				starts_in_seconds: Math.max(0, Math.round(row.nextStartAt - now)),
				seats: row.seats,
				field: row.field,
				buy_in: row.buyIn,
				level_seconds: row.levelSeconds,
				structure: row.structure,
				ante_mode: row.anteMode,
				bots: row.bots,
				late_reg_levels: row.lateRegLevels,
				reentry_allowed: row.reentryAllowed,
				addon_allowed: row.addonAllowed,
				pko: row.pko,
				break_every_levels: row.breakEveryLevels,
				club_id: row.clubId,
				active_tournament_id: activeId,
				registered_count: registeredCount,
				registered,
				can_delete: row.createdBy === playerId
			});
		}
		return out;
	}

	/**
	 * Run one scheduler tick at `now` (epoch seconds): opens lobbies within 30 minutes of
	 * start, sends 5-minute opt-in push warnings, starts due events, and rolls recurring dates.
	 */
	async tick(now: number = this.tables.options.clock.now()): Promise<void> {
		if (this.tables.isStopping) return;
		await this.lock.run(async () => {
			const rows = await this.store.list();
			for (const row of rows) {
				if (!row.enabled) continue;
				let activeId = row.activeTournamentId;
				const activeState = activeId ? (this.tables.mtts.states.get(activeId) ?? null) : null;
				if (activeId && (!activeState || activeState.status === 'cancelled')) {
					activeId = null;
					await this.store.update(row.id, { activeTournamentId: null });
				}

				// 1. Open registration lobby 30 minutes before scheduled start.
				if (
					activeId === null &&
					now >= row.nextStartAt - OPEN_BEFORE_SECONDS &&
					now < row.nextStartAt
				) {
					try {
						const bots =
							row.bots && Object.hasOwn(this.tables.bots, row.bots) ? row.bots : 'heuristic';
						const created = await this.tables.mtts.create(null, {
							seats: row.seats,
							buy_in: row.buyIn,
							level_seconds: row.levelSeconds,
							bots,
							private: row.clubId !== null,
							kind: 'mtt',
							field: row.field,
							club_id: row.clubId,
							structure: row.structure,
							ante_mode: row.anteMode,
							break_every_levels: row.breakEveryLevels,
							late_reg_levels: row.lateRegLevels,
							reentry_allowed: row.reentryAllowed,
							addon_allowed: row.addonAllowed,
							pko: row.pko,
							name: row.name,
							scheduled_id: row.id,
							system_spawn: true
						});
						activeId = created.id;
						await this.store.update(row.id, { activeTournamentId: activeId });
					} catch (error) {
						this.log.warn(`Could not open scheduled tournament ${row.id}: ${error}`);
					}
				}

				// 2. Send 5-minute start push warning to registered human entrants.
				if (
					activeId !== null &&
					now >= row.nextStartAt - WARN_BEFORE_SECONDS &&
					now < row.nextStartAt &&
					(row.notifiedStartAt === null || row.notifiedStartAt < row.nextStartAt)
				) {
					const state = this.tables.mtts.states.get(activeId);
					if (state && state.status === 'registering') {
						const mins = Math.max(1, Math.round((row.nextStartAt - now) / 60));
						for (const entrant of state.registered) {
							if (entrant.bot !== null) continue;
							void this.tables.site.push.notify(
								entrant.player_id,
								tournamentStartNotice(state.id, state.name, mins)
							);
						}
					}
					await this.store.update(row.id, { notifiedStartAt: row.nextStartAt });
				}

				// 3. Start due event (if humans registered) and advance recurring schedule.
				if (now >= row.nextStartAt) {
					if (activeId !== null) {
						const started = await this.tables.mtts.startScheduled(activeId);
						if (!started) {
							// Nobody registered: quietly clean up the empty scheduled lobby.
							await this.tables.mtts.cancel(
								activeId,
								'Scheduled tournament had no entrants and rolled to the next time slot.'
							);
						}
					}
					const next = nextOccurrence(row.recurrence, row.nextStartAt, now);
					if (next === null) {
						await this.store.update(row.id, { enabled: false, activeTournamentId: null });
					} else {
						await this.store.update(row.id, { nextStartAt: next, activeTournamentId: null });
					}
				}
			}
		});
	}
}
