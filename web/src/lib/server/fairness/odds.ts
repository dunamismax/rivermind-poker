// Exact odds of the deals players notice (P7.9), by counting rather than by
// simulation: pocket pairs for one player and for anyone at a table, four of a
// kind of each rank and of any rank for anyone at a table with every hand run
// out, and each hand category for one player's seven cards. Every chance is an
// exact fraction of whole numbers (BigInt). docs/fairness.md explains each count,
// and `node scripts/fairness.ts odds` writes them to src/lib/fairness-odds.json.

import { CLASS_NAMES, evaluate, rankClass } from '../../engine/evaluator.ts';

/** An exact chance, `num / den`, in lowest terms. */
export interface Fraction {
	readonly num: bigint;
	readonly den: bigint;
}

function gcd(a: bigint, b: bigint): bigint {
	a = a < 0n ? -a : a;
	b = b < 0n ? -b : b;
	while (b !== 0n) [a, b] = [b, a % b];
	return a;
}

export function fraction(num: bigint, den: bigint): Fraction {
	if (den === 0n) throw new RangeError('a fraction needs a denominator');
	if (den < 0n) [num, den] = [-num, -den];
	const g = gcd(num, den) || 1n;
	return { num: num / g, den: den / g };
}

export function add(a: Fraction, b: Fraction): Fraction {
	return fraction(a.num * b.den + b.num * a.den, a.den * b.den);
}

export function times(a: Fraction, b: Fraction): Fraction {
	return fraction(a.num * b.num, a.den * b.den);
}

/** The fraction as a number, for display and for tests' expected counts. */
export function toNumber(f: Fraction): number {
	// Scale first so huge numerators and denominators keep their precision.
	const scale = 10n ** 18n;
	return Number((f.num * scale) / f.den) / 1e18;
}

/** "1 in N", N rounded to a plain number for people. */
export function oneIn(f: Fraction): number {
	return Number(f.den) / Number(f.num);
}

export function choose(n: number, k: number): bigint {
	if (k < 0 || k > n) return 0n;
	let result = 1n;
	for (let i = 0; i < k; i++) result = (result * BigInt(n - i)) / BigInt(i + 1);
	return result;
}

function factorial(n: number): bigint {
	let result = 1n;
	for (let i = 2; i <= n; i++) result *= BigInt(i);
	return result;
}

/** Ways to deal two-card hands to `players` labelled players from `cards` cards. */
export function dealWays(cards: number, players: number): bigint {
	let ways = 1n;
	for (let i = 0; i < players; i++) ways *= choose(cards - 2 * i, 2);
	return ways;
}

/** The product of two polynomials given as coefficient lists. */
function multiply(a: readonly bigint[], b: readonly bigint[]): bigint[] {
	const out = new Array<bigint>(a.length + b.length - 1).fill(0n);
	for (let i = 0; i < a.length; i++) for (let j = 0; j < b.length; j++) out[i + j] += a[i] * b[j];
	return out;
}

// One rank's pocket pairs as an exponential generating function over labelled
// players: no player (1), one player holding a pair of it (6 ways), or two
// players holding both pairs (6 ordered ways, 6 / 2! = 3).
const PAIR_EGF = [1n, 6n, 3n];

/**
 * The chance that at least one of `players` players is dealt a pocket pair of
 * one of `ranks` ranks (1 for a given pair such as aces, 13 for any pair). By
 * inclusion and exclusion over the players: the ways for j given players all to
 * hold one are j! times the x^j coefficient of the ranks' product.
 */
export function anyonePocketPair(players: number, ranks: number): Fraction {
	let egf: bigint[] = [1n];
	for (let r = 0; r < ranks; r++) egf = multiply(egf, PAIR_EGF);
	let total: Fraction = { num: 0n, den: 1n };
	for (let j = 1; j <= players; j++) {
		const ways = factorial(j) * (egf[j] ?? 0n);
		if (ways === 0n) continue;
		const sign = j % 2 === 1 ? 1n : -1n;
		total = add(total, fraction(sign * choose(players, j) * ways, dealWays(52, j)));
	}
	return total;
}

/**
 * Four of a kind of one given rank, for anyone at a table of `players` with
 * every hand run out. Of the C(52, 4) equally likely sets of places the four
 * cards of the rank take in the deal, someone shows four of a kind when four
 * are on the board (5 sets), three are on the board and the fourth is a hole
 * card (10 × 2n), or two are on the board and the other two are one player's
 * hole cards (10 × n).
 */
export function anyoneQuadsOfRank(players: number): Fraction {
	return fraction(5n + 30n * BigInt(players), choose(52, 4));
}

/**
 * Four of a kind of any rank, for anyone at a table of `players` with every
 * hand run out. Ranks can overlap (a board A-A-A-K-K with one player's ace and
 * another's two kings), so this counts exactly: over every board, by its
 * ranks, the cards still out of each rank the board holds two or more of are
 * placed in every way among the 47 unseen places, of which 2n are hole cards
 * in pairs, and the placements where some rank is completed are counted.
 */
export function anyoneQuads(players: number): Fraction {
	let total: Fraction = { num: 0n, den: 1n };
	const boards = choose(52, 5);
	for (const [shape, weight] of boardShapes()) {
		const p = quadsGivenBoard(shape, players);
		total = add(total, times(fraction(weight, boards), p));
	}
	return total;
}

/**
 * Every board's rank counts, sorted from most to fewest, with how many
 * five-card boards have them.
 */
function boardShapes(): Map<string, bigint> {
	const shapes = new Map<string, bigint>();
	const counts = new Array<number>(13).fill(0);
	const walk = (rank: number, left: number, weight: bigint) => {
		if (rank === 13) {
			if (left !== 0) return;
			const key = counts
				.filter((c) => c > 0)
				.sort((a, b) => b - a)
				.join(',');
			shapes.set(key, (shapes.get(key) ?? 0n) + weight);
			return;
		}
		for (let c = 0; c <= Math.min(4, left); c++) {
			counts[rank] = c;
			walk(rank + 1, left - c, weight * choose(4, c));
		}
		counts[rank] = 0;
	};
	walk(0, 5, 1n);
	return shapes;
}

/** The chance some rank is completed, given a board's rank counts (`4,1` and so on). */
function quadsGivenBoard(shape: string, players: number): Fraction {
	const counts = shape.split(',').map(Number);
	if (counts.includes(4)) return { num: 1n, den: 1n };
	// The cards still out of each rank the board holds two or three of.
	const groups = counts.filter((c) => c >= 2).map((c) => 4 - c);
	const cards = groups.reduce((a, b) => a + b, 0);
	if (cards === 0) return { num: 0n, den: 1n };
	const unseen = 47;
	const holeSlots = 2 * players;
	const place = new Array<number>(cards).fill(-1);
	// Every unseen place that is not a hole card is alike, so a card goes to one
	// of the 2n hole places or to "out", weighted by how many out places are free.
	const OUT = holeSlots;
	let hits = 0;
	let all = 0;
	const taken = new Uint8Array(holeSlots);
	const completed = (): boolean => {
		let start = 0;
		for (const size of groups) {
			const a = place[start];
			const b = size === 2 ? place[start + 1] : OUT;
			start += size;
			if (a === OUT) continue;
			// One card left: any hole card completes it; two: both one player's.
			if (size === 1 || (b !== OUT && a >> 1 === b >> 1)) return true;
		}
		return false;
	};
	const walk = (i: number, out: number, weight: number) => {
		if (i === cards) {
			all += weight;
			if (completed()) hits += weight;
			return;
		}
		for (let s = 0; s < holeSlots; s++) {
			if (taken[s]) continue;
			taken[s] = 1;
			place[i] = s;
			walk(i + 1, out, weight);
			taken[s] = 0;
		}
		const free = unseen - holeSlots - out;
		if (free > 0) {
			place[i] = OUT;
			walk(i + 1, out + 1, weight * free);
		}
	};
	walk(0, 0, 1);
	// Every ordered placement of the cards among the unseen places, counted once.
	let placements = 1;
	for (let i = 0; i < cards; i++) placements *= unseen - i;
	if (all !== placements) throw new Error('the placements were miscounted');
	return fraction(BigInt(hits), BigInt(all));
}

/**
 * How many of the C(52, `size`) hands of `size` cards (five or seven) fall in
 * each hand category, from a straight flush (index 0) to high card (index 8), by
 * evaluating every one. Seven cards take a minute or two.
 */
export function categoryCounts(size: 5 | 7): bigint[] {
	const counts = new Array<number>(CLASS_NAMES.length).fill(0);
	const hand = new Array<number>(size).fill(0);
	const walk = (start: number, depth: number) => {
		if (depth === size) {
			counts[rankClass(evaluate(hand)) - 1] += 1;
			return;
		}
		for (let c = start; c <= 52 - (size - depth); c++) {
			hand[depth] = c;
			walk(c + 1, depth + 1);
		}
	};
	walk(0, 0);
	return counts.map((c) => BigInt(c));
}
