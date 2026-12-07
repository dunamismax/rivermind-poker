// A no-limit cash table: seats, buy-ins and hands on the TypeScript engine.
// Ported from the Python table model (P4B.5b), retired at P7.6a: this is now
// the only table, and parity.spec.ts replays the sessions recorded from the
// Python one (parity.json).
//
// `Table` is synchronous and deterministic. It owns the seats and the hand in
// progress, applies every change and records each one as a public `TableEvent`
// with a sequence number. It never sleeps, never decides for bots and takes
// randomness only from its caller, so tests drive it directly. `TableRunner`
// (runner.ts) runs a table, asks bots for decisions and starts hands.
//
// Seating follows docs/rules.md:
//
// - A player is dealt in when seated, not sitting out and holding chips
//   (rule 2.1). A hand can start whenever at least two players are dealt in.
// - A player who sits down or comes back is dealt in from the next hand, with
//   no missed-blind charges (rule 2.2).
// - Leaving or sitting out takes effect between hands. A player who leaves
//   during a hand they are in folds when their turn comes, and their seat
//   frees up when the hand ends (rule 2.3).
// - The button moves as rule 5.2 says (`nextButton`).
//
// Buy-ins and rebuys keep a stack between the table's minimum and maximum
// buy-in. A rebuy asked for during a hand the player is in is added when the
// hand ends. Chips are play money only (D-1).
//
// Every turn has a clock (rule 13). The player to act has `actionSeconds`,
// then their time bank, which starts at `timeBankSeconds` and regains
// `bankRefillSeconds` per hand they are dealt into. A disconnected player
// gets the action time only. When the time runs out `checkClock` checks for
// them if that is free and folds otherwise. A player who is absent for a full
// orbit is sat out. The table reads the time from the `clock` it is given.
//
// A tournament table (P11.6, `tournament`) plays the same hands with other seat
// rules: everyone with chips is dealt in, a player sitting out included, whose
// turns are checked or folded at once; there are no rebuys; a player who runs
// out of chips is eliminated and leaves the seat when the hand ends, those
// busted in one hand in order of the chips they started it with; and the
// blinds go up between hands (`setStakes`). tournament.ts keeps the places.
//
// Seats can be held (rule 2.4). `reserve` holds a seat for a player for
// `RESERVE_SECONDS` while they buy in: an empty seat, or a bot's seat, which
// the bot gives up at once between hands or when the hand it is playing ends.
// Only the holder can sit in a held seat. When no seat is free or held by a
// bot, a player can join the `waitlist`; `settleSeats` expires old holds and
// offers each free seat to the first player waiting.

import { cardStr } from '../../engine/cards.ts';
import type { MultiSetupHandSpec } from '../api/drills.ts';
import { dealCommitment } from './deal.ts';
import { split } from '../engine/pots.ts';
import type { Random } from '../engine/random.ts';
import { blindSeats, initialButton, nextButton } from '../engine/seating.ts';
import {
	Action,
	apply,
	applyOrDeferAllIn,
	handConfig,
	IllegalActionError,
	isOver,
	legalActions,
	numSeats,
	potTotal,
	rabbitHuntNextStreet,
	resolveRunout,
	startHand,
	STREET_LABELS,
	timeoutAction,
	finalStacks,
	type HandConfig,
	type HandState,
	type Street
} from '../engine/state.ts';
import { seatView, type SeatView } from '../engine/view.ts';

export const DEFAULT_MIN_BUY_IN_BB = 40;
export const DEFAULT_MAX_BUY_IN_BB = 100;
/** How long a held seat waits for its player to buy in (rule 2.4). */
export const RESERVE_SECONDS = 60;
/** How long a private-table Run It Twice all-in prompt waits for unanimous consent (P14.1). */
export const RUN_IT_TWICE_VOTE_SECONDS = 8;

export type AutoRebuyMode = 'off' | 'below_threshold' | 'full_stack';

/** Per-seat cash-table auto-top-up configuration stored on a seated player (P13.3). */
export interface AutoRebuySetting {
	readonly mode: 'below_threshold' | 'full_stack';
	readonly target: number;
	readonly threshold: number;
}

/** Pending unanimous Run It Twice consent vote on an opt-in private table (P14.1). */
export interface RunItTwiceVoteState {
	readonly seats: readonly number[];
	readonly votes: Record<number, boolean>;
	/** Whole seconds since the epoch when the prompt expires (declining by default). */
	readonly deadline: number;
}

/** Next-street board reveal triggered by opt-in Rabbit Hunting on a private table (P14.1). */
export interface RabbitHuntState {
	readonly street: Street;
	readonly cards: readonly number[];
}

/** Rabbit-hunted cards recorded for a finished hand so deal proofs open them (P14.1, D-8). */
export interface HandRabbitHunt {
	readonly handNo: number;
	readonly cards: readonly string[];
}

/** Why a table refused a request. Clients branch on these codes. */
export type TableErrorCode =
	| 'bad_request'
	| 'unknown_seat'
	| 'seat_taken'
	| 'already_seated'
	| 'not_seated'
	| 'bad_buy_in'
	| 'not_your_turn'
	| 'stale'
	| 'illegal_action'
	| 'hand_over'
	| 'hand_in_progress'
	/** The table has closed (a request that reached its runner too late). */
	| 'unknown_table';

/** A request the table refused. The table is unchanged. */
export class TableError extends Error {
	override name = 'TableError';
	readonly code: TableErrorCode;

	constructor(code: TableErrorCode, message: string) {
		super(message);
		this.code = code;
	}
}

/** A table's stakes and size. Buy-ins default to 40 and 100 big blinds. */
export interface TableConfig {
	readonly seatCount: number;
	readonly smallBlind: number;
	readonly bigBlind: number;
	readonly ante: number;
	readonly minBuyIn: number;
	readonly maxBuyIn: number;
	readonly actionSeconds: number;
	readonly timeBankSeconds: number;
	readonly bankRefillSeconds: number;
}

export interface TableConfigOptions {
	seatCount: number;
	smallBlind: number;
	bigBlind: number;
	ante?: number;
	/** 0 or missing: 40 big blinds. */
	minBuyIn?: number;
	/** 0 or missing: 100 big blinds. */
	maxBuyIn?: number;
	actionSeconds?: number;
	timeBankSeconds?: number;
	bankRefillSeconds?: number;
}

/** A checked {@link TableConfig}. Throws `RangeError` or `TypeError` for bad values. */
export function tableConfig(options: TableConfigOptions): TableConfig {
	const { seatCount, smallBlind, bigBlind } = options;
	const ante = options.ante ?? 0;
	if (!Number.isInteger(seatCount) || seatCount < 2 || seatCount > 9) {
		throw new RangeError('a table has 2 to 9 seats');
	}
	const hand = handConfig(smallBlind, bigBlind, ante); // validates the stakes
	const minBuyIn = options.minBuyIn || DEFAULT_MIN_BUY_IN_BB * hand.bigBlind;
	const maxBuyIn = options.maxBuyIn || DEFAULT_MAX_BUY_IN_BB * hand.bigBlind;
	for (const [name, value] of [
		['min_buy_in', minBuyIn],
		['max_buy_in', maxBuyIn]
	] as const) {
		if (!Number.isInteger(value)) throw new TypeError(`${name} must be an int`);
	}
	if (!(0 < minBuyIn && minBuyIn <= maxBuyIn)) {
		throw new RangeError('buy-ins must satisfy 0 < minimum <= maximum');
	}
	const actionSeconds = options.actionSeconds ?? 20;
	const timeBankSeconds = options.timeBankSeconds ?? 30;
	const bankRefillSeconds = options.bankRefillSeconds ?? 2;
	for (const value of [actionSeconds, timeBankSeconds, bankRefillSeconds]) {
		if (typeof value !== 'number' || Number.isNaN(value)) {
			throw new TypeError('clock settings must be numbers');
		}
	}
	if (!(actionSeconds > 0)) throw new RangeError('the action clock must be positive');
	if (timeBankSeconds < 0 || bankRefillSeconds < 0) {
		throw new RangeError('the time bank and its refill must not be negative');
	}
	return Object.freeze({
		seatCount,
		smallBlind,
		bigBlind,
		ante,
		minBuyIn,
		maxBuyIn,
		actionSeconds,
		timeBankSeconds,
		bankRefillSeconds
	});
}

export function handConfigOf(config: TableConfig): HandConfig {
	return handConfig(config.smallBlind, config.bigBlind, config.ante);
}

/**
 * Someone in a seat. `stack` is the stack between hands; during a hand the
 * engine state holds the live stack, and `Table.stackOf` gives the current
 * one either way.
 */
export interface Player {
	playerId: string;
	name: string;
	stack: number;
	/** The bot kind for a bot seat, null for a person (D-7). */
	bot: string | null;
	sittingOut: boolean;
	/** Sit out when the current hand ends. */
	sitOutNext: boolean;
	/** Sit out automatically right before posting the next big blind (P13.1, cash only). */
	sitOutNextBb?: boolean;
	/** Leave when the current hand ends, folding at every turn until then. */
	leaving: boolean;
	/** Chips to add when the current hand ends. */
	pendingRebuy: number;
	/** Cash-table automatic between-hand top-up preference (P13.3); omitted when off. */
	autoRebuy?: AutoRebuySetting;
	/** Tournament add-on chips to add when the current hand ends (P16.2). */
	pendingAddon?: number;
	timeBank: number;
	connected: boolean;
	/** Hands in a row the player was dealt into but was away for. */
	absentHands: number;
	actedThisHand: boolean;
	timedOutThisHand: boolean;
	disconnectedThisHand: boolean;
}

export function newPlayer(
	playerId: string,
	name: string,
	stack: number,
	bot: string | null = null,
	timeBank = 0
): Player {
	return {
		playerId,
		name,
		stack,
		bot,
		sittingOut: false,
		sitOutNext: false,
		leaving: false,
		pendingRebuy: 0,
		timeBank,
		connected: true,
		absentHands: 0,
		actedThisHand: false,
		timedOutThisHand: false,
		disconnectedThisHand: false
	};
}

/** A player taken out of a tournament table to sit at another (P11.6). */
export interface MovedOut {
	playerId: string;
	name: string;
	bot: string | null;
	chips: number;
	/** Sitting out when they left. */
	away: boolean;
}

/** Who played a seat in a finished hand (P4.6). */
export interface HandSeat {
	readonly playerId: string;
	readonly name: string;
	readonly bot: string | null;
}

/** A hand that ended, with who was dealt into each seat (null for seats not dealt in). */
export interface Finished {
	readonly handNo: number;
	readonly state: HandState;
	readonly seats: readonly (HandSeat | null)[];
	/** The deal's salts, when it was dealt with a commitment (P7.9, deal.ts). */
	readonly salts?: readonly string[];
}

/** A voluntary post-hand reveal for an already-finished hand (P8.1). */
export interface HandReveal {
	readonly handNo: number;
	/** Every seat that voluntarily revealed its hand in `handNo`. */
	readonly shown: readonly number[];
}

export type EventData = Record<string, unknown>;

/** A public change at the table. `seq` increases by one per event. */
export interface TableEvent {
	readonly seq: number;
	readonly kind: string;
	readonly data: EventData;
}

/** The clock for the player to act. */
export interface Turn {
	readonly seat: number;
	/** The seq of the event that started the turn. */
	readonly seq: number;
	readonly started: number;
	/** When the action time runs out; after it the time bank runs. */
	readonly deadline: number;
	/** When the time bank runs out too and the player is timed out. */
	readonly final: number;
}

/** A seat held for a player while they buy in (rule 2.4). */
export interface Reservation {
	playerId: string;
	name: string;
	/** When the hold runs out; null while a bot plays out the hand before giving up the seat. */
	until: number | null;
	/** The bot that gives up the seat when the current hand ends. */
	bot: string | null;
}

/** A player on the waitlist. */
export interface Waiting {
	readonly playerId: string;
	readonly name: string;
}

/**
 * Chips that went back from the table to a player's wallet (P4.2).
 *
 * `left` is set when the player left, taking `chips`: their stack and any
 * rebuy still waiting. Otherwise the player stays and `chips` is the part of a
 * waiting rebuy that no longer fit the buy-in range when the hand ended.
 */
export interface Departure {
	readonly playerId: string;
	readonly seat: number;
	readonly chips: number;
	readonly left: boolean;
	readonly bot: boolean;
	/** In a tournament bust, the player id(s) who won the pot eliminating this seat (P16.2 PKO). */
	readonly eliminatedBy?: readonly string[];
}

const wallClock = (): number => Date.now() / 1000;

/** What the seat to act may do, in words, for the message of a refused action. */
export function describeLegal(hand: HandState): string {
	const legal = legalActions(hand);
	const options: string[] = [];
	if (legal.canCheck) options.push('check');
	if (legal.call) options.push(`call ${legal.call}`);
	if (legal.raiseKind !== null) {
		const verb = legal.raiseKind === 'bet' ? 'bet' : 'raise to';
		options.push(
			legal.minTo === legal.maxTo
				? `${verb} ${legal.minTo}`
				: `${verb} ${legal.minTo} to ${legal.maxTo}`
		);
	}
	if (legal.canFold) options.push('fold');
	if (options.length < 2) return `you may ${options[0] ?? 'wait'}`;
	return `you may ${options.slice(0, -1).join(', ')} or ${options[options.length - 1]}`;
}

/** One cash table. Every method either applies a whole change or throws `TableError`. */
export class Table {
	/** The stakes and size; a tournament's blinds change between hands (`setStakes`). */
	config: TableConfig;
	/** A tournament table (P11.6): see the rules at the top of this file. */
	tournament = false;
	/** Big-Blind Ante mode (P16.1): the big blind alone posts the single table ante. */
	bigBlindAnte = false;
	/** Active hand's Big-Blind Ante dead-money pool, awarded to the main-pot winner(s) at showdown. */
	bbaHand: { readonly seat: number; readonly amount: number } | null = null;
	/** At a multi-table tournament's table: players to move to another table when their hand ends. */
	moving = new Set<string>();
	/**
	 * Players taken out to move to another table, with the chips they carry, until their
	 * coordinator seats them there (P11.6). Saved with the table, in the save that took
	 * them out, so a restart never loses them.
	 */
	movedOut: MovedOut[] = [];
	readonly clock: () => number;
	/** The clock of the player to act, while a hand is in progress. */
	turn: Turn | null = null;
	seats: (Player | null)[];
	/** The current hand, or the last one once it is over, until the next starts. */
	hand: HandState | null = null;
	/** The player id in each seat when `hand` was dealt. */
	handPlayers: (string | null)[];
	handNo = 0;
	/** The button seat of the last hand dealt. */
	button: number | null = null;
	seq = 0;
	/** Events not yet taken with `drainEvents`. */
	events: TableEvent[] = [];
	/** Finished hands not yet taken with `drainFinished`. */
	finished: Finished[] = [];
	/** Post-hand voluntary reveals not yet taken with `drainReveals` (P8.1). */
	handReveals: HandReveal[] = [];
	/** Post-hand rabbit-hunt reveals not yet taken with `drainRabbitHunts` (P14.1). */
	handRabbitHunts: HandRabbitHunt[] = [];
	/** Players who left, not yet taken with `drainDepartures`. */
	departures: Departure[] = [];
	/** Seats that voluntarily revealed their cards after `hand` ended (P8.1). */
	voluntaryShown = new Set<number>();
	/** Seats that explicitly mucked after `hand` ended, dismissing the show prompt (P8.1). */
	voluntaryMucked = new Set<number>();
	/** Opt-in private house rule: unanimous all-in Run It Twice (P14.1, D-41). */
	allowRunItTwice = false;
	/** Opt-in private house rule: post-fold Rabbit Hunting (P14.1, D-41). */
	allowRabbitHunt = false;
	/** Active Run It Twice unanimous consent prompt while all live seats are all-in pre-river. */
	runItTwiceVote: RunItTwiceVoteState | null = null;
	/** Next-street cards revealed after an uncontested pre-river fold via Rabbit Hunting. */
	rabbitHunted: RabbitHuntState | null = null;
	/**
	 * The current hand's secret salts and its commitment, when it was dealt with
	 * them (P7.9, deal.ts); null for a hand dealt without, as the tests' are.
	 */
	deal: { readonly salts: readonly string[]; readonly commitment: string } | null = null;
	/** Held seats by seat number (rule 2.4). */
	reservations = new Map<number, Reservation>();
	/** Players waiting for a seat, first come first served. */
	waitlist: Waiting[] = [];

	constructor(config: TableConfig, clock: () => number = wallClock) {
		this.config = config;
		this.clock = clock;
		this.seats = new Array<Player | null>(config.seatCount).fill(null);
		this.handPlayers = new Array<string | null>(config.seatCount).fill(null);
	}

	// Reading the table

	get handInProgress(): boolean {
		return this.hand !== null && !isOver(this.hand);
	}

	/** The occupied seats, in seat order. */
	players(): [seat: number, player: Player][] {
		const found: [number, Player][] = [];
		this.seats.forEach((player, seat) => {
			if (player !== null) found.push([seat, player]);
		});
		return found;
	}

	seatOf(playerId: string): number | null {
		const seat = this.seats.findIndex((player) => player?.playerId === playerId);
		return seat === -1 ? null : seat;
	}

	/** Whether `seat` was dealt into the hand in progress. */
	inHand(seat: number): boolean {
		const hand = this.hand;
		return hand !== null && !isOver(hand) && hand.dealtIn[seat] === true;
	}

	/** The seat's chips behind right now, including during a hand. */
	stackOf(seat: number): number {
		const player = this.seats[seat] ?? null;
		if (player === null) throw new TableError('unknown_seat', `S${seat} is empty`);
		if (this.inHand(seat)) return (this.hand as HandState).stacks[seat];
		return player.stack;
	}

	/**
	 * What the seat has put into the hand in progress: nothing between hands. A table that
	 * closes mid-hand owes it back with the stack, since the hand is never finished.
	 */
	inPotOf(seat: number): number {
		const bba = this.bbaHand !== null && this.bbaHand.seat === seat ? this.bbaHand.amount : 0;
		return (this.inHand(seat) ? (this.hand as HandState).contributions[seat] : 0) + bba;
	}

	/** Seats that would be dealt into a hand started now (rule 2.1). */
	dealtInNext(): number[] {
		return this.players()
			.filter(
				([, player]) =>
					(this.tournament || !player.sittingOut) && !player.leaving && player.stack > 0
			)
			.map(([seat]) => seat);
	}

	canStart(): boolean {
		return !this.handInProgress && this.dealtInNext().length >= 2;
	}

	get toAct(): number | null {
		return this.handInProgress ? (this.hand as HandState).toAct : null;
	}

	/** The engine's private view of the current or last hand for `seat`. */
	view(seat: number): SeatView | null {
		return this.hand === null ? null : seatView(this.hand, seat);
	}

	/**
	 * Whether `seat` may voluntarily reveal or explicitly muck its hidden cards
	 * after the last hand ended (P8.1): true only for a non-all-in losing showdown
	 * seat (in `result.mucked`) or the sole uncontested pot winner, while they
	 * have not yet shown or explicitly mucked. All-in hands and winning showdown
	 * hands are already revealed, and folded hands never show (rule 12.4).
	 */
	canVoluntarilyShow(seat: number): boolean {
		const hand = this.hand;
		if (hand === null || !isOver(hand) || hand.result === null) return false;
		if (!hand.dealtIn[seat] || hand.folded[seat]) return false;
		if (hand.result.tabled) return false;
		if (this.voluntaryShown.has(seat) || this.voluntaryMucked.has(seat)) return false;
		if (hand.result.showdown) return hand.result.mucked.includes(seat);
		return true;
	}

	/** Whether `playerId` may voluntarily show or explicitly muck right now (P8.1). */
	canShowCards(playerId: string): boolean {
		const seat = this.seatOf(playerId);
		return seat !== null && this.handPlayers[seat] === playerId && this.canVoluntarilyShow(seat);
	}

	/** Seats whose hands are publicly shown for the current/last finished hand (engine + voluntary). */
	effectiveShown(): number[] {
		const result = this.hand?.result;
		if (!result) return [];
		const shown = [...result.shown];
		for (const seat of [...this.voluntaryShown].sort((a, b) => a - b)) {
			if (!shown.includes(seat)) shown.push(seat);
		}
		return shown;
	}

	/** Seats that mucked unseen at showdown and have not voluntarily shown since (P8.1). */
	effectiveMucked(): number[] {
		const result = this.hand?.result;
		if (!result) return [];
		return result.mucked.filter((seat) => !this.voluntaryShown.has(seat));
	}

	/** Whether `seat` is shown with a `Mucked` badge after the last hand ended (P8.1). */
	isSeatMucked(seat: number): boolean {
		const hand = this.hand;
		const result = hand?.result ?? null;
		if (hand === null || result === null || !hand.dealtIn[seat] || hand.folded[seat]) return false;
		if (this.voluntaryShown.has(seat) || result.shown.includes(seat)) return false;
		return result.mucked.includes(seat) || (!result.showdown && this.voluntaryMucked.has(seat));
	}

	// Seating

	private seated(playerId: string): [number, Player] {
		const seat = this.seatOf(playerId);
		if (seat === null) throw new TableError('not_seated', `${playerId} is not seated here`);
		return [seat, this.seats[seat] as Player];
	}

	private isSeat(seat: unknown): seat is number {
		return (
			Number.isInteger(seat) && (seat as number) >= 0 && (seat as number) < this.config.seatCount
		);
	}

	/**
	 * A tournament's next level (P11.6): new blinds and ante from the next hand on. The
	 * buy-in range is kept. Throws `RangeError` for stakes the engine refuses.
	 */
	setStakes(smallBlind: number, bigBlind: number, ante: number): void {
		const c = this.config;
		if (c.smallBlind === smallBlind && c.bigBlind === bigBlind && c.ante === ante) return;
		this.config = tableConfig({ ...c, smallBlind, bigBlind, ante });
		this.emit('level', { small_blind: smallBlind, big_blind: bigBlind, ante });
	}

	/** Seat a player with a buy-in. They are dealt in from the next hand. */
	sit(
		seat: number,
		playerId: string,
		name: string,
		buyIn: number,
		bot: string | null = null
	): void {
		if (!this.isSeat(seat))
			throw new TableError('unknown_seat', `there is no seat ${String(seat)}`);
		if (!playerId || !name) throw new TableError('bad_request', 'a player needs an id and a name');
		if (this.seatOf(playerId) !== null) {
			throw new TableError('already_seated', `${playerId} already has a seat here`);
		}
		if (this.seats[seat] !== null) throw new TableError('seat_taken', `S${seat} is taken`);
		const held = this.reservations.get(seat);
		if (held !== undefined && held.playerId !== playerId) {
			throw new TableError('seat_taken', `S${seat} is held for another player`);
		}
		this.checkBuyIn(buyIn, 0);
		this.seats[seat] = newPlayer(playerId, name, buyIn, bot, this.config.timeBankSeconds);
		// A player who sits anywhere gives up any other hold and their place in line.
		for (const [other, hold] of [...this.reservations]) {
			if (hold.playerId === playerId) this.reservations.delete(other);
		}
		this.waitlist = this.waitlist.filter((w) => w.playerId !== playerId);
		this.emit('seated', { seat, name, bot, stack: buyIn });
	}

	/**
	 * At a tournament table (P11.6): seat a player who brings their tournament chips from
	 * another table of the same tournament, or a bot of its field. No buy-in range applies.
	 */
	seatEntrant(
		seat: number,
		playerId: string,
		name: string,
		stack: number,
		bot: string | null,
		away = false
	): void {
		if (!this.tournament)
			throw new TableError('bad_request', 'only a tournament table seats entrants');
		if (!this.isSeat(seat))
			throw new TableError('unknown_seat', `there is no seat ${String(seat)}`);
		if (this.seatOf(playerId) !== null) {
			throw new TableError('already_seated', `${playerId} already has a seat here`);
		}
		if (this.seats[seat] !== null) throw new TableError('seat_taken', `S${seat} is taken`);
		if (!Number.isSafeInteger(stack) || stack <= 0) {
			throw new TableError('bad_buy_in', 'an entrant brings a positive whole number of chips');
		}
		const player = newPlayer(playerId, name, stack, bot, this.config.timeBankSeconds);
		// A person moved here sits out if they did there, and is away until their client
		// follows this table (Tables.join marks them connected).
		if (bot === null && away) player.sittingOut = true;
		if (bot === null) player.connected = false;
		this.seats[seat] = player;
		this.emit('seated', { seat, name, bot, stack });
	}

	/**
	 * At a tournament table (P11.6): take a player out between their hands, to seat them
	 * at another table of the tournament. Returns their chips, or null while a hand they
	 * are in is under way.
	 */
	takeOut(playerId: string): number | null {
		const [seat, player] = this.seated(playerId);
		if (this.inHand(seat)) {
			this.moving.add(playerId);
			return null;
		}
		this.moveOut(seat, player);
		return player.stack;
	}

	private moveOut(seat: number, player: Player): void {
		this.moving.delete(player.playerId);
		this.seats[seat] = null;
		this.movedOut.push({
			playerId: player.playerId,
			name: player.name,
			bot: player.bot,
			chips: player.stack,
			away: player.sittingOut || player.sitOutNext
		});
		this.emit('left', { seat, stack: player.stack, reason: 'moved' });
	}

	/** A moved player is seated at their new table: forget them here. */
	moved(playerId: string): void {
		this.movedOut = this.movedOut.filter((m) => m.playerId !== playerId);
	}

	/** Cancel any pending mid-hand tournament moves at this table. */
	cancelMoves(): void {
		this.moving.clear();
	}

	private checkBuyIn(amount: number, stack: number): void {
		const { minBuyIn: low, maxBuyIn: high } = this.config;
		if (!Number.isInteger(amount) || amount <= 0) {
			throw new TableError('bad_buy_in', 'a buy-in is a positive whole number of chips');
		}
		if (!(low <= stack + amount && stack + amount <= high)) {
			throw new TableError(
				'bad_buy_in',
				`the stack after buying in must be ${low} to ${high} chips; it would be ${stack + amount}`
			);
		}
	}

	/**
	 * Leave now, or when the current hand ends if the player is in it.
	 * Returns the departure when the seat is freed at once, otherwise null.
	 */
	leave(playerId: string): Departure | null {
		const [seat, player] = this.seated(playerId);
		if (!this.inHand(seat)) return this.remove(seat);
		if (!player.leaving) {
			player.leaving = true;
			this.emit('leaving', { seat });
			if (this.runItTwiceVote !== null && this.runItTwiceVote.seats.includes(seat)) {
				this.resolveRunItTwiceVote(false);
			} else {
				this.foldAbsent();
			}
		}
		return null;
	}

	/** Sit out now, or when the current hand ends if the player is in it. */
	sitOut(playerId: string): void {
		const [seat, player] = this.seated(playerId);
		player.sitOutNextBb = false;
		if (player.sittingOut || player.sitOutNext) return;
		if (this.inHand(seat)) {
			player.sitOutNext = true;
			this.emit('sitting_out_next', { seat });
			// At a tournament the hand goes on without them: a turn they have now is folded.
			if (this.tournament && this.turn?.seat === seat) {
				this.turn = null;
				this.foldAbsent();
			}
		} else {
			player.sittingOut = true;
			this.emit('sat_out', { seat, reason: 'asked' });
		}
	}

	/**
	 * Toggle sitting out right before the next hand where this seat would post the big blind
	 * (P13.1, cash tables only). Lets players finish their free orbit hands first.
	 */
	setSitOutNextBb(playerId: string, enabled: boolean): void {
		const [seat, player] = this.seated(playerId);
		if (this.tournament) {
			throw new TableError('bad_request', 'sit out next big blind is for cash tables only');
		}
		if (player.leaving) {
			throw new TableError('bad_request', 'a player who is leaving cannot sit out');
		}
		if (enabled) {
			if (player.sittingOut || player.sitOutNext) {
				player.sitOutNextBb = false;
				return;
			}
			if (player.sitOutNextBb) return;
			player.sitOutNextBb = true;
			this.emit('sitting_out_next_bb', { seat, enabled: true });
		} else {
			if (!player.sitOutNextBb) return;
			player.sitOutNextBb = false;
			this.emit('sitting_out_next_bb', { seat, enabled: false });
		}
	}

	/**
	 * Sit out any cash seat queued with `sitOutNextBb` that would post the big blind on the
	 * next dealt hand (P13.1). Repeats if sitting one out shifts the big blind onto another
	 * queued seat. Returns whether any seat was sat out.
	 */
	applySitOutNextBb(): boolean {
		if (this.tournament || this.handInProgress || this.button === null) return false;
		let changed = false;
		for (;;) {
			const dealt = this.dealtInNext();
			if (dealt.length < 2) break;
			const nextBtn = nextButton(this.button, new Set(dealt), this.config.seatCount);
			const [, nextBb] = blindSeats(nextBtn, new Set(dealt), this.config.seatCount);
			const player = this.seats[nextBb];
			if (!player || !player.sitOutNextBb) break;
			player.sitOutNextBb = false;
			player.sittingOut = true;
			this.emit('sat_out', { seat: nextBb, reason: 'next_bb' });
			changed = true;
		}
		return changed;
	}

	/** Come back from sitting out; dealt in from the next hand (rule 2.2). */
	sitIn(playerId: string): void {
		const [seat, player] = this.seated(playerId);
		if (player.leaving)
			throw new TableError('bad_request', 'a player who is leaving cannot sit in');
		if (!(player.sittingOut || player.sitOutNext || player.sitOutNextBb)) return;
		player.sittingOut = false;
		player.sitOutNext = false;
		player.sitOutNextBb = false;
		this.emit('sat_in', { seat });
	}

	/** Configure per-seat cash-table automatic top-up between hands (P13.3). */
	setAutoRebuy(
		playerId: string,
		mode: AutoRebuyMode,
		target: number | null = null,
		threshold: number | null = null
	): void {
		const [seat, player] = this.seated(playerId);
		if (this.tournament) throw new TableError('bad_request', 'a tournament has no rebuys');
		if (player.leaving) {
			throw new TableError('bad_request', 'a player who is leaving cannot configure auto-rebuy');
		}
		if (mode === 'off') {
			delete player.autoRebuy;
			this.emit('auto_rebuy', { seat, mode: 'off' });
			return;
		}
		const { minBuyIn, maxBuyIn } = this.config;
		const resolvedTarget = target ?? maxBuyIn;
		if (
			!Number.isInteger(resolvedTarget) ||
			resolvedTarget < minBuyIn ||
			resolvedTarget > maxBuyIn
		) {
			throw new TableError(
				'bad_buy_in',
				`auto-rebuy target must be ${minBuyIn} to ${maxBuyIn} chips`
			);
		}
		let resolvedThreshold: number;
		if (mode === 'full_stack') {
			resolvedThreshold = resolvedTarget;
		} else {
			resolvedThreshold = threshold ?? Math.min(minBuyIn, resolvedTarget);
			if (
				!Number.isInteger(resolvedThreshold) ||
				resolvedThreshold < 1 ||
				resolvedThreshold > resolvedTarget
			) {
				throw new TableError(
					'bad_buy_in',
					`auto-rebuy threshold must be 1 to ${resolvedTarget} chips`
				);
			}
		}
		player.autoRebuy = { mode, target: resolvedTarget, threshold: resolvedThreshold };
		this.emit('auto_rebuy', {
			seat,
			mode,
			target: resolvedTarget,
			threshold: resolvedThreshold
		});
	}

	/** Chips needed right now to satisfy `seat`'s auto-rebuy setting between hands, or 0 (P13.3). */
	autoRebuyNeeded(seat: number): number {
		if (this.tournament || this.handInProgress) return 0;
		const player = this.seats[seat];
		if (
			player === null ||
			player.bot !== null ||
			player.leaving ||
			player.sittingOut ||
			!player.autoRebuy
		) {
			return 0;
		}
		const { mode, target, threshold } = player.autoRebuy;
		const trigger = mode === 'full_stack' ? target : threshold;
		if (player.stack >= trigger) return 0;
		return Math.max(0, Math.min(this.config.maxBuyIn, target) - player.stack);
	}

	/** Record that the player's connection dropped or came back (rule 13.2). */
	setConnected(playerId: string, connected: boolean): void {
		const [seat, player] = this.seated(playerId);
		if (player.connected === connected) return;
		player.connected = connected;
		if (!connected && this.inHand(seat)) player.disconnectedThisHand = true;
		if (connected) player.absentHands = 0;
		this.emit(connected ? 'connected' : 'disconnected', { seat });
		if (this.turn !== null && this.turn.seat === seat) this.startTurn(true);
	}

	/**
	 * Add chips, keeping the stack within the buy-in range. During a hand the
	 * player is in, the chips are added when it ends.
	 */
	rebuy(playerId: string, amount: number): void {
		const [seat, player] = this.seated(playerId);
		if (this.tournament) throw new TableError('bad_request', 'a tournament has no rebuys');
		if (player.leaving) throw new TableError('bad_request', 'a player who is leaving cannot rebuy');
		if (this.inHand(seat)) {
			// The stack at the end of the hand is not known yet. Check against
			// the chips behind now, and fit the rebuy to the range when it is added.
			if (!Number.isInteger(amount) || amount <= 0) {
				throw new TableError('bad_buy_in', 'a rebuy is a positive whole number of chips');
			}
			const behind = (this.hand as HandState).stacks[seat];
			if (player.pendingRebuy + amount + behind > this.config.maxBuyIn) {
				throw new TableError(
					'bad_buy_in',
					`the stack after a rebuy must be at most ${this.config.maxBuyIn} chips`
				);
			}
			player.pendingRebuy += amount;
			this.emit('rebuy_pending', { seat, amount });
			return;
		}
		this.checkBuyIn(amount, player.stack);
		player.stack += amount;
		this.emit('rebought', { seat, amount, stack: player.stack });
	}

	/**
	 * Add tournament add-on chips to a seated player (P16.2, D-1 play chips).
	 * Applied immediately between hands, or at the end of the current hand if mid-hand.
	 */
	addTournamentChips(playerId: string, amount: number): void {
		const [seat, player] = this.seated(playerId);
		if (!this.tournament) {
			throw new TableError('bad_request', 'only a tournament table takes add-ons');
		}
		if (!Number.isSafeInteger(amount) || amount <= 0) {
			throw new TableError('bad_buy_in', 'an add-on is a positive whole number of chips');
		}
		if (this.inHand(seat)) {
			player.pendingAddon = (player.pendingAddon ?? 0) + amount;
			this.emit('addon_pending', { seat, amount });
			return;
		}
		player.stack += amount;
		this.emit('addon', { seat, amount, stack: player.stack });
	}

	private remove(seat: number, eliminatedBy?: readonly string[]): Departure {
		const player = this.seats[seat] as Player;
		this.seats[seat] = null;
		// A rebuy that never reached the table goes back too.
		const chips = player.stack + player.pendingRebuy;
		const departure: Departure = {
			playerId: player.playerId,
			seat,
			chips,
			left: true,
			bot: player.bot !== null,
			...(eliminatedBy && eliminatedBy.length > 0 ? { eliminatedBy: [...eliminatedBy] } : {})
		};
		this.departures.push(departure);
		this.emit('left', { seat, stack: chips });
		return departure;
	}

	// Held seats and the waitlist (rule 2.4)

	/** The seat held for `playerId`, if any. */
	reservationOf(playerId: string): number | null {
		for (const [seat, hold] of this.reservations) {
			if (hold.playerId === playerId) return seat;
		}
		return null;
	}

	/** The player's place on the waitlist, counting from 1. */
	waitlistPosition(playerId: string): number | null {
		const index = this.waitlist.findIndex((w) => w.playerId === playerId);
		return index === -1 ? null : index + 1;
	}

	/** Empty seats nobody holds. */
	freeSeats(): number[] {
		const free: number[] = [];
		this.seats.forEach((player, seat) => {
			if (player === null && !this.reservations.has(seat)) free.push(seat);
		});
		return free;
	}

	/** Bots' seats nobody holds, which a player can claim. */
	botSeats(): number[] {
		return this.players()
			.filter(([seat, player]) => player.bot !== null && !this.reservations.has(seat))
			.map(([seat]) => seat);
	}

	people(): number {
		return this.players().filter(([, player]) => player.bot === null).length;
	}

	/** Held seats in seat order. */
	holds(): [seat: number, hold: Reservation][] {
		return [...this.reservations].sort(([a], [b]) => a - b);
	}

	/** When the next hold runs out. */
	reservationDeadline(): number | null {
		let soonest: number | null = null;
		for (const hold of this.reservations.values()) {
			if (hold.until !== null && (soonest === null || hold.until < soonest)) soonest = hold.until;
		}
		return soonest;
	}

	/**
	 * Hold a seat for `playerId` while they buy in. Returns the seat.
	 *
	 * Without a `seat`, a seat the player already holds, else an empty seat,
	 * else a bot's. A bot gives up its seat at once between hands and when its
	 * hand ends otherwise; the hold's time starts then. Holding a new seat gives
	 * up the player's old hold and their place in line.
	 */
	reserve(playerId: string, name: string, seat: number | null = null): number {
		if (!playerId || !name) throw new TableError('bad_request', 'a player needs an id and a name');
		if (this.seatOf(playerId) !== null) {
			throw new TableError('already_seated', `${playerId} already has a seat here`);
		}
		const current = this.reservationOf(playerId);
		if (seat === null) {
			if (current !== null) return current;
			const free = this.freeSeats();
			const bots = this.botSeats();
			if (!free.length && !bots.length) {
				throw new TableError('seat_taken', 'every seat is taken; join the waitlist');
			}
			// Prefer a bot that is not in the hand, so the player can sit at once.
			const idle = bots.filter((s) => !this.inHand(s));
			seat = free.length ? free[0] : (idle.length ? idle : bots)[0];
		}
		if (!this.isSeat(seat))
			throw new TableError('unknown_seat', `there is no seat ${String(seat)}`);
		if (seat === current) return seat;
		if (this.reservations.has(seat)) {
			throw new TableError('seat_taken', `S${seat} is held for another player`);
		}
		const occupant = this.seats[seat];
		if (occupant !== null && occupant.bot === null) {
			throw new TableError('seat_taken', `S${seat} is taken`);
		}
		if (current !== null) this.release(current, 'moved');
		this.waitlist = this.waitlist.filter((w) => w.playerId !== playerId);
		const hold: Reservation = { playerId, name, until: null, bot: null };
		this.reservations.set(seat, hold);
		this.emit('reserved', { seat, name });
		if (occupant !== null && this.inHand(seat)) {
			hold.bot = occupant.playerId;
		} else {
			if (occupant !== null) this.remove(seat);
			hold.until = this.clock() + RESERVE_SECONDS;
		}
		return seat;
	}

	/** Give up the player's hold, if any. A bot that was to leave stays. */
	cancelReservation(playerId: string): void {
		const seat = this.reservationOf(playerId);
		if (seat !== null) this.release(seat, 'cancelled');
	}

	private release(seat: number, reason: string): void {
		this.reservations.delete(seat);
		this.emit('reservation_ended', { seat, reason });
	}

	/** Wait for a seat at a full table. Returns the player's place in line. */
	joinWaitlist(playerId: string, name: string): number {
		if (!playerId || !name) throw new TableError('bad_request', 'a player needs an id and a name');
		if (this.seatOf(playerId) !== null) {
			throw new TableError('already_seated', `${playerId} already has a seat here`);
		}
		if (this.reservationOf(playerId) !== null) {
			throw new TableError('bad_request', 'a seat is already held for you');
		}
		const place = this.waitlistPosition(playerId);
		if (place !== null) return place;
		if (this.freeSeats().length || this.botSeats().length) {
			throw new TableError('bad_request', 'a seat is free; take it instead');
		}
		this.waitlist.push({ playerId, name });
		this.emit('waitlist', { count: this.waitlist.length });
		return this.waitlist.length;
	}

	leaveWaitlist(playerId: string): void {
		if (this.waitlistPosition(playerId) === null) return;
		this.waitlist = this.waitlist.filter((w) => w.playerId !== playerId);
		this.emit('waitlist', { count: this.waitlist.length });
	}

	/** Expire holds whose time ran out and offer free seats to the waitlist, in order. */
	settleSeats(): void {
		const now = this.clock();
		for (const [seat, hold] of this.holds()) {
			if (hold.until !== null && now >= hold.until) this.release(seat, 'expired');
		}
		for (const seat of this.freeSeats()) {
			const waiting = this.waitlist.shift();
			if (waiting === undefined) break;
			this.reservations.set(seat, {
				playerId: waiting.playerId,
				name: waiting.name,
				until: now + RESERVE_SECONDS,
				bot: null
			});
			this.emit('reserved', { seat, name: waiting.name });
			this.emit('waitlist', { count: this.waitlist.length });
		}
	}

	// Hands

	/**
	 * Deal the next hand. `rng` picks the button for the first hand, then shuffles.
	 * With `salts`, 52 secret salts, the deal is committed to (P7.9).
	 */
	startHand(rng: Random, salts: readonly string[] | null = null): HandState {
		if (this.handInProgress) {
			throw new TableError('hand_in_progress', 'a hand is already in progress');
		}
		const dealt = this.dealtInNext();
		if (dealt.length < 2) {
			throw new TableError('bad_request', 'a hand needs at least two players dealt in');
		}
		const stacks = new Array<number | null>(this.config.seatCount).fill(null);
		for (const seat of dealt) stacks[seat] = (this.seats[seat] as Player).stack;
		const button =
			this.button === null
				? initialButton(dealt, rng)
				: nextButton(this.button, new Set(dealt), this.config.seatCount);
		let bbaHand: { readonly seat: number; readonly amount: number } | null = null;
		let config = handConfigOf(this.config);
		if (this.bigBlindAnte && this.config.ante > 0) {
			// TDA Big-Blind Ante ("Big Blind First", P16.1): the big blind posts their blind first,
			// then pays the single table ante from remaining chips as dead money in the main pot.
			const [, bigSeat] = blindSeats(button, new Set(dealt), this.config.seatCount);
			const bbStack = stacks[bigSeat] ?? 0;
			const bbaPaid = Math.min(this.config.ante, Math.max(0, bbStack - this.config.bigBlind));
			if (bbaPaid > 0) {
				stacks[bigSeat] = bbStack - bbaPaid;
				bbaHand = { seat: bigSeat, amount: bbaPaid };
			}
			config = handConfig(this.config.smallBlind, this.config.bigBlind, 0);
		}
		const state = startHand(config, stacks, button, { rng });
		this.bbaHand = bbaHand;
		for (const seat of dealt) {
			const player = this.seats[seat] as Player;
			player.actedThisHand = false;
			player.timedOutThisHand = false;
			player.disconnectedThisHand = !player.connected;
			player.timeBank = Math.min(
				this.config.timeBankSeconds,
				player.timeBank + this.config.bankRefillSeconds
			);
		}
		this.hand = state;
		this.voluntaryShown.clear();
		this.voluntaryMucked.clear();
		this.runItTwiceVote = null;
		this.rabbitHunted = null;
		this.deal = salts === null ? null : { salts, commitment: dealCommitment(state.deck, salts) };
		this.handPlayers = this.seats.map((p) => p?.playerId ?? null);
		this.handNo += 1;
		this.button = button;
		this.emit('hand_started', {
			hand_no: this.handNo,
			button,
			small_blind_seat: state.smallBlindSeat,
			big_blind_seat: state.bigBlindSeat,
			dealt_in: state.dealtIn.flatMap((dealtIn, seat) => (dealtIn ? [seat] : [])),
			stacks: [...state.startingStacks],
			posts: state.posts.map((p) => ({
				seat: p.seat,
				kind: p.kind,
				amount: p.amount,
				all_in: p.allIn
			})),
			...(this.bbaHand !== null
				? { big_blind_ante: { seat: this.bbaHand.seat, amount: this.bbaHand.amount } }
				: {})
		});
		this.afterChange(null, state);
		return state;
	}

	/**
	 * Deal a set-up practice hand from a replay decision or focused drill (P8.6, P10.6, P15.3):
	 * resets the active practice seats' stacks to `spec.startingStacks`, deals `spec.deck`,
	 * replays `spec.actions` emitting public events, and stops on the guest's turn to act.
	 */
	startSetupHand(spec: MultiSetupHandSpec, salts: readonly string[] | null = null): HandState {
		if (this.handInProgress) {
			throw new TableError('hand_in_progress', 'a hand is already in progress');
		}
		const seatCount = spec.startingStacks.length;
		const seatIndices = Array.from({ length: seatCount }, (_, s) => s);
		for (const seat of seatIndices) {
			const player = this.seats[seat];
			if (player === null || player.sittingOut || player.leaving) {
				throw new TableError('bad_request', 'a set-up hand needs all practice seats active');
			}
		}
		for (const seat of seatIndices) {
			(this.seats[seat] as Player).stack = spec.startingStacks[seat];
		}
		let state = startHand(handConfigOf(this.config), [...spec.startingStacks], spec.button, {
			deck: spec.deck
		});
		for (const seat of seatIndices) {
			const player = this.seats[seat] as Player;
			player.actedThisHand = false;
			player.timedOutThisHand = false;
			player.disconnectedThisHand = !player.connected;
			player.timeBank = Math.min(
				this.config.timeBankSeconds,
				player.timeBank + this.config.bankRefillSeconds
			);
		}
		this.hand = state;
		this.voluntaryShown.clear();
		this.voluntaryMucked.clear();
		this.runItTwiceVote = null;
		this.rabbitHunted = null;
		this.deal = salts === null ? null : { salts, commitment: dealCommitment(state.deck, salts) };
		this.handPlayers = this.seats.map((p) => p?.playerId ?? null);
		this.handNo += 1;
		this.button = spec.button;
		this.emit('hand_started', {
			hand_no: this.handNo,
			button: spec.button,
			small_blind_seat: state.smallBlindSeat,
			big_blind_seat: state.bigBlindSeat,
			dealt_in: seatIndices,
			stacks: [...state.startingStacks],
			posts: state.posts.map((p) => ({
				seat: p.seat,
				kind: p.kind,
				amount: p.amount,
				all_in: p.allIn
			})),
			...(this.bbaHand !== null
				? { big_blind_ante: { seat: this.bbaHand.seat, amount: this.bbaHand.amount } }
				: {})
		});
		for (const act of spec.actions) {
			const before = state;
			state = apply(before, act);
			this.hand = state;
			if (state.actions.length > before.actions.length) {
				const record = state.actions[state.actions.length - 1];
				this.emit('action', {
					seat: record.seat,
					street: STREET_LABELS[record.street],
					action: record.kind,
					to: record.to,
					added: record.added,
					all_in: record.allIn,
					pot: potTotal(state)
				});
			}
			if (state.board.length > before.board.length) {
				this.emit('board', {
					street: STREET_LABELS[state.street],
					cards: state.board.slice(before.board.length).map(cardStr),
					board: state.board.map(cardStr)
				});
			}
		}
		if (isOver(state)) {
			this.turn = null;
			this.finishHand(state);
		} else {
			this.startTurn();
		}
		return state;
	}

	/**
	 * Apply the player's action. Only the seat to act may act.
	 *
	 * With `seq`, the seq of the state the player saw, an action meant for an
	 * earlier turn is refused as stale rather than applied to this one.
	 */
	act(playerId: string, action: Action, seq: number | null = null): void {
		const [seat] = this.seated(playerId);
		const hand = this.hand;
		if (hand !== null && !isOver(hand) && hand.toAct === seat && seq !== null) {
			if (this.turn !== null && seq < this.turn.seq) {
				throw new TableError(
					'stale',
					`that action was for an earlier turn (seq ${seq} < ${this.turn.seq})`
				);
			}
		}
		this.actSeat(seat, action);
	}

	/** Apply an action for `seat`, charging any time past the action clock to its bank. */
	actSeat(seat: number, action: Action, timedOut = false): void {
		const hand = this.hand;
		if (hand === null || isOver(hand)) {
			throw new TableError('hand_over', 'there is no hand in progress');
		}
		if (this.runItTwiceVote !== null) {
			throw new TableError('not_your_turn', 'waiting for Run It Twice consent');
		}
		if (hand.toAct !== seat) {
			throw new TableError('not_your_turn', `it is S${hand.toAct}'s turn, not S${seat}'s`);
		}
		const deferRit = this.allowRunItTwice && !this.tournament;
		let after: HandState;
		let pendingRunout = false;
		try {
			if (deferRit) {
				const res = applyOrDeferAllIn(hand, action);
				after = res.state;
				pendingRunout = res.pendingRunout;
			} else {
				after = apply(hand, action);
			}
		} catch (error) {
			if (!(error instanceof IllegalActionError)) throw error;
			throw new TableError('illegal_action', `That is not allowed now: ${describeLegal(hand)}.`);
		}
		const player = this.seats[seat] as Player;
		const turn = this.turn;
		if (timedOut) {
			player.timedOutThisHand = true;
			if (player.connected) player.timeBank = 0;
		} else {
			player.actedThisHand = true;
			player.absentHands = 0;
			if (turn !== null && turn.seat === seat) {
				const over = this.clock() - turn.deadline;
				if (over > 0) player.timeBank = Math.max(0, player.timeBank - over);
			}
		}
		this.turn = null;
		this.hand = after;
		if (pendingRunout) {
			this.emitAction(hand, after);
			this.beginRunItTwiceVote(after);
			return;
		}
		this.afterChange(hand, after);
		this.foldAbsent();
	}

	/** Start an 8-second unanimous Run It Twice consent vote for all live all-in seats (P14.1). */
	private beginRunItTwiceVote(state: HandState): void {
		const live: number[] = [];
		for (let s = 0; s < state.dealtIn.length; s++) {
			if (state.dealtIn[s] && !state.folded[s]) live.push(s);
		}
		const liveHumans = live.filter((s) => this.seats[s]?.bot === null && !this.seats[s]?.leaving);
		if (liveHumans.length === 0 || live.some((s) => this.seats[s]?.leaving)) {
			this.resolveRunItTwiceVote(false);
			return;
		}
		const votes: Record<number, boolean> = {};
		for (const s of live) {
			if (this.seats[s]?.bot !== null) votes[s] = true;
		}
		const deadline = Math.ceil(this.clock() + RUN_IT_TWICE_VOTE_SECONDS);
		this.runItTwiceVote = { seats: live, votes, deadline };
		this.emit('run_it_twice_prompt', { seats: live, deadline });
	}

	/** Cast a Run It Twice vote during an active all-in prompt (P14.1). */
	voteRunItTwice(playerId: string, accept: boolean): void {
		const [seat] = this.seated(playerId);
		const vote = this.runItTwiceVote;
		if (vote === null || this.hand === null || isOver(this.hand)) {
			throw new TableError('illegal_action', 'there is no active Run It Twice vote');
		}
		if (!vote.seats.includes(seat) || this.handPlayers[seat] !== playerId) {
			throw new TableError('illegal_action', 'only players all-in in this hand may vote');
		}
		if (Object.hasOwn(vote.votes, seat) && vote.votes[seat] === accept) return;
		vote.votes[seat] = accept;
		this.emit('run_it_twice_vote', { seat, accept });
		if (!accept) {
			this.resolveRunItTwiceVote(false);
			return;
		}
		if (vote.seats.every((s) => vote.votes[s] === true)) {
			this.resolveRunItTwiceVote(true);
		}
	}

	/** Resolve a timed-out Run It Twice vote as single-board. Returns whether it expired. */
	checkRunItTwiceVote(): boolean {
		const vote = this.runItTwiceVote;
		if (vote === null || this.clock() < vote.deadline) return false;
		this.resolveRunItTwiceVote(false);
		return true;
	}

	private resolveRunItTwiceVote(runItTwice: boolean): void {
		const before = this.hand;
		this.runItTwiceVote = null;
		if (before === null || isOver(before)) return;
		const final = resolveRunout(before, runItTwice);
		this.hand = final;
		if (final.board.length > before.board.length) {
			this.emit('board', {
				street: STREET_LABELS[final.street],
				cards: final.board.slice(before.board.length).map(cardStr),
				board: final.board.map(cardStr)
			});
		}
		this.emit('run_it_twice_resolved', {
			accepted: runItTwice && final.secondBoard !== undefined,
			...(final.secondBoard !== undefined ? { second_board: final.secondBoard.map(cardStr) } : {})
		});
		this.finishHand(final);
	}

	/** Whether `playerId` may trigger opt-in Rabbit Hunting right now (P14.1, rule 14.4). */
	canRabbitHunt(playerId: string): boolean {
		if (!this.allowRabbitHunt || this.tournament) return false;
		if (this.rabbitHunted !== null) return false;
		if (this.seatOf(playerId) === null) return false;
		const hand = this.hand;
		if (hand === null || !isOver(hand) || hand.result === null) return false;
		return !hand.result.showdown && hand.board.length < 5;
	}

	/**
	 * Reveal the single next board street after an uncontested pre-river fold on an opt-in
	 * private table (P14.1, rule 14.4). Never mutates the hand state, pot, or payouts.
	 */
	rabbitHunt(playerId: string): RabbitHuntState {
		const [seat] = this.seated(playerId);
		if (!this.allowRabbitHunt || this.tournament) {
			throw new TableError('illegal_action', 'rabbit hunting is not enabled at this table');
		}
		const hand = this.hand;
		if (hand === null || !isOver(hand) || hand.result === null) {
			throw new TableError(
				'hand_in_progress',
				'rabbit hunting is only available after a hand ends'
			);
		}
		if (this.rabbitHunted !== null) {
			throw new TableError('illegal_action', 'the next street was already revealed');
		}
		const revealed = rabbitHuntNextStreet(hand);
		if (revealed === null) {
			throw new TableError(
				'illegal_action',
				'rabbit hunting is only available after a pre-river fold'
			);
		}
		this.rabbitHunted = revealed;
		const cardCodes = revealed.cards.map(cardStr);
		this.handRabbitHunts.push({ handNo: this.handNo, cards: cardCodes });
		this.emit('rabbit_hunt', {
			seat,
			street: STREET_LABELS[revealed.street],
			cards: cardCodes
		});
		return revealed;
	}

	/** Rule 13.1: the seat to act checks if it can, otherwise folds. */
	timeOut(): Action {
		const hand = this.hand;
		if (hand === null || isOver(hand) || hand.toAct === null) {
			throw new TableError('hand_over', 'there is no hand in progress');
		}
		const action = timeoutAction(hand);
		this.emit('timed_out', { seat: hand.toAct });
		this.actSeat(hand.toAct, action, true);
		return action;
	}

	/**
	 * Voluntarily reveal the player's hidden cards after the hand ends (P8.1).
	 * Allowed only for a mucked non-all-in showdown hand or an uncontested pot win,
	 * while the player has not already shown or explicitly mucked.
	 */
	showCards(playerId: string): void {
		const [seat] = this.seated(playerId);
		const hand = this.hand;
		if (hand === null) {
			throw new TableError('hand_over', 'there is no finished hand to show');
		}
		if (!isOver(hand) || hand.result === null) {
			throw new TableError('hand_in_progress', 'you can only show cards after the hand ends');
		}
		if (this.handPlayers[seat] !== playerId || !hand.dealtIn[seat]) {
			throw new TableError('illegal_action', 'you were not dealt into this hand');
		}
		if (hand.folded[seat]) {
			throw new TableError('illegal_action', 'folded hands cannot be shown');
		}
		if (hand.result.tabled) {
			throw new TableError('illegal_action', 'all-in hands are already shown');
		}
		if (hand.result.shown.includes(seat) || this.voluntaryShown.has(seat)) {
			throw new TableError('illegal_action', 'your hand is already shown');
		}
		if (this.voluntaryMucked.has(seat)) {
			throw new TableError('illegal_action', 'you already mucked this hand');
		}
		if (hand.result.showdown && !hand.result.mucked.includes(seat)) {
			throw new TableError('illegal_action', 'your hand cannot be shown');
		}
		const hole = hand.holeCards[seat];
		if (hole === null) {
			throw new TableError('illegal_action', 'there are no cards to show');
		}
		this.voluntaryShown.add(seat);
		this.handReveals.push({
			handNo: this.handNo,
			shown: [...this.voluntaryShown].sort((a, b) => a - b)
		});
		this.emit('cards_shown', { seat, cards: hole.map(cardStr) });
	}

	/**
	 * Explicitly muck (keep hidden) the player's cards after the hand ends (P8.1),
	 * dismissing the show prompt. Never allowed for winning showdown hands or all-in showdowns.
	 */
	muckCards(playerId: string): void {
		const [seat] = this.seated(playerId);
		const hand = this.hand;
		if (hand === null) {
			throw new TableError('hand_over', 'there is no finished hand to muck');
		}
		if (!isOver(hand) || hand.result === null) {
			throw new TableError('hand_in_progress', 'you can only muck after the hand ends');
		}
		if (this.handPlayers[seat] !== playerId || !hand.dealtIn[seat]) {
			throw new TableError('illegal_action', 'you were not dealt into this hand');
		}
		if (hand.folded[seat]) {
			throw new TableError('illegal_action', 'you already folded this hand');
		}
		if (hand.result.tabled) {
			throw new TableError('illegal_action', 'all-in hands cannot be mucked');
		}
		if (hand.result.shown.includes(seat) || this.voluntaryShown.has(seat)) {
			throw new TableError('illegal_action', 'your hand is already shown');
		}
		if (this.voluntaryMucked.has(seat)) return;
		if (hand.result.showdown && !hand.result.mucked.includes(seat)) {
			throw new TableError('illegal_action', 'your hand cannot be mucked');
		}
		this.voluntaryMucked.add(seat);
		this.emit('cards_mucked', { seat });
	}

	/** Time out the player to act if their time has run out. Returns whether it did. */
	checkClock(): boolean {
		const turn = this.turn;
		if (turn === null || !this.handInProgress || this.clock() < turn.final) return false;
		this.timeOut();
		return true;
	}

	private startTurn(keepStart = false): void {
		const seat = this.toAct;
		if (seat === null) {
			this.turn = null;
			return;
		}
		const player = this.seats[seat] as Player;
		const kept = keepStart && this.turn !== null && this.turn.seat === seat ? this.turn : null;
		const started = kept !== null ? kept.started : this.clock();
		const deadline = started + this.config.actionSeconds;
		const final = deadline + (player.connected ? player.timeBank : 0);
		let seq: number;
		if (kept !== null) {
			seq = kept.seq;
		} else {
			this.emit('turn', { seat, started, deadline, final });
			seq = this.seq;
		}
		this.turn = { seat, seq, started, deadline, final };
	}

	/** Whether the player's turns are taken for them at once: leaving, or away from a tournament. */
	private absent(player: Player): boolean {
		return player.leaving || (this.tournament && (player.sittingOut || player.sitOutNext));
	}

	/**
	 * Fold for players who have left, whenever their turn comes (rule 2.3), and at a
	 * tournament for players sitting out (P11.6).
	 */
	private foldAbsent(): void {
		while (this.handInProgress) {
			const before = this.hand as HandState;
			const seat = before.toAct as number;
			const player = this.seats[seat];
			if (player === null || !this.absent(player)) return;
			// A player who is leaving never puts in more chips; checking costs nothing.
			const action = legalActions(before).canCheck ? Action.check() : Action.fold();
			this.turn = null;
			this.hand = apply(before, action);
			this.afterChange(before, this.hand);
		}
	}

	private emitAction(before: HandState | null, after: HandState): void {
		if (before !== null && after.actions.length > before.actions.length) {
			const record = after.actions[after.actions.length - 1];
			this.emit('action', {
				seat: record.seat,
				street: STREET_LABELS[record.street],
				action: record.kind,
				to: record.to,
				added: record.added,
				all_in: record.allIn,
				pot: potTotal(after)
			});
		}
	}

	private afterChange(before: HandState | null, after: HandState): void {
		this.emitAction(before, after);
		const shown = before !== null ? before.board.length : 0;
		if (after.board.length > shown) {
			this.emit('board', {
				street: STREET_LABELS[after.street],
				cards: after.board.slice(shown).map(cardStr),
				board: after.board.map(cardStr)
			});
		}
		if (isOver(after)) {
			this.turn = null;
			this.finishHand(after);
		} else if (this.tournament && this.absent(this.seats[after.toAct as number] as Player)) {
			this.turn = null;
			this.foldAbsent();
		} else if (this.turn === null || this.turn.seat !== after.toAct) {
			this.startTurn();
		}
	}

	private finishHand(final: HandState): void {
		const result = final.result;
		if (result === null) throw new Error('the hand is not over');
		const seatCount = numSeats(final);
		for (let seat = 0; seat < seatCount; seat++) {
			if (final.dealtIn[seat]) (this.seats[seat] as Player).stack = final.stacks[seat];
		}
		const winnings = [...result.winnings];
		const stacksOut = finalStacks(final);
		if (this.bbaHand !== null) {
			const bba = this.bbaHand;
			this.bbaHand = null;
			const mainWinners =
				result.pots[0]?.winners && result.pots[0].winners.length > 0
					? [...result.pots[0].winners]
					: final.dealtIn.flatMap((d, s) => (d && !final.folded[s] ? [s] : []));
			if (mainWinners.length > 0) {
				const [ordered, shares] = split(bba.amount, mainWinners, final.button, seatCount);
				for (let i = 0; i < ordered.length; i++) {
					const seat = ordered[i];
					const share = shares[i];
					const winner = this.seats[seat];
					if (winner !== null) winner.stack += share;
					winnings[seat] = (winnings[seat] ?? 0) + share;
					if (stacksOut[seat] !== null) stacksOut[seat] = (stacksOut[seat] as number) + share;
				}
			}
		}
		for (const [seat, player] of this.players()) {
			if (player.pendingAddon && player.pendingAddon > 0) {
				const amount = player.pendingAddon;
				player.pendingAddon = 0;
				player.stack += amount;
				if (stacksOut[seat] !== null) stacksOut[seat] = (stacksOut[seat] as number) + amount;
				this.emit('addon', { seat, amount, stack: player.stack });
			}
		}
		this.emit('hand_ended', {
			hand_no: this.handNo,
			uncalled:
				result.uncalled === null ? null : { seat: result.uncalled[0], amount: result.uncalled[1] },
			pots: result.pots.map((p) => ({
				amount: p.amount,
				eligible: [...p.eligible],
				winners: [...p.winners],
				shares: [...p.shares]
			})),
			showdown: result.showdown,
			shown: result.shown.flatMap((s) => {
				const hole = final.holeCards[s];
				return hole === null ? [] : [{ seat: s, cards: hole.map(cardStr) }];
			}),
			mucked: [...result.mucked],
			winnings,
			stacks: stacksOut
		});
		const seats: (HandSeat | null)[] = [];
		for (let seat = 0; seat < seatCount; seat++) {
			const player = final.dealtIn[seat] ? this.seats[seat] : null;
			seats.push(
				player === null ? null : { playerId: player.playerId, name: player.name, bot: player.bot }
			);
		}
		this.finished.push(
			this.deal === null
				? { handNo: this.handNo, state: final, seats }
				: { handNo: this.handNo, state: final, seats, salts: this.deal.salts }
		);
		if (this.tournament) this.eliminate(final);
		const orbit = final.dealtIn.filter(Boolean).length;
		for (const [seat, player] of this.players()) {
			if (!final.dealtIn[seat] || player.bot !== null) continue;
			const away = !player.connected || player.disconnectedThisHand || player.timedOutThisHand;
			if (player.actedThisHand || !away) {
				player.absentHands = 0;
			} else {
				player.absentHands += 1;
				if (player.absentHands >= orbit && !player.sittingOut) player.sitOutNext = true;
			}
		}
		for (const [seat, player] of this.players()) {
			if (player.leaving) {
				this.remove(seat);
				continue;
			}
			const hold = this.reservations.get(seat);
			if (hold !== undefined && hold.bot === player.playerId) {
				// The bot gives up the seat it was holding for a player (rule 2.4).
				this.remove(seat);
				hold.bot = null;
				hold.until = this.clock() + RESERVE_SECONDS;
				continue;
			}
			if (player.pendingRebuy) {
				const requested = player.pendingRebuy;
				let amount = requested;
				player.pendingRebuy = 0;
				try {
					this.checkBuyIn(amount, player.stack);
				} catch (error) {
					if (!(error instanceof TableError)) throw error;
					// Still within the maximum: add what fits, if that reaches the minimum.
					amount = Math.min(amount, this.config.maxBuyIn - player.stack);
					if (amount <= 0 || player.stack + amount < this.config.minBuyIn) amount = 0;
				}
				if (amount < requested) {
					this.departures.push({
						playerId: player.playerId,
						seat,
						chips: requested - amount,
						left: false,
						bot: player.bot !== null
					});
					if (!amount) this.emit('rebuy_dropped', { seat, amount: requested });
				}
				if (amount) {
					player.stack += amount;
					this.emit('rebought', { seat, amount, stack: player.stack });
				}
			}
			if (player.sitOutNext) {
				player.sitOutNext = false;
				player.sitOutNextBb = false;
				player.sittingOut = true;
				const away = player.absentHands >= orbit;
				player.absentHands = 0;
				this.emit('sat_out', { seat, reason: away ? 'away' : 'asked' });
			}
		}
		this.applySitOutNextBb();
	}

	/**
	 * At a tournament (P11.6): the players leaving go, then those out of chips, fewest
	 * chips at the start of the hand first (so they take the lower places), each with an
	 * `eliminated` event before the seat empties.
	 */
	private eliminate(final: HandState): void {
		for (const [seat, player] of this.players()) {
			if (player.leaving) {
				this.emit('eliminated', { seat, name: player.name, reason: 'left' });
				this.remove(seat);
			}
		}
		const busted = this.players()
			.filter(([seat, player]) => final.dealtIn[seat] && player.stack === 0)
			.sort(([a], [b]) => (final.startingStacks[a] ?? 0) - (final.startingStacks[b] ?? 0));
		const pots = final.result?.pots ?? [];
		for (const [seat, player] of busted) {
			// Identify the eliminator(s): winner(s) of the last pot this busted seat was eligible for.
			let decidingPot = pots.findLast((p) => p.eligible.includes(seat));
			if (!decidingPot && pots.length > 0) decidingPot = pots[0];
			const eliminators: string[] = [];
			if (decidingPot) {
				for (const wSeat of decidingPot.winners) {
					if (wSeat === seat) continue;
					const pid = this.seats[wSeat]?.playerId ?? this.handPlayers[wSeat];
					if (pid && !eliminators.includes(pid)) eliminators.push(pid);
				}
			}
			this.emit('eliminated', { seat, name: player.name, reason: 'busted' });
			this.remove(seat, eliminators);
		}
		for (const [seat, player] of this.players()) {
			if (this.moving.has(player.playerId)) this.moveOut(seat, player);
		}
	}

	// Events

	/** A note for the table's people with no change to its seats or hand (P11.6, P14.1). */
	note(
		kind: 'tournament_finished' | 'tournament_moved' | 'table_paused' | 'host_changed',
		data: EventData
	): void {
		this.emit(kind, data);
	}

	private emit(kind: string, data: EventData): void {
		this.seq += 1;
		this.events.push({ seq: this.seq, kind, data });
	}

	drainEvents(): TableEvent[] {
		const events = this.events;
		this.events = [];
		return events;
	}

	drainFinished(): Finished[] {
		const finished = this.finished;
		this.finished = [];
		return finished;
	}

	drainReveals(): HandReveal[] {
		const reveals = this.handReveals;
		this.handReveals = [];
		return reveals;
	}

	drainRabbitHunts(): HandRabbitHunt[] {
		const hunts = this.handRabbitHunts;
		this.handRabbitHunts = [];
		return hunts;
	}

	drainDepartures(): Departure[] {
		const departures = this.departures;
		this.departures = [];
		return departures;
	}
}
