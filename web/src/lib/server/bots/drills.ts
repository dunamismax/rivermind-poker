// Set-up practice hands and focused basic-strategy drills (P8.6, P10.6).
//
// Both construct a genuine `HandState` by building a fresh 52-card deck through
// the caller's `Random` (`cryptoDealer` in production, D-8) and replaying the
// setup actions through `startHand` + `apply`. That guarantees:
// - Every engine invariant (pots, minRaise, streetBets, legalActions, snapshots)
//   holds automatically.
// - In "Play it again from here", ONLY the viewer's hole cards and the board
//   dealt so far are preserved; the bot's hole cards and all undealt board cards
//   are dealt afresh from cryptographic randomness, NEVER leaking the original
//   opponent's hidden cards.

import { DECK_SIZE } from '../../engine/cards.ts';
import { DRILL_BY_KIND } from '../../nl/coach.ts';
import type * as p from '../../protocol-v2.ts';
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
import { chenScore } from './policies.ts';

/** Everything a practice `Table` needs to deal a set-up hand at a decision point. */
export interface SetupHandSpec {
	readonly config: HandConfig;
	/** Starting stacks indexed by practice table seats: seat 0 = guest, seat 1 = bot. */
	readonly startingStacks: readonly [number, number];
	/** Button seat on the practice table (0 = guest, 1 = bot). */
	readonly button: number;
	/** Complete 52-card deck with guest hole + visible board fixed and all other cards fresh. */
	readonly deck: readonly number[];
	/** Actions to replay from `startHand` up to the guest's decision point. */
	readonly actions: readonly Action[];
	/** Metadata shown in `TableView.setup`. */
	readonly setup: p.PracticeSetup;
}

/**
 * Construct a valid 52-card deck for a heads-up hand (`seats = [0, 1]`) where
 * seat 0 holds `guestHole`, the first `visibleBoard.length` board places hold
 * `visibleBoard`, and every other card (including seat 1's hole cards, burns and
 * remaining board cards) is dealt uniformly at random from `rng`.
 */
export function buildFreshHeadsUpDeck(
	button: number,
	guestHole: HoleCards,
	visibleBoard: readonly number[],
	rng: Random
): number[] {
	const known = new Set<number>([guestHole[0], guestHole[1], ...visibleBoard]);
	const rest: number[] = [];
	for (let c = 0; c < DECK_SIZE; c++) if (!known.has(c)) rest.push(c);
	const fresh = shuffle(rest, rng);

	const order = dealOrder(button, new Set([0, 1]), 2);
	const guestIdx = order.indexOf(0);
	const fixed = new Map<number, number>();
	fixed.set(guestIdx, guestHole[0]);
	fixed.set(2 + guestIdx, guestHole[1]);
	// Engine board positions for n = 2: flop = 5,6,7; turn = 9; river = 11 (state.ts dealThrough).
	const boardSlots = [5, 6, 7, 9, 11];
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

/** Replay a `SetupHandSpec` to verify and produce the exact `HandState` at the decision point. */
export function materializeSetupHand(spec: SetupHandSpec): HandState {
	let state = startHand(spec.config, [...spec.startingStacks], spec.button, { deck: spec.deck });
	for (const act of spec.actions) state = apply(state, act);
	if (isOver(state) || state.toAct !== 0) {
		throw new Error('setup hand did not stop at the guest’s decision');
	}
	return state;
}

/**
 * Build a "Play it again from here" set-up hand from a finished heads-up hand
 * record at `actionIndex` (which must be `viewerSeat`'s decision).
 *
 * The guest is always seated at seat 0 and the bot at seat 1 on the practice
 * table; button and stacks are remapped accordingly, and the bot's hole cards
 * plus any undealt board cards are shuffled completely fresh from `rng`.
 */
export function buildReplaySetup(
	handId: string,
	record: Record<string, unknown>,
	viewerSeat: number,
	actionIndex: number,
	rng: Random
): SetupHandSpec {
	const history = historyFromDict(record);
	let current = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	const dealtSeats = current.dealtIn.flatMap((flag, s) => (flag ? [s] : []));
	if (dealtSeats.length !== 2 || !dealtSeats.includes(viewerSeat)) {
		throw new RangeError('Replaying a decision in practice currently supports heads-up hands.');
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

	const oppSeat = dealtSeats.find((s) => s !== viewerSeat)!;
	const guestHole = current.holeCards[viewerSeat]!;
	const visibleBoard = [...current.board];
	const guestStack = history.startingStacks[viewerSeat]!;
	const oppStack = history.startingStacks[oppSeat]!;
	const button = history.button === viewerSeat ? 0 : 1;

	const deck = buildFreshHeadsUpDeck(button, guestHole, visibleBoard, rng);
	const spec: SetupHandSpec = {
		config: history.config,
		startingStacks: [guestStack, oppStack],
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
	materializeSetupHand(spec);
	return spec;
}

// ---- Focused basic-strategy drills (P10.6) ----

const DRILL_BLINDS = handConfig(50, 100, 0);
const FULL_STACK = 10_000; // 100 bb at 50/100
const SHORT_STACK = 1_500; // 15 bb at 50/100

/** Draw a fresh deck until `predicate` holds for seat 0's hole cards (bounded attempts). */
function deckForGuest(
	button: number,
	rng: Random,
	predicate: (hole: HoleCards) => boolean
): number[] {
	const order = dealOrder(button, new Set([0, 1]), 2);
	const guestIdx = order.indexOf(0);
	const cards = Array.from({ length: DECK_SIZE }, (_, c) => c);
	for (let tries = 0; tries < 40; tries++) {
		const deck = shuffle(cards, rng);
		const hole: HoleCards = [deck[guestIdx], deck[2 + guestIdx]];
		if (predicate(hole)) return deck;
	}
	return shuffle(cards, rng);
}

/**
 * Generate a fresh heads-up drill hand for `drill` (seat 0 = guest, seat 1 = bot).
 * Every deal uses `rng` (`cryptoDealer` in production) for fresh random cards.
 */
export function buildDrillSetup(drill: p.DrillKind, rng: Random): SetupHandSpec {
	const info = DRILL_BY_KIND[drill];
	const setup: p.PracticeSetup = {
		kind: 'drill',
		label: info.title,
		drill
	};

	if (drill === 'preflop_open') {
		// Alternate randomly between Button (SB) first-to-act open and Big Blind facing a limp.
		const facingLimp = rng.below(2) === 1;
		const button = facingLimp ? 1 : 0;
		const deck = deckForGuest(button, rng, () => true);
		const actions = facingLimp ? [Action.call()] : [];
		return {
			config: DRILL_BLINDS,
			startingStacks: [FULL_STACK, FULL_STACK],
			button,
			deck,
			actions,
			setup
		};
	}

	if (drill === 'facing_3bet') {
		// Guest on Button opens to 250 (2.5x) with a realistic opening hand (Chen >= 6); bot 3-bets to 900.
		const button = 0;
		const deck = deckForGuest(button, rng, (hole) => chenScore(hole) >= 6);
		return {
			config: DRILL_BLINDS,
			startingStacks: [FULL_STACK, FULL_STACK],
			button,
			deck,
			actions: [Action.raiseTo(250), Action.raiseTo(900)],
			setup
		};
	}

	if (drill === 'short_stack') {
		// 15 bb effective stacks: alternate between Button push/fold and Big Blind facing an all-in shove.
		const facingShove = rng.below(2) === 1;
		const button = facingShove ? 1 : 0;
		const deck = deckForGuest(button, rng, () => true);
		const actions = facingShove ? [Action.raiseTo(SHORT_STACK)] : [];
		return {
			config: DRILL_BLINDS,
			startingStacks: [SHORT_STACK, SHORT_STACK],
			button,
			deck,
			actions,
			setup
		};
	}

	// river_bluff_catch: guest is in the Big Blind (or Button) facing a river bet on a completed 5-card board.
	const button = 1; // bot opens on button, guest defends BB, flop/turn check-check or bet-call, bot bets river
	const deck = deckForGuest(button, rng, (hole) => chenScore(hole) >= 6);
	const betSize = rng.below(2) === 0 ? 350 : 500; // ~70% or 100% pot on 500 pot
	return {
		config: DRILL_BLINDS,
		startingStacks: [FULL_STACK, FULL_STACK],
		button,
		deck,
		actions: [
			Action.raiseTo(250), // bot opens 2.5x
			Action.call(), // guest defends BB (pot = 500)
			Action.check(), // flop: guest checks
			Action.check(), // bot checks back
			Action.check(), // turn: guest checks
			Action.check(), // bot checks back
			Action.check(), // river: guest checks
			Action.bet(betSize) // bot fires river bet -> guest's turn to call/fold/raise
		],
		setup
	};
}
