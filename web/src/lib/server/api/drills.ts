/**
 * Multi-format practice setups, 10 strategy drill packs, and persistent spaced-repetition
 * drill mastery tracking (P15.3).
 *
 * Every setup hand constructs a genuine 52-card deck via `rng` (`cryptoDealer` in production,
 * D-8) and replays through `startHand` + `apply`, fixing ONLY the viewer's hole cards and
 * visible board while dealing all opponents' hole cards and undealt board cards afresh (D-2).
 */
import { and, eq } from 'drizzle-orm';
import { DECK_SIZE } from '../../engine/cards.ts';
import type * as p from '../../protocol-v2.ts';
import { chenScore } from '../bots/policies.ts';
import type { Database } from '../db/index.ts';
import { drillProgress } from '../db/schema.ts';
import { historyFromDict } from '../engine/history.ts';
import { shuffle, type Random } from '../engine/random.ts';
import { dealOrder } from '../engine/seating.ts';
import {
	Action,
	apply,
	handConfig,
	isOver,
	startHand,
	type HandConfig,
	type HandState,
	type HoleCards
} from '../engine/state.ts';
import { epochOf } from './time.ts';

/** Supported practice table sizes (P15.3). */
export const PRACTICE_SEAT_COUNTS = [2, 6, 9] as const;
export type PracticeSeatCount = (typeof PRACTICE_SEAT_COUNTS)[number];

/** Supported practice stack depths in big blinds (P15.3). */
export const PRACTICE_STACK_BBS = [20, 40, 100, 200] as const;
export type PracticeStackBb = (typeof PRACTICE_STACK_BBS)[number];

/** All 10 strategy drill identifiers: original 4 (P10.6) + 6 new packs (P15.3). */
export const ALL_DRILL_IDS = [
	'preflop_open',
	'facing_3bet',
	'short_stack',
	'river_bluff_catch',
	'cbet_ip',
	'facing_cbet',
	'bb_defense',
	'turn_barrel',
	'squeeze_spot',
	'icm_short_stack'
] as const;

export type DrillId = (typeof ALL_DRILL_IDS)[number];

export function isDrillId(value: unknown): value is DrillId {
	return typeof value === 'string' && (ALL_DRILL_IDS as readonly string[]).includes(value);
}

export interface DrillPackInfo {
	readonly id: DrillId;
	readonly title: string;
	readonly summary: string;
	readonly focus: string;
	readonly default_seats: PracticeSeatCount;
	readonly supported_seats: readonly PracticeSeatCount[];
	readonly default_stack_bb: number;
}

export const DRILL_CATALOG: readonly DrillPackInfo[] = [
	{
		id: 'preflop_open',
		title: 'Preflop opening',
		summary: 'Choose open-raises, limps and folds with clean sizing across positions.',
		focus: 'Position, hand selection and +1 BB per limper sizing.',
		default_seats: 2,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'facing_3bet',
		title: 'Facing a 3-bet',
		summary: 'Defend, 4-bet or fold after your open raise gets re-raised preflop.',
		focus: 'Position, suited playability and defending without over-folding.',
		default_seats: 2,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'short_stack',
		title: 'Short-stack push/fold',
		summary:
			'Play 15 BB effective stacks where shove-or-fold math dominates (backed by RiverMind’s <=25 BB ante-aware ICM solver in live tournaments).',
		focus: 'All-in equity, pot odds and folding equity at shallow depth.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 15
	},
	{
		id: 'river_bluff_catch',
		title: 'River bluff-catching',
		summary: 'Face a meaningful river bet on a completed 5-card board.',
		focus: 'Pot odds, blockers and defending enough bluff-catchers.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'cbet_ip',
		title: 'Flop C-bet in position',
		summary: 'You raised preflop in position and the Big Blind checked the flop to you.',
		focus: 'Board texture, range advantage, value vs semi-bluff sizing and check-backs.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'facing_cbet',
		title: 'Facing a flop C-bet',
		summary: 'You defended the Big Blind and now face a continuation bet on the flop.',
		focus: 'Minimum defense frequency, floating in/out of position and check-raising draws.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'bb_defense',
		title: 'Big Blind defense',
		summary: 'Face a late-position open raise from the Big Blind with discounted pot odds.',
		focus: 'Defending wide enough vs steals with calls and polarized 3-bets.',
		default_seats: 6,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'turn_barrel',
		title: 'Turn second barrel',
		summary: 'Your flop continuation bet was called and your opponent checks the turn.',
		focus: 'Selecting strong value and equity-driven turn barrels vs checking back.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'squeeze_spot',
		title: 'Preflop squeeze spot',
		summary: 'An early open and a cold-call create dead money before action reaches you.',
		focus: '3-bet squeeze sizing with strong value hands and blocker semi-bluffs.',
		default_seats: 6,
		supported_seats: [6, 9],
		default_stack_bb: 100
	},
	{
		id: 'icm_short_stack',
		title: 'ICM short-stack pressure',
		summary:
			'12 BB stacks with antes in a tournament bubble spot, matching RiverMind’s live Malmuth-Harville ICM & <=25 BB tournament solver.',
		focus: 'Ante-adjusted push/fold thresholds and tighter calling ranges under ICM.',
		default_seats: 6,
		supported_seats: [2, 6, 9],
		default_stack_bb: 12
	}
];

export const DRILL_BY_ID: Readonly<Record<DrillId, DrillPackInfo>> = Object.fromEntries(
	DRILL_CATALOG.map((pack) => [pack.id, pack])
) as Record<DrillId, DrillPackInfo>;

/** Setup metadata compatible with `p.PracticeSetup` while supporting all 10 drill IDs. */
export interface ExtendedPracticeSetup {
	kind: 'replay' | 'drill';
	label: string;
	source_hand_id?: string;
	source_action_index?: number;
	drill?: DrillId;
}

/** Everything a practice `Table` needs to deal a 2..9 seat set-up hand at seat 0's turn. */
export interface MultiSetupHandSpec {
	readonly config: HandConfig;
	/** Starting stacks indexed by practice table seats (seat 0 = guest, seats 1..k-1 = bots). */
	readonly startingStacks: readonly number[];
	/** Button seat on the practice table (`0..k-1`). */
	readonly button: number;
	/** Complete 52-card deck with guest hole + visible board fixed and all other cards fresh. */
	readonly deck: readonly number[];
	/** Actions to replay from `startHand` up to the guest's decision point. */
	readonly actions: readonly Action[];
	/** Metadata shown in `TableView.setup`. */
	readonly setup: p.PracticeSetup;
}

/**
 * Construct a valid 52-card deck for an `n`-seat hand (`seats = 0..n-1`) where seat 0 holds
 * `guestHole`, the first `visibleBoard.length` board slots hold `visibleBoard`, and every
 * other card (all opponents' hole cards, burns and undealt board cards) is shuffled afresh.
 */
export function buildFreshMultiSeatDeck(
	seatCount: number,
	button: number,
	guestHole: HoleCards,
	visibleBoard: readonly number[],
	rng: Random
): number[] {
	const known = new Set<number>([guestHole[0], guestHole[1], ...visibleBoard]);
	const rest: number[] = [];
	for (let c = 0; c < DECK_SIZE; c++) if (!known.has(c)) rest.push(c);
	const fresh = shuffle(rest, rng);

	const allSeats = new Set<number>(Array.from({ length: seatCount }, (_, s) => s));
	const order = dealOrder(button, allSeats, seatCount);
	const guestIdx = order.indexOf(0);
	const fixed = new Map<number, number>();
	fixed.set(guestIdx, guestHole[0]);
	fixed.set(seatCount + guestIdx, guestHole[1]);
	// Engine board positions for n dealt players (`state.ts` dealThrough):
	// flop = 2n+1, 2n+2, 2n+3; turn = 2n+5; river = 2n+7.
	const boardSlots = [
		2 * seatCount + 1,
		2 * seatCount + 2,
		2 * seatCount + 3,
		2 * seatCount + 5,
		2 * seatCount + 7
	];
	for (let i = 0; i < visibleBoard.length; i++) {
		fixed.set(boardSlots[i], visibleBoard[i]);
	}

	const deck = new Array<number>(DECK_SIZE);
	let cursor = 0;
	for (let pos = 0; pos < DECK_SIZE; pos++) {
		const locked = fixed.get(pos);
		deck[pos] = locked !== undefined ? locked : fresh[cursor++];
	}
	return deck;
}

/** Replay a `MultiSetupHandSpec` to verify and produce the exact `HandState` at seat 0's turn. */
export function materializeMultiSetupHand(spec: MultiSetupHandSpec): HandState {
	let state = startHand(spec.config, [...spec.startingStacks], spec.button, { deck: spec.deck });
	for (const act of spec.actions) state = apply(state, act);
	if (isOver(state) || state.toAct !== 0) {
		throw new Error('setup hand did not stop at the guest’s decision');
	}
	return state;
}

/**
 * Build a "Play it again from here" set-up hand from any finished 2..9-seat hand record
 * at `actionIndex` (which must be `viewerSeat`'s decision).
 *
 * Rotates dealt seats clockwise so the guest sits at seat 0 and bots take seats `1..k-1`,
 * preserving button geometry, stacks, blinds, antes, visible board, and prior actions while
 * shuffling ALL opponents' hole cards and undealt board cards completely afresh from `rng`.
 */
export function buildMultiReplaySetup(
	handId: string,
	record: Record<string, unknown>,
	viewerSeat: number,
	actionIndex: number,
	rng: Random
): MultiSetupHandSpec {
	const history = historyFromDict(record);
	let current = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	const dealtSeats = current.dealtIn.flatMap((flag, s) => (flag ? [s] : []));
	if (dealtSeats.length < 2 || dealtSeats.length > 9 || !dealtSeats.includes(viewerSeat)) {
		throw new RangeError(
			'Replaying a decision in practice requires a 2 to 9 seat hand you played.'
		);
	}
	if (actionIndex < 0 || actionIndex >= history.actions.length) {
		throw new RangeError('That decision does not exist in this hand.');
	}
	for (let i = 0; i < actionIndex; i++) {
		current = apply(current, history.actions[i]);
		if (isOver(current)) throw new RangeError('That hand had already ended.');
	}
	if (current.toAct !== viewerSeat) {
		throw new RangeError('You can only replay from one of your own decisions.');
	}

	// Rotate dealtSeats clockwise so viewerSeat maps to practice seat 0.
	const viewerPos = dealtSeats.indexOf(viewerSeat);
	const rotated = [...dealtSeats.slice(viewerPos), ...dealtSeats.slice(0, viewerPos)];
	const button = rotated.indexOf(history.button);
	if (button < 0) {
		throw new RangeError('Could not map the hand button for practice replay.');
	}
	const startingStacks = rotated.map((origSeat) => history.startingStacks[origSeat]!);
	const guestHole = current.holeCards[viewerSeat]!;
	const visibleBoard = [...current.board];
	const deck = buildFreshMultiSeatDeck(rotated.length, button, guestHole, visibleBoard, rng);

	const spec: MultiSetupHandSpec = {
		config: history.config,
		startingStacks,
		button,
		deck,
		actions: history.actions.slice(0, actionIndex),
		setup: {
			kind: 'replay',
			label: 'Set-up hand',
			source_hand_id: handId,
			source_action_index: actionIndex
		}
	};
	materializeMultiSetupHand(spec);
	return spec;
}

// ---- Focused strategy drill builders (4 legacy + 6 new P15.3 packs) ----

const DRILL_SMALL = 50;
const DRILL_BIG = 100;
const DRILL_BLINDS = handConfig(DRILL_SMALL, DRILL_BIG, 0);
const ICM_BLINDS = handConfig(DRILL_SMALL, DRILL_BIG, 15);

function deckForMultiGuest(
	seatCount: number,
	button: number,
	rng: Random,
	predicate: (hole: HoleCards) => boolean
): number[] {
	const allSeats = new Set<number>(Array.from({ length: seatCount }, (_, s) => s));
	const order = dealOrder(button, allSeats, seatCount);
	const guestIdx = order.indexOf(0);
	const cards = Array.from({ length: DECK_SIZE }, (_, c) => c);
	for (let tries = 0; tries < 50; tries++) {
		const deck = shuffle(cards, rng);
		const hole: HoleCards = [deck[guestIdx], deck[seatCount + guestIdx]];
		if (predicate(hole)) return deck;
	}
	return shuffle(cards, rng);
}

function uniformStacks(seatCount: number, stack: number): number[] {
	return Array.from({ length: seatCount }, () => stack);
}

/**
 * Resolve the requested seat count for a drill: uses `requestedSeats` if valid for that
 * drill, otherwise falls back to the drill's `default_seats`.
 */
export function resolveDrillSeats(
	drill: DrillId,
	requestedSeats?: number | null
): PracticeSeatCount {
	const info = DRILL_BY_ID[drill];
	if (
		requestedSeats !== null &&
		requestedSeats !== undefined &&
		(info.supported_seats as readonly number[]).includes(requestedSeats)
	) {
		return requestedSeats as PracticeSeatCount;
	}
	return info.default_seats;
}

/**
 * Generate a fresh playable drill hand for any of the 10 drills (P10.6 + P15.3).
 * Every deal uses `rng` (`cryptoDealer` in production) and lands strictly on seat 0's turn.
 */
export function buildMultiDrillSetup(
	drill: DrillId,
	rng: Random,
	options: { seats?: number | null; stackBb?: number | null } = {}
): MultiSetupHandSpec {
	const info = DRILL_BY_ID[drill];
	const seats = resolveDrillSeats(drill, options.seats);
	const stackBb =
		options.stackBb && options.stackBb >= 10 && options.stackBb <= 200
			? options.stackBb
			: info.default_stack_bb;
	const stack = stackBb * DRILL_BIG;
	const setup = {
		kind: 'drill',
		label: info.title,
		drill
	} as unknown as p.PracticeSetup;

	let spec: MultiSetupHandSpec;

	if (drill === 'preflop_open') {
		if (seats === 2) {
			const facingLimp = rng.below(2) === 1;
			const button = facingLimp ? 1 : 0;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: [stack, stack],
				button,
				deck: deckForMultiGuest(2, button, rng, () => true),
				actions: facingLimp ? [Action.call()] : [],
				setup
			};
		} else {
			// Seat 0 is Cutoff or Button in a 6-max or 9-max table, folded to hero.
			const isButton = rng.below(2) === 0;
			const button = isButton ? 0 : 1; // if button=1, seat 0 is Cutoff (one seat right of button)
			// Preflop first-to-act is left of BB (seat (button + 3) % seats); everyone before seat 0 folds.
			const foldsBefore = isButton ? seats - 3 : seats - 4;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: uniformStacks(seats, stack),
				button,
				deck: deckForMultiGuest(seats, button, rng, () => true),
				actions: Array.from({ length: foldsBefore }, () => Action.fold()),
				setup
			};
		}
	} else if (drill === 'facing_3bet') {
		if (seats === 2) {
			const button = 0;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: [stack, stack],
				button,
				deck: deckForMultiGuest(2, button, rng, (hole) => chenScore(hole) >= 6),
				actions: [Action.raiseTo(250), Action.raiseTo(900)],
				setup
			};
		} else {
			// 6-max/9-max: Seat 0 is Button, folds to Button, Button opens 2.5x, SB folds, BB 3-bets to 950.
			const button = 0;
			const foldsBefore = seats - 3;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: uniformStacks(seats, stack),
				button,
				deck: deckForMultiGuest(seats, button, rng, (hole) => chenScore(hole) >= 6),
				actions: [
					...Array.from({ length: foldsBefore }, () => Action.fold()),
					Action.raiseTo(250), // Hero (BTN) opens
					Action.fold(), // SB folds
					Action.raiseTo(950) // BB 3-bets -> Hero's turn
				],
				setup
			};
		}
	} else if (drill === 'short_stack') {
		const shortChips = 15 * DRILL_BIG;
		if (seats === 2) {
			const facingShove = rng.below(2) === 1;
			const button = facingShove ? 1 : 0;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: [shortChips, shortChips],
				button,
				deck: deckForMultiGuest(2, button, rng, () => true),
				actions: facingShove ? [Action.raiseTo(shortChips)] : [],
				setup
			};
		} else {
			// 6-max 15 BB: Seat 0 on Button facing folded action to shove/raise/fold.
			const button = 0;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: uniformStacks(seats, shortChips),
				button,
				deck: deckForMultiGuest(seats, button, rng, () => true),
				actions: Array.from({ length: seats - 3 }, () => Action.fold()),
				setup
			};
		}
	} else if (drill === 'river_bluff_catch') {
		const betSize = rng.below(2) === 0 ? 350 : 500;
		if (seats === 2) {
			const button = 1;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: [stack, stack],
				button,
				deck: deckForMultiGuest(2, button, rng, (hole) => chenScore(hole) >= 6),
				actions: [
					Action.raiseTo(250),
					Action.call(),
					Action.check(),
					Action.check(),
					Action.check(),
					Action.check(),
					Action.check(),
					Action.bet(betSize)
				],
				setup
			};
		} else {
			// 6-max: Seat 0 is BB (button = seats - 2); folds to BTN, BTN opens 2.5x, SB folds, BB calls,
			// flop check-check, turn check-check, river BB checks and BTN bets.
			const button = seats - 2;
			spec = {
				config: DRILL_BLINDS,
				startingStacks: uniformStacks(seats, stack),
				button,
				deck: deckForMultiGuest(seats, button, rng, (hole) => chenScore(hole) >= 6),
				actions: [
					...Array.from({ length: seats - 3 }, () => Action.fold()),
					Action.raiseTo(250), // BTN opens
					Action.fold(), // SB folds
					Action.call(), // Hero (BB) defends
					Action.check(),
					Action.check(),
					Action.check(),
					Action.check(),
					Action.check(),
					Action.bet(betSize)
				],
				setup
			};
		}
	} else if (drill === 'cbet_ip') {
		// Hero is BTN (IP), opens 2.5x, BB calls, BB checks flop -> Hero's turn to C-bet or check back.
		const button = 0;
		const preflop =
			seats === 2
				? [Action.raiseTo(250), Action.call()]
				: [
						...Array.from({ length: seats - 3 }, () => Action.fold()),
						Action.raiseTo(250), // Hero (BTN) opens
						Action.fold(), // SB folds
						Action.call() // BB calls
					];
		spec = {
			config: DRILL_BLINDS,
			startingStacks: uniformStacks(seats, stack),
			button,
			deck: deckForMultiGuest(seats, button, rng, (hole) => chenScore(hole) >= 5),
			actions: [...preflop, Action.check()], // BB checks flop -> Hero's turn IP
			setup
		};
	} else if (drill === 'facing_cbet') {
		// Hero is BB (OOP), defends vs BTN 2.5x open, checks flop, BTN fires a 33% or 66% pot C-bet -> Hero's turn.
		const cbetSize = rng.below(2) === 0 ? 175 : 350;
		const button = seats === 2 ? 1 : seats - 2;
		const preflop =
			seats === 2
				? [Action.raiseTo(250), Action.call()]
				: [
						...Array.from({ length: seats - 3 }, () => Action.fold()),
						Action.raiseTo(250), // BTN opens
						Action.fold(), // SB folds
						Action.call() // Hero (BB) defends
					];
		spec = {
			config: DRILL_BLINDS,
			startingStacks: uniformStacks(seats, stack),
			button,
			deck: deckForMultiGuest(seats, button, rng, (hole) => chenScore(hole) >= 5),
			actions: [...preflop, Action.check(), Action.bet(cbetSize)],
			setup
		};
	} else if (drill === 'bb_defense') {
		// Hero is BB facing a late-position open raise (2.2x or 2.5x).
		const openTo = rng.below(2) === 0 ? 220 : 250;
		const button = seats === 2 ? 1 : seats - 2;
		const actions =
			seats === 2
				? [Action.raiseTo(openTo)]
				: [
						...Array.from({ length: seats - 3 }, () => Action.fold()),
						Action.raiseTo(openTo), // BTN opens
						Action.fold() // SB folds -> Hero (BB) to act
					];
		spec = {
			config: DRILL_BLINDS,
			startingStacks: uniformStacks(seats, stack),
			button,
			deck: deckForMultiGuest(seats, button, rng, () => true),
			actions,
			setup
		};
	} else if (drill === 'turn_barrel') {
		// Hero (BTN) opens 2.5x, BB calls, BB checks flop, Hero c-bets 200 (40% pot), BB calls, BB checks turn -> Hero's turn.
		const button = 0;
		const preflop =
			seats === 2
				? [Action.raiseTo(250), Action.call()]
				: [
						...Array.from({ length: seats - 3 }, () => Action.fold()),
						Action.raiseTo(250),
						Action.fold(),
						Action.call()
					];
		spec = {
			config: DRILL_BLINDS,
			startingStacks: uniformStacks(seats, stack),
			button,
			deck: deckForMultiGuest(seats, button, rng, (hole) => chenScore(hole) >= 5),
			actions: [
				...preflop,
				Action.check(), // BB checks flop
				Action.bet(200), // Hero C-bets flop
				Action.call(), // BB calls flop
				Action.check() // BB checks turn -> Hero's turn on 4-card board
			],
			setup
		};
	} else if (drill === 'squeeze_spot') {
		// 6-max or 9-max: Hero is BB (button = seats - 2). CO opens 2.5x, BTN cold-calls, SB folds -> Hero in BB to squeeze!
		const effSeats = seats < 6 ? 6 : seats;
		const button = effSeats - 2;
		const foldsBeforeCo = effSeats - 4;
		spec = {
			config: DRILL_BLINDS,
			startingStacks: uniformStacks(effSeats, stack),
			button,
			deck: deckForMultiGuest(effSeats, button, rng, (hole) => chenScore(hole) >= 6),
			actions: [
				...Array.from({ length: foldsBeforeCo }, () => Action.fold()),
				Action.raiseTo(250), // CO opens
				Action.call(), // BTN cold-calls
				Action.fold() // SB folds -> Hero (BB) faces open + call
			],
			setup
		};
	} else {
		// icm_short_stack: 12 BB with 15-chip ante pressure.
		// At 6/9 seats: Hero is BTN facing folds (or BB facing BTN shove) with uneven bubble-like stacks.
		const shortChips = 12 * DRILL_BIG;
		const ante = ICM_BLINDS.ante;
		if (seats === 2) {
			const facingShove = rng.below(2) === 1;
			const button = facingShove ? 1 : 0;
			spec = {
				config: ICM_BLINDS,
				startingStacks: [shortChips, 24 * DRILL_BIG],
				button,
				deck: deckForMultiGuest(2, button, rng, () => true),
				actions: facingShove ? [Action.raiseTo(shortChips - ante)] : [],
				setup
			};
		} else {
			const facingShove = rng.below(2) === 1;
			if (!facingShove) {
				// Hero on Button with 12 BB, big stack in BB (28 BB), medium stack in SB (18 BB).
				const button = 0;
				const stacks = uniformStacks(seats, 20 * DRILL_BIG);
				stacks[0] = shortChips;
				stacks[1] = 18 * DRILL_BIG;
				stacks[2] = 28 * DRILL_BIG;
				spec = {
					config: ICM_BLINDS,
					startingStacks: stacks,
					button,
					deck: deckForMultiGuest(seats, button, rng, () => true),
					actions: Array.from({ length: seats - 3 }, () => Action.fold()),
					setup
				};
			} else {
				// Hero in BB with 12 BB facing a 20 BB Button shove on the bubble.
				const button = seats - 2;
				const stacks = uniformStacks(seats, 20 * DRILL_BIG);
				stacks[0] = shortChips;
				spec = {
					config: ICM_BLINDS,
					startingStacks: stacks,
					button,
					deck: deckForMultiGuest(seats, button, rng, () => true),
					actions: [
						...Array.from({ length: seats - 3 }, () => Action.fold()),
						Action.raiseTo(stacks[button] - ante), // BTN shoves (street bet max = stack - ante)
						Action.fold() // SB folds -> Hero (BB) to decide
					],
					setup
				};
			}
		}
	}

	materializeMultiSetupHand(spec);
	return spec;
}

// ---- Persistent drill mastery & spaced repetition (P15.3) ----

export type DrillAttemptRating = 'solid' | 'mixed' | 'unusual';

export interface DrillProgressRecord {
	drill_id: DrillId;
	attempts: number;
	solid_count: number;
	mixed_count: number;
	unusual_count: number;
	streak: number;
	best_streak: number;
	mastery_score: number;
	ease_factor: number;
	interval_days: number;
	next_review_at: number | null;
	last_practiced_at: number | null;
	due: boolean;
}

export interface DrillProgressResponse {
	drills: (DrillPackInfo & { progress: DrillProgressRecord })[];
	summary: {
		total_attempts: number;
		mastered_count: number;
		due_count: number;
		average_mastery: number;
	};
}

export interface DrillProgressStore {
	list(playerId: string, now: number): Promise<Map<DrillId, DrillProgressRecord>>;
	record(
		playerId: string,
		drillId: DrillId,
		rating: DrillAttemptRating,
		evLossBb: number | null,
		now: number
	): Promise<DrillProgressRecord>;
	erase(playerId: string): Promise<void>;
}

const DAY_SECONDS = 86_400;

function round1(n: number): number {
	return Math.round(n * 10) / 10;
}

function round2(n: number): number {
	return Math.round(n * 100) / 100;
}

export function emptyDrillProgress(drillId: DrillId): DrillProgressRecord {
	return {
		drill_id: drillId,
		attempts: 0,
		solid_count: 0,
		mixed_count: 0,
		unusual_count: 0,
		streak: 0,
		best_streak: 0,
		mastery_score: 0,
		ease_factor: 2.5,
		interval_days: 0,
		next_review_at: null,
		last_practiced_at: null,
		due: true
	};
}

/** Pure SM-2 spaced-repetition update for one drill attempt. */
export function applyDrillAttempt(
	prev: DrillProgressRecord,
	rating: DrillAttemptRating,
	evLossBb: number | null,
	now: number
): DrillProgressRecord {
	const attempts = prev.attempts + 1;
	const solidCount = prev.solid_count + (rating === 'solid' ? 1 : 0);
	const mixedCount = prev.mixed_count + (rating === 'mixed' ? 1 : 0);
	const unusualCount = prev.unusual_count + (rating === 'unusual' ? 1 : 0);

	const streak = rating === 'solid' ? prev.streak + 1 : rating === 'mixed' ? prev.streak : 0;
	const bestStreak = Math.max(prev.best_streak, streak);

	// SM-2 quality score 1..5
	let q = rating === 'solid' ? 5 : rating === 'mixed' ? 3 : 1;
	if (rating === 'solid' && evLossBb !== null && evLossBb > 0.3) q = 4;

	const easeFactor = round2(
		Math.max(1.3, prev.ease_factor + (0.1 - (5 - q) * (0.08 + (5 - q) * 0.02)))
	);

	let intervalDays: number;
	if (q < 3) {
		intervalDays = 0.5;
	} else if (prev.interval_days === 0) {
		intervalDays = 1;
	} else if (prev.interval_days <= 1) {
		intervalDays = 3;
	} else {
		intervalDays = round2(Math.min(30, prev.interval_days * easeFactor));
	}

	const accuracy = (solidCount + 0.5 * mixedCount) / attempts;
	const confidence = Math.min(1, attempts / 8);
	const streakBonus = Math.min(10, streak * 2);
	const masteryScore = round1(Math.max(0, Math.min(100, accuracy * confidence * 90 + streakBonus)));
	const nextReviewAt = Math.round(now + intervalDays * DAY_SECONDS);

	return {
		drill_id: prev.drill_id,
		attempts,
		solid_count: solidCount,
		mixed_count: mixedCount,
		unusual_count: unusualCount,
		streak,
		best_streak: bestStreak,
		mastery_score: masteryScore,
		ease_factor: easeFactor,
		interval_days: intervalDays,
		next_review_at: nextReviewAt,
		last_practiced_at: now,
		due: false
	};
}

/** Combine the 10-drill catalog with a player's persisted mastery records. */
export function buildDrillProgressResponse(
	records: ReadonlyMap<DrillId, DrillProgressRecord>,
	now: number
): DrillProgressResponse {
	let totalAttempts = 0;
	let masteredCount = 0;
	let dueCount = 0;
	let masterySum = 0;

	const drills = DRILL_CATALOG.map((pack) => {
		const stored = records.get(pack.id);
		const progress: DrillProgressRecord = stored
			? {
					...stored,
					due: stored.next_review_at === null || stored.next_review_at <= now
				}
			: emptyDrillProgress(pack.id);
		totalAttempts += progress.attempts;
		if (progress.mastery_score >= 80 && progress.attempts >= 5) masteredCount += 1;
		if (progress.due) dueCount += 1;
		masterySum += progress.mastery_score;
		return { ...pack, progress };
	});

	return {
		drills,
		summary: {
			total_attempts: totalAttempts,
			mastered_count: masteredCount,
			due_count: dueCount,
			average_mastery: round1(masterySum / DRILL_CATALOG.length)
		}
	};
}

export class MemoryDrillProgress implements DrillProgressStore {
	private readonly byPlayer = new Map<string, Map<DrillId, DrillProgressRecord>>();

	async list(playerId: string, now: number): Promise<Map<DrillId, DrillProgressRecord>> {
		const mine = this.byPlayer.get(playerId);
		const out = new Map<DrillId, DrillProgressRecord>();
		if (!mine) return out;
		for (const [id, rec] of mine) {
			out.set(id, {
				...rec,
				due: rec.next_review_at === null || rec.next_review_at <= now
			});
		}
		return out;
	}

	async record(
		playerId: string,
		drillId: DrillId,
		rating: DrillAttemptRating,
		evLossBb: number | null,
		now: number
	): Promise<DrillProgressRecord> {
		let mine = this.byPlayer.get(playerId);
		if (!mine) this.byPlayer.set(playerId, (mine = new Map()));
		const prev = mine.get(drillId) ?? emptyDrillProgress(drillId);
		const next = applyDrillAttempt(prev, rating, evLossBb, now);
		mine.set(drillId, next);
		return { ...next };
	}

	async erase(playerId: string): Promise<void> {
		this.byPlayer.delete(playerId);
	}
}

export class DatabaseDrillProgress implements DrillProgressStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async list(playerId: string, now: number): Promise<Map<DrillId, DrillProgressRecord>> {
		const rows = await this.db
			.select({
				drillId: drillProgress.drillId,
				attempts: drillProgress.attempts,
				solidCount: drillProgress.solidCount,
				mixedCount: drillProgress.mixedCount,
				unusualCount: drillProgress.unusualCount,
				streak: drillProgress.streak,
				bestStreak: drillProgress.bestStreak,
				masteryScore: drillProgress.masteryScore,
				easeFactor: drillProgress.easeFactor,
				intervalDays: drillProgress.intervalDays,
				nextReviewAt: epochOf(drillProgress.nextReviewAt),
				lastPracticedAt: epochOf(drillProgress.lastPracticedAt)
			})
			.from(drillProgress)
			.where(eq(drillProgress.playerId, playerId));

		const out = new Map<DrillId, DrillProgressRecord>();
		for (const row of rows) {
			if (!isDrillId(row.drillId)) continue;
			const nextReviewAt = row.nextReviewAt ?? null;
			out.set(row.drillId, {
				drill_id: row.drillId,
				attempts: row.attempts,
				solid_count: row.solidCount,
				mixed_count: row.mixedCount,
				unusual_count: row.unusualCount,
				streak: row.streak,
				best_streak: row.bestStreak,
				mastery_score: row.masteryScore,
				ease_factor: row.easeFactor,
				interval_days: row.intervalDays,
				next_review_at: nextReviewAt,
				last_practiced_at: row.lastPracticedAt ?? null,
				due: nextReviewAt === null || nextReviewAt <= now
			});
		}
		return out;
	}

	async record(
		playerId: string,
		drillId: DrillId,
		rating: DrillAttemptRating,
		evLossBb: number | null,
		now: number
	): Promise<DrillProgressRecord> {
		const [existing] = await this.db
			.select({
				attempts: drillProgress.attempts,
				solidCount: drillProgress.solidCount,
				mixedCount: drillProgress.mixedCount,
				unusualCount: drillProgress.unusualCount,
				streak: drillProgress.streak,
				bestStreak: drillProgress.bestStreak,
				masteryScore: drillProgress.masteryScore,
				easeFactor: drillProgress.easeFactor,
				intervalDays: drillProgress.intervalDays,
				nextReviewAt: epochOf(drillProgress.nextReviewAt),
				lastPracticedAt: epochOf(drillProgress.lastPracticedAt)
			})
			.from(drillProgress)
			.where(and(eq(drillProgress.playerId, playerId), eq(drillProgress.drillId, drillId)));

		const prev: DrillProgressRecord = existing
			? {
					drill_id: drillId,
					attempts: existing.attempts,
					solid_count: existing.solidCount,
					mixed_count: existing.mixedCount,
					unusual_count: existing.unusualCount,
					streak: existing.streak,
					best_streak: existing.bestStreak,
					mastery_score: existing.masteryScore,
					ease_factor: existing.easeFactor,
					interval_days: existing.intervalDays,
					next_review_at: existing.nextReviewAt ?? null,
					last_practiced_at: existing.lastPracticedAt ?? null,
					due: false
				}
			: emptyDrillProgress(drillId);

		const next = applyDrillAttempt(prev, rating, evLossBb, now);
		const lastPracticedAt = new Date(now * 1000);
		const nextReviewAt = next.next_review_at !== null ? new Date(next.next_review_at * 1000) : null;

		await this.db
			.insert(drillProgress)
			.values({
				playerId,
				drillId,
				attempts: next.attempts,
				solidCount: next.solid_count,
				mixedCount: next.mixed_count,
				unusualCount: next.unusual_count,
				streak: next.streak,
				bestStreak: next.best_streak,
				masteryScore: next.mastery_score,
				easeFactor: next.ease_factor,
				intervalDays: next.interval_days,
				nextReviewAt,
				lastPracticedAt
			})
			.onConflictDoUpdate({
				target: [drillProgress.playerId, drillProgress.drillId],
				set: {
					attempts: next.attempts,
					solidCount: next.solid_count,
					mixedCount: next.mixed_count,
					unusualCount: next.unusual_count,
					streak: next.streak,
					bestStreak: next.best_streak,
					masteryScore: next.mastery_score,
					easeFactor: next.ease_factor,
					intervalDays: next.interval_days,
					nextReviewAt,
					lastPracticedAt
				}
			});

		return next;
	}

	async erase(playerId: string): Promise<void> {
		await this.db.delete(drillProgress).where(eq(drillProgress.playerId, playerId));
	}
}
