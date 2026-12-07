// Tables as running tasks: a port of rivermind/server/runner.py (P4B.5b).
//
// A `TableRunner` owns one `Table`. Its loop deals a new hand whenever at
// least two players are dealt in, asks bots for their decisions and waits for
// people to act. Every change, whether from a player request or from the loop
// itself, happens under the runner's lock, so changes are applied one at a
// time and published in order. Publishing runs the `beforePublish` hooks,
// which save the table so nothing is shown before it is safe, then hands the
// table's new events to each listener.
//
// A change, once started, is applied, saved, accounted for and published as
// one unit. Nothing can cancel it part-way: a socket that closes or a request
// whose client went away only stops reading the answer. Add new runner
// requests through `change`, never as a bare `lock.run` around a table call.
//
// Bots decide on the event loop: the simple bots and the blueprint answer in
// microseconds. A policy may also return a promise; one that has not answered
// by its turn's deadline is timed out like a person. If the table changed
// while a bot was deciding, its decision is dropped and it is asked again.
//
// Live tables shuffle with the operating system's cryptographic randomness
// (D-8, `cryptoDealer`). Tests pass a seeded generator (`dealer.testing.ts`,
// which no production module may import: fairness/guard.spec.ts), an instant
// `sleep` and a `ManualClock`.
//
// Each runner also keeps the table's lobby settings (P4.3): whether it is
// private, its invite code, and the kind of bot that `fill` puts in empty
// seats. After every change the runner settles held seats (rule 2.4) and,
// while a person is at the table, fills each free seat nobody is waiting for
// with a bot. It wakes when a hold runs out as it does for a turn's deadline.
//
// A practice table (P6.0b) belongs to one guest, named by `practice`. Its
// chips never come from or go back to a wallet: `refill` gives a guest who
// ran out a fresh practice stack, and `switchBot` changes the opponent between
// hands (P5.7a).
//
// A policy that remembers hands gives each table its own copy (`forTable`).
// A saved table whose bot this server does not run, such as the trained bot
// after its bundle went missing or after a rollback, plays on against the
// fallback bot under that bot's label, so nobody's seat or chips are lost.

import { randomBytes, randomInt } from 'node:crypto';
import type * as p from '../../protocol-v2.ts';
import {
	buildMultiDrillSetup,
	isDrillId,
	type DrillId,
	type MultiSetupHandSpec
} from '../api/drills.ts';
import { defaultBots } from '../bots/champions.ts';
import { LIFELIKE } from '../bots/lifelike.ts';
import type { TournamentContext } from '../bots/native.ts';
import { TablePersonaRoster } from '../bots/personas.ts';
import { PythonRandom, type BotRandom } from '../bots/rng.ts';
import { TableSessionTracker, type ReadonlyTableSession } from '../bots/session-tracker.ts';
import type { Random } from '../engine/random.ts';
import type { Action } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import { Signal, SystemClock, type Clock } from './clock.ts';
import { cryptoSalts } from './deal.ts';
import {
	botWaitFor,
	handPauseFor,
	NATURAL_BOT_PACE,
	NATURAL_HAND_PAUSE,
	type BotPace,
	type BotThinkContext,
	type HandPause
} from './pace.ts';
import {
	Table,
	TableError,
	type AutoRebuyMode,
	type Departure,
	type TableConfig,
	type TableEvent
} from './table.ts';
import {
	applyLevel,
	decided,
	eliminate,
	finishTournament,
	isOnBreak,
	pauseBlindClock,
	prizeFor,
	resumeBlindClock,
	settlePkoKnockout,
	settlePkoWinnerBounty,
	startTournament,
	syncBreak,
	tournamentFromJson,
	type Placed,
	type TournamentState
} from './tournament.ts';

/** Play chips a tournament owes a person (P11.6, P16.2): a prize, a refund, or a PKO bounty. */
export interface TournamentCredit {
	playerId: string;
	amount: number;
	kind: 'tourney_prize' | 'tourney_refund' | 'tourney_bounty';
	tableId: string;
}

/** A person's finish in a tournament (P11.6), stored once it is over. */
export interface TournamentResult {
	tableId: string;
	playerId: string;
	place: number;
	prize: number;
	entrants: number;
	buyIn: number;
	/** Seconds since the epoch. */
	finishedAt: number;
	/** Optional Home-Game Club this tournament belonged to (P14.3). */
	clubId?: string | null;
}

export const BOT_LABELS: Readonly<Record<string, string>> = {
	random: 'Random bot',
	calling_station: 'Calling bot',
	heuristic: 'RiverMind Easy',
	medium: 'RiverMind Medium',
	hard: 'RiverMind Hard',
	lifelike: 'RiverMind Lifelike'
};
/** The bot that stands in for one this server does not run. */
export const FALLBACK_BOT = 'heuristic';

/** A bot as a table runs it. It may answer at once or with a promise. */
export interface BotPolicy {
	readonly name: string;
	act(view: SeatView, rng: BotRandom): Action | Promise<Action>;
	/**
	 * Optional tournament decision hook carrying live `TournamentContext` for
	 * ante-aware `<= 25 bb` Malmuth-Harville ICM solving (P17.2). Cash games
	 * never call this method.
	 */
	actTournament?(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Action | Promise<Action>;
	/** A policy for one table, when the bot keeps a memory of its hands, reads session stats, or uses personas. */
	forTable?(session?: ReadonlyTableSession, personas?: TablePersonaRoster): BotPolicy;
	/** Optional decision metadata (e.g. action distribution / entropy) for natural pacing (P10.3). */
	lastDecision?(): BotThinkContext | null;
}

/** The name a bot of `kind` wears in `seat` (D-7). */
export function botName(kind: string, seat: number): string {
	return `${BOT_LABELS[kind] ?? kind} ${seat + 1}`;
}

/** A table's dealing generator, which also seeds the bots' own. */
export interface Dealer extends Random {
	/** 64 random bits to seed the bots' generator; drawn once, when the table is made. */
	botSeed(): bigint;
}

/** Deals from the operating system's cryptographic randomness (D-8). */
export const cryptoDealer: Dealer = Object.freeze({
	below: (bound: number) => randomInt(bound),
	botSeed: () => randomBytes(8).readBigUInt64LE()
});

export type Listener = (runner: TableRunner, events: readonly TableEvent[]) => Promise<void> | void;

/** Timing and bot behaviour shared by the tables a manager runs. */
export interface RunnerOptions {
	/**
	 * Seconds between the end of one hand and the start of the next: a flat number, or
	 * the natural pause, longer after a showdown and its runout (P6A.16, `pace.ts`).
	 */
	handPause: number | HandPause;
	/**
	 * How long a bot takes, so people can follow the play: a flat number of seconds
	 * waited before it decides, or the natural pace, a varied wait by what it does,
	 * counted from its turn (P6A.16, `pace.ts`).
	 */
	botDelay: number | BotPace;
	/** Draws a bot's natural wait; never a bot's or the dealer's generator. */
	thinkRandom: () => number;
	/** Bots that lose every chip buy in again for the maximum. */
	botRebuy: boolean;
	/** Deal only when a person would be dealt in, so bots never play on alone. */
	requirePerson: boolean;
	/** Waits for the pauses above. */
	sleep: (seconds: number) => Promise<void>;
	/** Times each turn. */
	clock: Clock;
	/** Makes each table's dealing generator (D-8). */
	dealer: () => Dealer;
	/**
	 * Draws each hand's 52 secret salts, so the deal is committed to (P7.9, deal.ts);
	 * null deals without a commitment, as the recorded fixtures were.
	 */
	dealSalts: (() => readonly string[]) | null;
	/**
	 * Offers voluntary Show / Muck after a hand ends (P8.1); false only for the
	 * legacy recorded contract session (`table-contract.testing.ts`).
	 */
	voluntaryMucking: boolean;
	/**
	 * Exposes private-table host metadata in `TableView` (P14.1); false only for the
	 * legacy recorded contract session (`table-contract.testing.ts`).
	 */
	privateHostControls: boolean;
	/** Where failures are reported. */
	log: Log;
}

export interface Log {
	info(message: string): void;
	warn(message: string): void;
	error(message: string, error?: unknown): void;
}

export const consoleLog: Log = {
	info: (message) => console.log(message),
	warn: (message) => console.warn(message),
	error: (message, error) =>
		error === undefined ? console.error(message) : console.error(message, error)
};

export const systemSleep = (seconds: number): Promise<void> =>
	new Promise((resolve) => setTimeout(resolve, seconds * 1000));

export function runnerOptions(options: Partial<RunnerOptions> = {}): RunnerOptions {
	return {
		handPause: NATURAL_HAND_PAUSE,
		botDelay: NATURAL_BOT_PACE,
		thinkRandom: Math.random,
		botRebuy: true,
		requirePerson: false,
		sleep: systemSleep,
		clock: new SystemClock(),
		dealer: () => cryptoDealer,
		dealSalts: cryptoSalts,
		voluntaryMucking: true,
		privateHostControls: true,
		log: consoleLog,
		...options
	};
}

/** One holder at a time, first come first served, as `asyncio.Lock`. */
export class Lock {
	private tail: Promise<unknown> = Promise.resolve();
	private holders = 0;

	/** Whether anything holds or waits for the lock. */
	get busy(): boolean {
		return this.holders > 0;
	}

	run<T>(body: () => T | Promise<T>): Promise<T> {
		this.holders += 1;
		const result = this.tail.then(body);
		this.tail = result.then(
			() => void (this.holders -= 1),
			() => void (this.holders -= 1)
		);
		return result;
	}
}

/** The lobby settings saved with a table's snapshot (P4.3). */
export interface LobbyState {
	fill: string | null;
	private: boolean;
	invite: string | null;
	practice?: string;
	/**
	 * When a person last used the table, in seconds (P6A.18): saved with it, so the six
	 * hours an unused table waits before it closes run on across a restart. A save from
	 * before P6A.18 has none, and the table counts from its restore.
	 */
	human_at?: number;
	/** Set-up / drill practice metadata (P8.6, P10.6), omitted for normal tables. */
	setup?: p.PracticeSetup;
	/** A tournament table's tournament (P11.6). */
	tournament?: TournamentState;
	/** Optional Home-Game Club owning this private table (P14.3). */
	club_id?: string;
	/** Current host player id of a private cash table (P14.1). */
	host_id?: string;
	/** True while the private table host has paused dealing between hands (P14.1). */
	paused?: boolean;
}

export interface RunnerSettings {
	name?: string;
	fill?: string | null;
	private?: boolean;
	invite?: string | null;
	practice?: string | null;
	/** When a person last used the table (`LobbyState.human_at`); now by default. */
	humanAt?: number;
	/** Set-up or drill practice metadata (P8.6, P10.6). */
	setup?: p.PracticeSetup | null;
	/** A tournament table's tournament (P11.6). */
	tournament?: TournamentState | null;
	/** Optional Home-Game Club owning this private table (P14.3). */
	clubId?: string | null;
	/** Current host player id of a private cash table (P14.1). */
	hostId?: string | null;
	/** True while the private table host has paused dealing between hands (P14.1). */
	hostPaused?: boolean;
}

export class TableRunner {
	readonly tableId: string;
	readonly table: Table;
	name: string;
	/** The kind of bot that takes free seats, or null to leave them for people. */
	fill: string | null;
	/** Private tables are not listed; people join them with `invite`. */
	readonly private: boolean;
	readonly invite: string | null;
	/** The guest a practice table belongs to (P6.0b), or null for a wallet-backed table. */
	readonly practice: string | null;
	/** Optional Home-Game Club owning this private table (P14.3). */
	readonly clubId: string | null;
	/** Current host player id on a private cash table, transferable if the host leaves (P14.1). */
	hostId: string | null;
	/** True when the private table host has paused dealing between hands (P14.1). */
	hostPaused: boolean;
	/** Cash-table hook invoked between hands to debit play chips for auto-top-up (P13.3). */
	autoRebuyHook: ((runner: TableRunner) => Promise<void>) | null = null;
	/** Players whose auto-rebuy could not be funded since the last hand/config change (prevents spin). */
	private readonly autoRebuyAttempted = new Set<string>();
	/** Mid-hand host bot swaps waiting for the old bot to finish the current hand (P14.1). */
	private readonly pendingSeatBots = new Map<number, string>();
	readonly bots: Readonly<Record<string, BotPolicy>>;
	readonly options: RunnerOptions;
	readonly rng: Dealer;
	/** Bots' own choices need no cryptographic generator, only an unseeded one. */
	readonly botRng: PythonRandom;
	readonly lock = new Lock();
	listeners: Listener[] = [];
	/** Hooks run under the lock before listeners hear of a change (the table is saved here). */
	beforePublish: Listener[] = [];
	/** When the table last changed, bots' play included. */
	lastActive: number;
	/**
	 * When a person last used the table (P6A.18): followed it, acted, sat, asked to join
	 * its voice. Bots' play never moves it. `Tables` closes a table unused for six hours.
	 */
	humanAt: number;
	/** When a person last asked to join the table's voice, for the owner's listing (P6A.18). */
	voiceAt: number | null = null;
	private readonly wake = new Signal();
	private readonly stopped = new Signal();
	private task: Promise<void> | null = null;
	private isClosed = false;
	private botCount = 0;
	/** This table's own policies, for bots that keep a memory of their hands. */
	private readonly policies = new Map<string, BotPolicy>();
	/** In-memory per-table public opponent stats observer (P9.15, P10.3; never persisted, Q-6). */
	readonly session: TableSessionTracker;
	/** In-memory per-table coherent cardroom persona & display-name roster for `lifelike` seats (P10.4, D-35). */
	readonly personas: TablePersonaRoster;
	/** At a practice table: the kind that takes the bot's seat when its hand ends (P5.7a). */
	private nextBot: string | null = null;
	/** Set-up / drill metadata shown in `TableView.setup` when active (P8.6, P10.6). */
	setup: p.PracticeSetup | null;
	/** Repeatable drill category for a drill practice table, or null. */
	readonly drill: DrillId | null;
	/** One-shot set-up hand queued to be dealt next on this practice table. */
	private pendingSetup: MultiSetupHandSpec | null = null;
	/**
	 * At a tournament table (P11.6), its tournament, saved with the lobby settings. Its
	 * chips never come from or go to a wallet; entries and prizes do, through
	 * {@link takeTournamentCredits}.
	 */
	readonly tournament: TournamentState | null;
	/**
	 * At a multi-table tournament's table (P11.6): where a player sits in the tournament and
	 * its tables, from its coordinator, for the views. Not saved: the coordinator sets it.
	 */
	mttLookup: ((playerId: string) => { yourTable: string | null; tables: string[] }) | null = null;
	/**
	 * At a multi-table tournament's table (P17.2): builds live cross-table `TournamentContext`
	 * (payouts, aligned table stacks + other-table stacks, average stack, active ante) for ICM bots.
	 */
	mttContext: ((runner: TableRunner) => TournamentContext | null) | null = null;
	/** Pauses dealing the next hand (used by MTT hand-for-hand bubble & synchronized breaks, P16.1). */
	private handHold = false;
	/** Prizes and refunds not yet taken by a hook, which pays them with the next save. */
	private tournamentCredits: TournamentCredit[] = [];
	/** Finishes not yet taken by a hook, which stores them with the next save. */
	private tournamentResults: TournamentResult[] = [];
	/** Ordered departures captured before hooks drain `table.departures`, for MTT bust tie-breaks (P12.1). */
	private mttDepartures: Departure[] = [];

	constructor(
		tableId: string,
		table: Table,
		bots: Readonly<Record<string, BotPolicy>>,
		options: RunnerOptions,
		settings: RunnerSettings = {}
	) {
		this.tableId = tableId;
		this.table = table;
		this.name = settings.name || tableId;
		const fill = settings.fill ?? null;
		if (fill !== null && !Object.hasOwn(bots, fill))
			throw new RangeError(`no bot called '${fill}'`);
		this.fill = fill;
		this.private = settings.private ?? false;
		this.invite = settings.invite ?? null;
		this.practice = settings.practice ?? null;
		this.clubId = settings.clubId ?? null;
		this.hostId = settings.hostId ?? null;
		this.hostPaused = settings.hostPaused === true;
		this.bots = { ...bots };
		this.options = options;
		this.rng = options.dealer();
		this.botRng = new PythonRandom(this.rng.botSeed());
		this.lastActive = options.clock.now();
		this.humanAt = settings.humanAt ?? this.lastActive;
		this.setup = settings.setup ?? null;
		const rawDrill = settings.setup?.kind === 'drill' ? settings.setup.drill : null;
		this.drill = isDrillId(rawDrill) ? rawDrill : null;
		this.tournament = settings.tournament ?? null;
		if (this.tournament !== null && this.tournament.status === 'running') {
			table.tournament = true;
			table.bigBlindAnte = this.tournament.ante_mode === 'bba';
			if (
				this.tournament.mtt === undefined &&
				this.tournament.clock_resumed_at === null &&
				!isOnBreak(this.tournament, this.lastActive)
			) {
				resumeBlindClock(this.tournament, this.lastActive);
			}
		}
		this.session = TableSessionTracker.forTable(table.config.seatCount);
		this.session.syncSeats(table.seats);
		this.personas = TablePersonaRoster.forTable(table.config.seatCount, tableId);
		for (const [seat, player] of table.players()) {
			if (player.bot === LIFELIKE) this.personas.syncExistingSeat(seat, player.name);
		}
	}

	/** Queue a set-up hand to be dealt as the next hand on this practice table (P8.6, P10.6, P15.3). */
	queueSetup(spec: MultiSetupHandSpec): void {
		this.pendingSetup = spec;
		this.setup = spec.setup;
	}

	// Lifecycle

	start(): void {
		if (this.task === null && !this.isClosed) this.task = this.run();
	}

	/** Stop the loop. A change being saved or published finishes first. */
	async stop(): Promise<void> {
		this.isClosed = true;
		this.wake.set();
		this.stopped.set();
		await this.lock.run(() => {});
		this.session.reset();
		this.personas.clear();
		this.task = null;
	}

	get closed(): boolean {
		return this.isClosed;
	}

	get running(): boolean {
		return this.task !== null && !this.isClosed;
	}

	/** The current hand's deal commitment, if it was dealt with one (P7.9). */
	get commitment(): string | null {
		return this.table.deal?.commitment ?? null;
	}

	lobbyState(): LobbyState {
		const state: LobbyState = { fill: this.fill, private: this.private, invite: this.invite };
		if (this.practice !== null) state.practice = this.practice;
		state.human_at = this.humanAt;
		if (this.setup !== null) state.setup = this.setup;
		if (this.tournament !== null) state.tournament = this.tournament;
		if (this.clubId !== null) state.club_id = this.clubId;
		if (this.hostId !== null) state.host_id = this.hostId;
		if (this.hostPaused) state.paused = true;
		return state;
	}

	// Tournaments (P11.6)

	/**
	 * Keep the tournament up to date after a change: give back the entry of a person who
	 * leaves before the start, start it when every seat is taken, place whoever left the
	 * table since, and finish it once it is decided. Call under the lock, before the hooks.
	 */
	private tournamentStep(): void {
		const state = this.tournament;
		if (state === null) return;
		const table = this.table;
		if (state.mtt !== undefined) {
			for (const d of table.departures) {
				if (d.left) this.mttDepartures.push(d);
			}
			return; // an MTT's coordinator does the rest
		}
		const now = this.options.clock.now();
		if (state.status === 'registering') {
			for (const d of table.departures) {
				if (!d.bot && state.buy_in > 0 && d.left) {
					this.tournamentCredits.push({
						playerId: d.playerId,
						amount: state.buy_in,
						kind: 'tourney_refund',
						tableId: this.tableId
					});
				}
			}
			if (table.players().length === table.config.seatCount) startTournament(state, table, now);
			return;
		}
		if (state.status !== 'running') return;
		if (state.pko) {
			for (const d of table.departures) {
				if (!d.left || !d.eliminatedBy?.length) continue;
				const awards = settlePkoKnockout(state, d.playerId, d.eliminatedBy);
				for (const award of awards) {
					if (!award.bot && award.amount > 0) {
						this.tournamentCredits.push({
							playerId: award.playerId,
							amount: award.amount,
							kind: 'tourney_bounty',
							tableId: this.tableId
						});
					}
				}
			}
		}
		eliminate(state, table.departures);
		if (decided(state) && !table.handInProgress) {
			const top = finishTournament(state, table, now);
			if (state.pko && top.length > 0) {
				const winnerAward = settlePkoWinnerBounty(state, top[0]);
				if (winnerAward && !winnerAward.bot && winnerAward.amount > 0) {
					this.tournamentCredits.push({
						playerId: winnerAward.playerId,
						amount: winnerAward.amount,
						kind: 'tourney_bounty',
						tableId: this.tableId
					});
				}
			}
			table.tournament = false;
			this.settleTournament(state, now);
		}
	}

	/** Owe each person their prize, and record every person's finish. */
	private settleTournament(state: TournamentState, now: number): void {
		const people = state.entrants.filter((e) => e.bot === null).length;
		for (const place of state.places as Placed[]) {
			if (place.bot !== null) continue;
			if (place.prize > 0) {
				this.tournamentCredits.push({
					playerId: place.player_id,
					amount: place.prize,
					kind: 'tourney_prize',
					tableId: this.tableId
				});
			}
			this.tournamentResults.push({
				tableId: this.tableId,
				playerId: place.player_id,
				place: place.place,
				prize: place.prize,
				entrants: state.entrants.length,
				buyIn: state.buy_in,
				finishedAt: now,
				clubId: this.clubId
			});
		}
		this.options.log.info(
			`Tournament ${this.tableId} finished: ${state.entrants.length} entrants, ${people} people, pool ${state.pool}`
		);
	}

	/**
	 * At a tournament still registering: start now (the host's choice), filling the empty
	 * seats with its bots first if it has a kind to fill them with (P11.6).
	 */
	startTournamentNow(playerId: string): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			const state = this.tournament;
			if (state === null) throw new TableError('bad_request', 'this table is not a tournament');
			if (state.status !== 'registering') {
				throw new TableError('bad_request', 'the tournament has started');
			}
			if (state.host !== playerId) {
				throw new TableError('bad_request', 'only the host starts the tournament early');
			}
			const bots = state.fill === null ? [] : this.table.freeSeats();
			if (this.table.players().length + bots.length < 2) {
				throw new TableError('bad_request', 'a tournament needs at least two players');
			}
			for (const seat of bots) this.sitBot(seat, state.fill as string, state.start_stack);
			startTournament(state, this.table, this.options.clock.now());
		});
	}

	/** The table's multi-table tournament is over (P11.6): no more hands, and its people are told. */
	tournamentOver(): Promise<void> {
		return this.change(() => {
			if (this.isClosed) return;
			this.table.tournament = false;
			this.table.note('tournament_finished', {});
		});
	}

	/** Seat an entrant of this table's multi-table tournament, with the chips they bring (P11.6). */
	seatEntrant(
		seat: number,
		playerId: string,
		name: string,
		stack: number,
		bot: string | null,
		away = false
	): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			if (bot === LIFELIKE) this.personas.syncExistingSeat(seat, name);
			this.table.seatEntrant(seat, playerId, name, stack, bot, away);
		});
	}

	/** Add tournament add-on chips to a seated entrant (P16.2). */
	addTournamentChips(playerId: string, amount: number): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			this.table.addTournamentChips(playerId, amount);
		});
	}

	/** Hold or release dealing the next hand (MTT hand-for-hand bubble & synchronized breaks, P16.1). */
	setHandHold(hold: boolean): void {
		if (this.handHold === hold) return;
		this.handHold = hold;
		if (!hold) this.wake.set();
	}

	/** Whether dealing is currently held for hand-for-hand bubble play or a break. */
	get held(): boolean {
		return this.handHold;
	}

	/** Pause an active SNG blind clock on graceful shutdown so downtime does not advance levels (P16.1). */
	async pauseTournamentClock(): Promise<void> {
		const state = this.tournament;
		if (state === null || state.status !== 'running' || state.mtt !== undefined) return;
		await this.lock.run(async () => {
			if (this.isClosed || state.status !== 'running') return;
			pauseBlindClock(state, this.options.clock.now());
			for (const hook of this.beforePublish) await hook(this, []);
		});
	}

	/**
	 * Build live `TournamentContext` for ICM-aware bots (`Hard`, `Medium`, `Lifelike`, P17.2).
	 * Returns null on cash and practice tables so cash play stays 100% byte-identical.
	 */
	tournamentContext(): TournamentContext | null {
		const state = this.tournament;
		if (state === null || state.status !== 'running') return null;
		if (state.mtt !== undefined && this.mttContext !== null) {
			return this.mttContext(this);
		}
		const table = this.table;
		const payouts =
			state.pool > 0
				? state.payouts.map((_, i) => prizeFor(state, i + 1))
				: state.payouts.map((p) => p);
		const tableStacks: number[] = [];
		let aliveSum = 0;
		let aliveCount = 0;
		for (let seat = 0; seat < table.config.seatCount; seat++) {
			const chips = table.seats[seat] ? table.stackOf(seat) + table.inPotOf(seat) : 0;
			tableStacks.push(chips);
			if (chips > 0) {
				aliveSum += chips;
				aliveCount += 1;
			}
		}
		const averageStack = aliveCount > 0 ? Math.round(aliveSum / aliveCount) : state.start_stack;
		const rawAnte = table.config.ante;
		const effectiveAnte =
			table.bigBlindAnte && rawAnte > 0
				? Math.max(1, Math.round(rawAnte / Math.max(2, aliveCount)))
				: rawAnte;
		return {
			payouts,
			table_stacks: tableStacks,
			average_stack: averageStack,
			ante: effectiveAnte
		};
	}

	/**
	 * Take an entrant out to move them (P11.6): at once between their hands, or when the
	 * hand they are in ends (null then). Either way they wait in `table.movedOut`.
	 */
	takeOut(playerId: string): Promise<number | null> {
		return this.change(() => {
			this.refuseIfClosed();
			if (this.table.seatOf(playerId) === null) return null;
			return this.table.takeOut(playerId);
		});
	}

	/** A moved entrant is seated at their new table: forget them here (P11.6). */
	moved(playerId: string): Promise<void> {
		return this.change(() => {
			if (this.isClosed) return;
			this.table.moved(playerId);
			this.table.note('tournament_moved', {});
		});
	}

	/** Cancel pending mid-hand moves when this table no longer needs to send anyone away. */
	cancelMoves(): Promise<void> {
		return this.lock.run(async () => {
			if (!this.isClosed) this.table.cancelMoves();
		});
	}

	/** Prizes and refunds owed since the last take; a hook pays them with its save. */
	takeTournamentCredits(): TournamentCredit[] {
		return this.tournamentCredits.splice(0);
	}

	/** Finishes recorded since the last take; a hook stores them with its save. */
	takeTournamentResults(): TournamentResult[] {
		return this.tournamentResults.splice(0);
	}

	/** Ordered departures captured since the last take, for an MTT's coordinator (P12.1). */
	takeMttDepartures(): Departure[] {
		return this.mttDepartures.splice(0);
	}

	/**
	 * What closing the table owes (P11.6): nothing once the tournament is over; otherwise
	 * every person's entry back, those who entered if it started (busted or not: a
	 * tournament cut short has no winner) or those seated if it had not.
	 */
	tournamentRefunds(): TournamentCredit[] {
		const state = this.tournament;
		if (state === null || state.status === 'finished' || state.status === 'cancelled') return [];
		if (state.mtt !== undefined) return []; // the coordinator gives an MTT's entries back
		const people =
			state.status === 'running'
				? state.entrants.filter((e) => e.bot === null).map((e) => e.player_id)
				: this.table.players().flatMap(([, p]) => (p.bot === null ? [p.playerId] : []));
		state.status = 'cancelled';
		if (state.buy_in === 0) return [];
		return people.map((playerId) => ({
			playerId,
			amount: state.buy_in,
			kind: 'tourney_refund' as const,
			tableId: this.tableId
		}));
	}

	/** Whether the player is seated, holds a seat or is waiting here. */
	isMember(playerId: string): boolean {
		const table = this.table;
		return (
			table.seatOf(playerId) !== null ||
			table.reservationOf(playerId) !== null ||
			table.waitlistPosition(playerId) !== null
		);
	}

	/** Number new bots after those already seated, so bot ids stay unique. */
	adoptBots(): void {
		for (const [, player] of this.table.players()) {
			if (player.bot === null) continue;
			const text = player.playerId.slice(player.playerId.lastIndexOf(':') + 1);
			if (/^[+-]?\d+$/.test(text.trim())) this.botCount = Math.max(this.botCount, Number(text));
		}
	}

	// Requests from players. Each rejects with TableError and leaves the table unchanged on refusal.

	sit(seat: number, playerId: string, name: string, buyIn: number): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			this.table.sit(seat, playerId, name, buyIn);
		});
	}

	/** Seat a bot of `kind`, labelled as a bot (D-7). Resolves to its player id. */
	async seatBot(seat: number, kind: string, buyIn: number | null = null): Promise<string> {
		if (!Object.hasOwn(this.bots, kind)) {
			throw new TableError('bad_request', `no bot called '${kind}'`);
		}
		return this.change(() => this.sitBot(seat, kind, buyIn));
	}

	private sitBot(seat: number, kind: string, buyIn: number | null = null): string {
		this.botCount += 1;
		const playerId = `bot:${kind}:${this.botCount}`;
		const name =
			kind === LIFELIKE ? this.personas.assignSeat(seat).displayName : botName(kind, seat);
		if (kind !== LIFELIKE) this.personas.releaseSeat(seat);
		this.table.sit(seat, playerId, name, buyIn || this.table.config.maxBuyIn, kind);
		return playerId;
	}

	/** The seat of this table's first bot, or null. */
	private botSeat(): number | null {
		for (const [seat, player] of this.table.players()) if (player.bot !== null) return seat;
		return null;
	}

	/**
	 * At a practice table: play against a bot of `kind` instead (P5.7a). The
	 * bot changes at once between hands, and otherwise when the hand in progress
	 * ends. Resolves to the kind still waiting to sit, or null once it has.
	 */
	async switchBot(kind: string): Promise<string | null> {
		if (!Object.hasOwn(this.bots, kind)) {
			throw new TableError('bad_request', `no bot called '${kind}'`);
		}
		return this.change(() => {
			if (this.practice === null) {
				throw new TableError('bad_request', 'only practice tables change their bot');
			}
			this.refuseIfClosed();
			const seat = this.botSeat();
			if (seat === null) throw new TableError('bad_request', 'there is no bot to change');
			this.nextBot = this.table.seats[seat]?.bot === kind ? null : kind;
			this.settleBot();
			return this.nextBot;
		});
	}

	/** The kind waiting to take the bot's seat at a practice table, or null. */
	get pendingBot(): string | null {
		return this.nextBot;
	}

	/** Seat the bot(s) a practice table is waiting for, once no bot it replaces is in a hand. */
	private settleBot(): void {
		const kind = this.nextBot;
		if (kind === null) return;
		const botSeats = this.table.players().filter(([, p]) => p.bot !== null);
		if (!botSeats.length) {
			this.nextBot = null;
			return;
		}
		if (botSeats.some(([seat]) => this.table.inHand(seat))) return;
		this.nextBot = null;
		for (const [seat, old] of botSeats) {
			this.table.leave(old.playerId);
			this.sitBot(seat, kind);
		}
		const countSuffix =
			this.table.config.seatCount > 2 ? ` (${this.table.config.seatCount}-seat)` : '';
		this.name = `Practice vs ${BOT_LABELS[kind] ?? kind}${countSuffix}`;
	}

	/** The policy that plays `kind` at this table. */
	private policyFor(kind: string): BotPolicy {
		let policy = this.policies.get(kind);
		if (policy === undefined) {
			const shared = this.bots[kind];
			policy = shared.forTable?.(this.session, this.personas) ?? shared;
			this.policies.set(kind, policy);
		}
		return policy;
	}

	/** Hold a seat (rule 2.4). Resolves to the seat and whether it is free to sit in now. */
	reserve(
		playerId: string,
		name: string,
		seat: number | null = null
	): Promise<{ seat: number; ready: boolean }> {
		return this.changeThen(
			() => this.table.reserve(playerId, name, seat),
			(held) => ({ seat: held, ready: (this.table.reservations.get(held)?.until ?? null) !== null })
		);
	}

	cancelReservation(playerId: string): Promise<void> {
		return this.change(() => this.table.cancelReservation(playerId));
	}

	joinWaitlist(playerId: string, name: string): Promise<number> {
		return this.changeThen(
			() => this.table.joinWaitlist(playerId, name),
			(place) => this.table.waitlistPosition(playerId) || place
		);
	}

	leaveWaitlist(playerId: string): Promise<void> {
		return this.change(() => this.table.leaveWaitlist(playerId));
	}

	leave(playerId: string): Promise<Departure | null> {
		return this.change(() => this.table.leave(playerId));
	}

	sitOut(playerId: string): Promise<void> {
		return this.change(() => this.table.sitOut(playerId));
	}

	setSitOutNextBb(playerId: string, enabled: boolean): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			if (this.tournament !== null) {
				throw new TableError('bad_request', 'sit out next big blind is for cash tables only');
			}
			this.table.setSitOutNextBb(playerId, enabled);
		});
	}

	sitIn(playerId: string): Promise<void> {
		return this.change(() => {
			this.autoRebuyAttempted.delete(playerId);
			this.table.sitIn(playerId);
		});
	}

	setConnected(playerId: string, connected: boolean): Promise<void> {
		return this.change(() => this.table.setConnected(playerId, connected));
	}

	rebuy(playerId: string, amount: number): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			this.autoRebuyAttempted.delete(playerId);
			this.table.rebuy(playerId, amount);
		});
	}

	/** Configure per-seat cash-table automatic between-hand top-up (P13.3). */
	setAutoRebuy(
		playerId: string,
		mode: AutoRebuyMode,
		target: number | null = null,
		threshold: number | null = null
	): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			if (this.practice !== null) {
				throw new TableError(
					'bad_request',
					'practice tables refill automatically when you run out'
				);
			}
			if (this.tournament !== null) {
				throw new TableError('bad_request', 'a tournament has no rebuys');
			}
			this.autoRebuyAttempted.delete(playerId);
			this.table.setAutoRebuy(playerId, mode, target, threshold);
		});
	}

	/** Mark a player's auto-rebuy as attempted (e.g. insufficient wallet chips) until next hand. */
	markAutoRebuyAttempted(playerId: string): void {
		this.autoRebuyAttempted.add(playerId);
	}

	/** Whether any seated cash human currently needs an auto-rebuy top-up (P13.3). */
	needsAutoRebuy(): boolean {
		if (this.practice !== null || this.tournament !== null || this.table.handInProgress) {
			return false;
		}
		for (const [seat, player] of this.table.players()) {
			if (
				player.bot === null &&
				!this.autoRebuyAttempted.has(player.playerId) &&
				this.table.autoRebuyNeeded(seat) > 0
			) {
				return true;
			}
		}
		return false;
	}

	/** Private table host control: pause or resume dealing between hands (P14.1). */
	setHostPaused(playerId: string, paused: boolean): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			if (!this.private || this.practice !== null || this.tournament !== null) {
				throw new TableError('bad_request', 'only private cash tables can be paused by a host');
			}
			if (this.hostId !== playerId) {
				throw new TableError('bad_request', 'only the table host can pause or resume dealing');
			}
			if (this.hostPaused === paused) return;
			this.hostPaused = paused;
			this.table.note('table_paused', { paused });
		});
	}

	/** Private table host control: add, swap, or remove (null) a bot in `seat` (P14.1). */
	hostManageBot(playerId: string, seat: number, botKind: string | null): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			if (!this.private || this.practice !== null || this.tournament !== null) {
				throw new TableError('bad_request', 'only private cash tables support host bot controls');
			}
			if (this.hostId !== playerId) {
				throw new TableError('bad_request', 'only the table host can manage bots');
			}
			if (!Number.isInteger(seat) || seat < 0 || seat >= this.table.config.seatCount) {
				throw new TableError('unknown_seat', `there is no seat ${String(seat)}`);
			}
			if (botKind !== null && !Object.hasOwn(this.bots, botKind)) {
				throw new TableError('bad_request', `no bot called '${botKind}'`);
			}
			const hold = this.table.reservations.get(seat);
			if (hold !== undefined) {
				throw new TableError('seat_taken', `S${seat} is held for another player`);
			}
			const occupant = this.table.seats[seat];
			if (occupant !== null && occupant.bot === null) {
				throw new TableError('seat_taken', `S${seat} is occupied by a player`);
			}
			// Manual host bot management turns off automatic fill so open seats stay open.
			this.fill = null;
			if (botKind === null) {
				this.pendingSeatBots.delete(seat);
				if (occupant !== null) this.table.leave(occupant.playerId);
				return;
			}
			if (occupant === null) {
				this.pendingSeatBots.delete(seat);
				this.sitBot(seat, botKind);
				return;
			}
			if (occupant.bot === botKind && !occupant.leaving) return;
			if (!this.table.inHand(seat)) {
				this.pendingSeatBots.delete(seat);
				this.table.leave(occupant.playerId);
				this.sitBot(seat, botKind);
			} else {
				this.pendingSeatBots.set(seat, botKind);
				this.table.leave(occupant.playerId);
			}
		});
	}

	/** Cast a unanimous Run It Twice consent vote during a pre-river all-in prompt (P14.1). */
	voteRunItTwice(playerId: string, accept: boolean): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			this.table.voteRunItTwice(playerId, accept);
		});
	}

	/** Trigger opt-in Rabbit Hunting after an uncontested pre-river fold (P14.1). */
	rabbitHunt(playerId: string): Promise<void> {
		return this.change(() => {
			this.refuseIfClosed();
			this.table.rabbitHunt(playerId);
		});
	}

	/** At a practice table: a fresh practice stack for a player who ran out of chips. */
	refill(playerId: string): Promise<void> {
		return this.change(() => {
			const seat = this.table.seatOf(playerId);
			if (this.practice === null) {
				throw new TableError('bad_request', 'only practice tables refill for free');
			}
			if (seat === null) throw new TableError('not_seated', `${playerId} is not seated here`);
			if (this.table.inHand(seat) || this.table.stackOf(seat) > 0) {
				throw new TableError('bad_request', 'practice chips refill once you run out');
			}
			this.table.rebuy(playerId, this.table.config.maxBuyIn);
		});
	}

	act(playerId: string, action: Action, seq: number | null = null): Promise<void> {
		return this.change(() => {
			const seat = this.table.seatOf(playerId);
			if (seat !== null && this.isBot(seat)) {
				throw new TableError('not_your_turn', 'bots act for themselves');
			}
			this.table.act(playerId, action, seq);
		});
	}

	/** Voluntarily reveal a mucked showdown hand or uncontested winning hand (P8.1). */
	showCards(playerId: string): Promise<void> {
		return this.change(() => {
			if (!this.options.voluntaryMucking) {
				throw new TableError('illegal_action', 'voluntary showing is not enabled at this table');
			}
			const seat = this.table.seatOf(playerId);
			if (seat !== null && this.isBot(seat)) {
				throw new TableError('illegal_action', 'bots act for themselves');
			}
			this.table.showCards(playerId);
		});
	}

	/** Explicitly muck a hidden hand after the hand ends, dismissing the show prompt (P8.1). */
	muckCards(playerId: string): Promise<void> {
		return this.change(() => {
			if (!this.options.voluntaryMucking) {
				throw new TableError('illegal_action', 'voluntary mucking is not enabled at this table');
			}
			const seat = this.table.seatOf(playerId);
			if (seat !== null && this.isBot(seat)) {
				throw new TableError('illegal_action', 'bots act for themselves');
			}
			this.table.muckCards(playerId);
		});
	}

	/**
	 * Refuse chips paid for after the table closed. Its seated chips went back
	 * to the wallets when it closed, and nothing saves or pays out a closed
	 * table, so chips that reached it would be lost; refused, the caller refunds
	 * them. Call under the lock.
	 */
	private refuseIfClosed(): void {
		if (this.isClosed) throw new TableError('unknown_table', 'the table has closed');
	}

	private change<T>(apply: () => T): Promise<T> {
		return this.changeThen(apply, (result) => result);
	}

	/**
	 * Apply a request under the lock, then save and publish it; `after` reads
	 * the answer from the table once it is published.
	 */
	private changeThen<R, T>(apply: () => R, after: (result: R) => T): Promise<T> {
		return this.lock.run(async () => {
			const result = apply();
			await this.changed();
			return after(result);
		});
	}

	// The loop

	private isBot(seat: number): boolean {
		return (this.table.seats[seat]?.bot ?? null) !== null;
	}

	/** Publish the table's new events. Call with the lock held. */
	private async changed(): Promise<void> {
		try {
			await this.publish();
		} finally {
			// The loop looks again only once the change is saved and published. A bot's
			// next turn then never overtakes what the request that made this change does
			// next, however long the save took, so events come in one order whether the
			// tables are in memory or in PostgreSQL.
			this.wake.set();
		}
	}

	private async publish(): Promise<void> {
		const table = this.table;
		this.settleBot();
		table.settleSeats();
		// Apply any deferred mid-hand host bot swaps once the old bot has vacated the seat (P14.1).
		if (this.pendingSeatBots.size > 0) {
			for (const [seat, kind] of [...this.pendingSeatBots]) {
				if (table.seats[seat] === null && !table.reservations.has(seat)) {
					this.pendingSeatBots.delete(seat);
					this.sitBot(seat, kind);
				}
			}
		}
		if (this.fill !== null && table.people()) {
			for (const seat of table.freeSeats()) this.sitBot(seat, this.fill);
		}
		if (this.options.botRebuy) {
			for (const [seat, player] of table.players()) {
				if (player.bot !== null && player.stack === 0 && !table.inHand(seat)) {
					table.rebuy(player.playerId, table.config.maxBuyIn);
				}
			}
		}
		// Automatically transfer private cash table host to the next seated human if host left (P14.1).
		if (
			this.private &&
			this.practice === null &&
			this.tournament === null &&
			this.hostId !== null &&
			table.seatOf(this.hostId) === null
		) {
			const humans = table.players().filter(([, p]) => p.bot === null);
			const next = humans.find(([, p]) => !p.leaving) ?? humans[0];
			if (next !== undefined) {
				this.hostId = next[1].playerId;
				table.note('host_changed', { seat: next[0], name: next[1].name });
			}
		}
		this.tournamentStep();
		const events = table.drainEvents();
		if (!events.length || this.isClosed) return;
		if (events.some((e) => e.kind === 'hand_ended')) this.autoRebuyAttempted.clear();
		for (const finished of table.finished) this.session.observeHand(finished);
		this.session.syncSeats(table.seats);
		for (let s = 0; s < table.config.seatCount; s++) {
			if (table.seats[s]?.bot !== LIFELIKE) this.personas.releaseSeat(s);
		}
		this.lastActive = this.options.clock.now();
		for (const hook of this.beforePublish) await hook(this, events);
		// Whatever the hooks did not take is not kept: tables play on for days.
		table.drainFinished();
		table.drainReveals();
		table.drainRabbitHunts();
		table.drainDepartures();
		for (const listener of [...this.listeners]) {
			try {
				await listener(this, events);
			} catch (error) {
				this.options.log.error(`A listener of table ${this.tableId} failed`, error);
			}
		}
	}

	/** Wait for a pause, or until the runner stops. */
	private async pause(seconds: number): Promise<void> {
		if (this.isClosed) return;
		await new Promise<void>((resolve) => {
			const cancel = this.stopped.onSet(resolve);
			void this.options.sleep(seconds).then(() => {
				cancel();
				resolve();
			});
		});
	}

	private async run(): Promise<void> {
		while (!this.isClosed) {
			this.wake.clear();
			try {
				await this.step();
			} catch (error) {
				this.options.log.error(`Table ${this.tableId} failed a step; retrying`, error);
				await this.pause(1);
			}
		}
	}

	mayDeal(): boolean {
		const table = this.table;
		if (this.handHold || this.hostPaused) return false;
		if (this.tournament !== null) {
			if (this.tournament.status !== 'running') return false;
			if (isOnBreak(this.tournament, this.options.clock.now())) return false;
		}
		if (!table.canStart()) return false;
		// A multi-table tournament's tables deal with bots alone (P11.6): its people may all
		// be at other tables, and the field must play on.
		if (!this.options.requirePerson || this.tournament?.mtt !== undefined) return true;
		return table.dealtInNext().some((seat) => !this.isBot(seat));
	}

	/** Whether any person is seated or has a seat held for them. */
	hasPeople(): boolean {
		return this.table.people() > 0 || this.table.reservations.size > 0;
	}

	private async step(): Promise<void> {
		const table = this.table;
		if (!table.handInProgress && this.autoRebuyHook !== null && this.needsAutoRebuy()) {
			await this.autoRebuyHook(this);
			return;
		}
		if (this.mayDeal()) {
			const wait = table.hand !== null ? handPauseFor(this.options.handPause, table.hand) : 0;
			if (wait) await this.pause(wait);
			if (!table.handInProgress && this.autoRebuyHook !== null && this.needsAutoRebuy()) {
				await this.autoRebuyHook(this);
			}
			await this.lock.run(async () => {
				if (this.isClosed || !this.mayDeal()) return;
				if (table.applySitOutNextBb() && !this.mayDeal()) {
					await this.changed();
					return;
				}
				const salts = this.options.dealSalts?.() ?? null;
				if (this.pendingSetup !== null) {
					const spec = this.pendingSetup;
					this.pendingSetup = null;
					this.setup = spec.setup;
					table.startSetupHand(spec, salts);
				} else if (this.drill !== null) {
					const stackBb = Math.round(table.config.maxBuyIn / Math.max(1, table.config.bigBlind));
					const spec = buildMultiDrillSetup(this.drill, this.rng, {
						seats: table.config.seatCount,
						stackBb
					});
					this.setup = spec.setup;
					table.startSetupHand(spec, salts);
				} else {
					if (this.setup !== null) this.setup = null;
					if (this.tournament !== null) {
						const now = this.options.clock.now();
						if (this.tournament.mtt === undefined && syncBreak(this.tournament, now)) {
							this.table.note('tournament_moved', { break_until: this.tournament.break_until });
							await this.changed();
							return;
						}
						applyLevel(this.tournament, table, now);
					}
					table.startHand(this.rng, salts);
				}
				await this.changed();
			});
			return;
		}
		const seat = table.toAct;
		if (seat !== null && this.isBot(seat)) {
			await this.botTurn(seat);
			return;
		}
		const turn = seat !== null ? table.turn : null;
		const hold = table.reservationDeadline();
		const ritDeadline = table.runItTwiceVote?.deadline ?? null;
		const breakEnd =
			this.tournament !== null && typeof this.tournament.break_until === 'number'
				? this.tournament.break_until
				: null;
		const deadlines = [turn?.final ?? null, hold, ritDeadline, breakEnd].filter(
			(t): t is number => t !== null
		);
		const deadline = deadlines.length ? Math.min(...deadlines) : null;
		if (await this.options.clock.wait(this.wake, deadline)) return; // something changed; look again
		await this.lock.run(async () => {
			if (this.isClosed) return;
			if (this.tournament !== null && this.tournament.mtt === undefined) {
				syncBreak(this.tournament, this.options.clock.now());
			}
			if (table.turn === turn) table.checkClock();
			table.checkRunItTwiceVote();
			await this.changed(); // also lets a hold that ran out go
		});
	}

	private async botTurn(seat: number): Promise<void> {
		const table = this.table;
		const state = table.hand;
		const player = table.seats[seat];
		const view = table.view(seat);
		if (state === null || player === null || player.bot === null || view === null) return;
		const kind = player.bot;
		const policy = this.policyFor(kind);
		const turn = table.turn;
		// Even with no delay, a bot's turn waits its place behind the requests and
		// sockets already due, as serve-nl's did while its bot thought in a thread:
		// a table of quick bots never keeps the event loop to itself. A flat delay is
		// waited before deciding; the natural pace after, by what the bot chose.
		const pace = this.options.botDelay;
		const began = performance.now();
		if (typeof pace === 'number' && pace) await this.pause(pace);
		else await new Promise<void>((resolve) => setImmediate(resolve));
		if (this.isClosed) return;
		const decided = new Signal();
		let action: Action | null = null;
		const tournament = this.tournamentContext();
		void (async () =>
			tournament !== null && typeof policy.actTournament === 'function'
				? policy.actTournament(view, this.botRng, tournament)
				: policy.act(view, this.botRng))()
			.then(
				(chosen) => void (action = chosen),
				(error: unknown) =>
					this.options.log.error(
						`Bot ${kind} at table ${this.tableId} failed; timing it out`,
						error
					)
			)
			.finally(() => decided.set());
		if (!(await this.options.clock.wait(decided, turn?.final ?? null))) {
			// Out of time. Its answer, if one ever comes, is ignored.
			this.options.log.warn(`Bot ${kind} at table ${this.tableId} ran out of time`);
			await this.lock.run(async () => {
				if (this.isClosed) return;
				if (table.hand === state && table.checkClock()) await this.changed();
			});
			return;
		}
		const chosen = action as Action | null;
		if (typeof pace !== 'number') {
			const thought = (performance.now() - began) / 1000;
			const context = chosen === null ? undefined : (policy.lastDecision?.() ?? undefined);
			const wait = botWaitFor(pace, state, chosen, this.options.thinkRandom, context) - thought;
			const left = turn === null ? wait : Math.min(wait, turn.final - this.options.clock.now());
			if (left > 0) await this.pause(left);
			if (this.isClosed) return;
		}
		await this.lock.run(async () => {
			if (this.isClosed || table.hand !== state) return; // the table moved on while the bot was thinking
			if (table.toAct !== seat) return; // its turn ended while it waited; look again
			try {
				if (chosen === null) table.timeOut();
				else table.actSeat(seat, chosen);
			} catch (error) {
				if (!(error instanceof TableError)) throw error;
				this.options.log.error(
					`Bot ${kind} at table ${this.tableId} chose an illegal action; timing it out`,
					error
				);
				table.timeOut();
			}
			await this.changed();
		});
	}

	/** Wait until `predicate(table)` holds after a change (for tests and tools). */
	async waitUntil(predicate: (table: Table) => boolean, timeoutSeconds = 10): Promise<void> {
		if (predicate(this.table)) return;
		await new Promise<void>((resolve, reject) => {
			const timer = setTimeout(() => {
				remove();
				reject(new Error(`table ${this.tableId} did not reach the awaited state`));
			}, timeoutSeconds * 1000);
			const check: Listener = (runner) => {
				if (!predicate(runner.table)) return;
				clearTimeout(timer);
				remove();
				resolve();
			};
			const remove = () => {
				const at = this.listeners.indexOf(check);
				if (at !== -1) this.listeners.splice(at, 1);
			};
			this.listeners.push(check);
		});
	}
}

/** A fresh table id, as `secrets.token_urlsafe(9)` makes them: 12 URL-safe characters. */
export function newTableId(): string {
	return randomBytes(9).toString('base64url');
}

/**
 * Creates, finds and closes the server's tables.
 *
 * `setup` is called with each new or restored runner before its loop starts,
 * to attach hooks and listeners that must see every change.
 */
export class TableManager {
	readonly bots: Readonly<Record<string, BotPolicy>>;
	readonly options: RunnerOptions;
	readonly tables = new Map<string, TableRunner>();
	private readonly setup: ((runner: TableRunner) => void) | null;
	private readonly newId: () => string;

	constructor(
		bots: Readonly<Record<string, BotPolicy>> = defaultBots(),
		options: RunnerOptions = runnerOptions(),
		setup: ((runner: TableRunner) => void) | null = null,
		newId: () => string = newTableId
	) {
		this.bots = { ...bots };
		this.options = options;
		this.setup = setup;
		this.newId = newId;
	}

	/** Make a table and start its loop. */
	create(
		config: TableConfig,
		settings: { name?: string; tableId?: string; lobby?: Record<string, unknown> | null } = {}
	): TableRunner {
		const table = new Table(config, () => this.options.clock.now());
		return this.restore(settings.tableId ?? this.newId(), table, settings);
	}

	/**
	 * Run an existing table, such as one loaded from the database. `lobby`
	 * holds the settings of `TableRunner.lobbyState`.
	 */
	restore(
		tableId: string,
		table: Table,
		settings: { name?: string; lobby?: Record<string, unknown> | null } = {}
	): TableRunner {
		if (this.tables.has(tableId)) throw new RangeError(`table ${tableId} exists`);
		const lobby = settings.lobby ?? {};
		const text = (value: unknown) => (typeof value === 'string' ? value : null);
		// A bot this server does not run gives its seat, stack and place in the hand
		// to the fallback bot, which is then what the seat's label says (D-7).
		const fallback = Object.hasOwn(this.bots, FALLBACK_BOT) ? FALLBACK_BOT : null;
		const runs = (kind: string | null) => kind === null || Object.hasOwn(this.bots, kind);
		const missing = new Set<string>();
		for (const [seat, player] of table.players()) {
			if (runs(player.bot)) continue;
			missing.add(player.bot as string);
			if (fallback !== null) {
				player.bot = fallback;
				player.name = botName(fallback, seat);
			}
		}
		let fill = text(lobby.fill);
		if (!runs(fill)) {
			missing.add(fill as string);
			fill = fallback;
		}
		if (missing.size) {
			const kinds = [...missing].sort().join(', ');
			if (fallback === null) {
				throw new RangeError(`table ${tableId} has bots this server does not run: ${kinds}`);
			}
			this.options.log.warn(
				`Table ${tableId} has bots this server does not run (${kinds}); ${BOT_LABELS[fallback]} plays instead`
			);
			if (settings.name?.startsWith('Practice vs ')) {
				settings = { ...settings, name: `Practice vs ${BOT_LABELS[fallback]}` };
			}
		}
		const runner = new TableRunner(tableId, table, this.bots, this.options, {
			name: settings.name,
			fill,
			private: lobby.private === true,
			invite: text(lobby.invite),
			practice: text(lobby.practice),
			humanAt:
				typeof lobby.human_at === 'number' && Number.isFinite(lobby.human_at)
					? lobby.human_at
					: undefined,
			setup:
				lobby.setup && typeof lobby.setup === 'object' ? (lobby.setup as p.PracticeSetup) : null,
			tournament: lobby.tournament === undefined ? null : tournamentFromJson(lobby.tournament),
			clubId: text(lobby.club_id),
			hostId: text(lobby.host_id),
			hostPaused: lobby.paused === true
		});
		runner.adoptBots();
		this.tables.set(tableId, runner);
		this.setup?.(runner);
		runner.start();
		return runner;
	}

	get(tableId: string): TableRunner | null {
		return this.tables.get(tableId) ?? null;
	}

	async close(tableId: string): Promise<void> {
		const runner = this.tables.get(tableId);
		if (runner === undefined) return;
		this.tables.delete(tableId);
		await runner.stop();
	}

	async shutdown(): Promise<void> {
		for (const tableId of [...this.tables.keys()]) await this.close(tableId);
	}
}
