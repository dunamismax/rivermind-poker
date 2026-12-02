// Testing a dealer through the real path (P7.9): hands dealt by `Table.startHand`,
// which shuffles with `engine.startHand`, from a given generator, and three tests
// of the decks they used:
//
// - **positions**: where each card lands in the deck, a 52 × 52 table. Each hand
//   adds one random permutation matrix, whose cells are not independent, so
//   Pearson's statistic is scaled by 51/52 to follow chi-square with 51² degrees
//   of freedom (docs/fairness.md derives it);
// - **pairs**: one ordered pair of neighbouring cards per hand, at a place that
//   moves by one each hand, so the pairs are independent draws from the 2,652
//   ordered pairs (2,651 degrees of freedom);
// - **categories**: the hand category of the first dealt player's seven cards
//   with every card run out, against the exact odds (eight degrees of freedom,
//   fewer when rare categories are merged so each expects five or more).
//
// `scripts/fairness.ts dealer` makes the long run; fairness.spec.ts a quick one,
// and shows biased generators fail.

import { randomBytes, randomInt } from 'node:crypto';
import { evaluate, rankClass } from '../../engine/evaluator.ts';
import type { Random } from '../engine/random.ts';
import { Action, legalActions } from '../engine/state.ts';
import { Table, tableConfig } from '../table/table.ts';
import { quadsDealt } from './audit.ts';
import { chiSquareP, pearson, type TestResult } from './stats.ts';

const CARDS = 52;
const HANDS_PER_TABLE = 500;

/** The exact chance of each seven-card category, straight flush first. */
export type CategoryOdds = readonly number[];

export interface DealerRun {
	/** Hands dealt. */
	readonly hands: number;
	/** Where each card landed: `positions[card * 52 + place]`. */
	readonly positions: Float64Array;
	/** Neighbouring pairs: `pairs[first * 52 + second]`. */
	readonly pairs: Float64Array;
	/** The first dealt player's seven-card category, straight flush first. */
	readonly categories: Float64Array;
	/** Hands by how many players were dealt in (index 2 to 9). */
	readonly byPlayers: number[];
	/** Hands where anyone would show four of a kind, and four aces, with every card run out. */
	readonly quads: { any: number; aces: number };
}

/** An empty run, to add hands or stored decks to. */
export function emptyRun(): DealerRun & { hands: number } {
	return {
		hands: 0,
		positions: new Float64Array(CARDS * CARDS),
		pairs: new Float64Array(CARDS * CARDS),
		categories: new Float64Array(9),
		byPlayers: new Array<number>(10).fill(0),
		quads: { any: 0, aces: 0 }
	};
}

/** Count one hand's deck, dealt to `players` players, as hand number `index`. */
export function countDeck(
	run: DealerRun & { hands: number },
	deck: readonly number[],
	players: number
): void {
	for (let place = 0; place < CARDS; place++) run.positions[deck[place] * CARDS + place] += 1;
	const at = run.hands % (CARDS - 1);
	run.pairs[deck[at] * CARDS + deck[at + 1]] += 1;
	const n = players;
	const seven = [
		deck[0],
		deck[n],
		...deck.slice(2 * n + 1, 2 * n + 4),
		deck[2 * n + 5],
		deck[2 * n + 7]
	];
	run.categories[rankClass(evaluate(seven)) - 1] += 1;
	run.byPlayers[n] += 1;
	const quads = quadsDealt(deck, n);
	if (quads.any) run.quads.any += 1;
	if (quads.aces) run.quads.aces += 1;
	run.hands += 1;
}

/**
 * Deal `hands` hands through `Table.startHand` from `dealer`, at tables of the
 * given seat counts in turn (a new full table every 500 hands), and count their
 * decks. Each hand is played out with checks and folds.
 */
export function dealHands(
	hands: number,
	dealer: Random,
	seatCounts: readonly number[] = [9, 6, 2]
): DealerRun {
	const run = emptyRun();
	let table: Table | null = null;
	let players = 0;
	for (let i = 0; i < hands; i++) {
		if (i % HANDS_PER_TABLE === 0) {
			players = seatCounts[(i / HANDS_PER_TABLE) % seatCounts.length];
			table = new Table(tableConfig({ seatCount: players, smallBlind: 50, bigBlind: 100 }));
			for (let seat = 0; seat < players; seat++)
				table.sit(seat, `p${seat}`, `Player ${seat}`, 10_000);
		}
		const t = table as Table;
		t.drainEvents();
		const state = t.startHand(dealer);
		countDeck(run, state.deck, players);
		while (t.handInProgress) {
			const legal = legalActions(t.hand!);
			t.actSeat(legal.seat, legal.canCheck ? Action.check() : Action.fold());
		}
		t.drainFinished();
		t.drainDepartures();
	}
	return run;
}

/** The three tests of a run. */
export function testRun(run: DealerRun, odds: CategoryOdds): TestResult[] {
	const h = run.hands;
	const positionExpected = new Float64Array(CARDS * CARDS).fill(h / CARDS);
	const positions = (pearson(run.positions, positionExpected) * (CARDS - 1)) / CARDS;
	const positionDf = (CARDS - 1) ** 2;

	const pairObserved: number[] = [];
	for (let a = 0; a < CARDS; a++)
		for (let b = 0; b < CARDS; b++) if (a !== b) pairObserved.push(run.pairs[a * CARDS + b]);
	const pairExpected = new Float64Array(pairObserved.length).fill(h / pairObserved.length);
	const pairs = pearson(pairObserved, pairExpected);
	const pairDf = pairObserved.length - 1;

	const [seen, expected] = mergeRare(
		run.categories,
		odds.map((p) => p * h)
	);
	const categories = pearson(seen, expected);
	const categoryDf = seen.length - 1;

	return [
		{
			name: 'positions',
			statistic: positions,
			df: positionDf,
			p: chiSquareP(positions, positionDf),
			samples: h
		},
		{ name: 'pairs', statistic: pairs, df: pairDf, p: chiSquareP(pairs, pairDf), samples: h },
		{
			name: 'categories',
			statistic: categories,
			df: categoryDf,
			p: chiSquareP(categories, categoryDf),
			samples: h
		}
	];
}

/**
 * Bins merged from the rarest end (straight flush first) until each expects at
 * least five, as the chi-square approximation needs: a short run, such as a few
 * thousand stored hands, tests straight flushes together with four of a kind.
 */
export function mergeRare(
	seen: ArrayLike<number>,
	expected: readonly number[]
): [number[], number[]] {
	const outSeen: number[] = [];
	const outExpected: number[] = [];
	let s = 0;
	let e = 0;
	for (let i = 0; i < expected.length; i++) {
		s += seen[i];
		e += expected[i];
		if (e >= 5) {
			outSeen.push(s);
			outExpected.push(e);
			s = 0;
			e = 0;
		}
	}
	if (e > 0 || s > 0) {
		if (outSeen.length === 0) return [[s], [e]];
		outSeen[outSeen.length - 1] += s;
		outExpected[outExpected.length - 1] += e;
	}
	return [outSeen, outExpected];
}

/**
 * Generators that are wrong on purpose, to show the tests can tell (P7.9). Each
 * still draws from the operating system's randomness, so only its flaw differs
 * from the live dealer.
 */
export const BIASED: Readonly<Record<string, Random>> = {
	/** Fisher–Yates off by one: `j` is drawn below `i`, never `i` itself (Sattolo's cycles). */
	'off-by-one': { below: (bound) => (bound > 1 ? randomInt(bound - 1) : 0) },
	/** A random byte reduced modulo the bound, so low numbers come up more often. */
	'modulo-byte': { below: (bound) => randomBytes(1)[0] % bound }
};
