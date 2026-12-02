// What the audit of stored deals reads from a hand history (P7.9): its deck, and
// whether four of a kind was dealt to anyone with every card run out. Nothing here
// keeps or prints a card; `scripts/fairness.ts audit` prints only counts.

import { card, rank } from '../../engine/cards.ts';
import { gammaP } from './stats.ts';

/** A stored deck, such as `["As", "Kd", …]`, as card numbers; null if it is not a full deck. */
export function parseCardList(value: unknown): number[] | null {
	if (!Array.isArray(value) || value.length !== 52) return null;
	try {
		const deck = value.map((c) => card(String(c)));
		return new Set(deck).size === 52 ? deck : null;
	} catch {
		return null;
	}
}

const ACE = 12;

/**
 * Whether anyone of the `players` dealt in would show four of a kind (`any`) or
 * four aces (`aces`) with every card run out. Hole cards are the deck's places i
 * and n + i, the board 2n + 1 to 2n + 3, 2n + 5 and 2n + 7 (engine/state.ts).
 */
export function quadsDealt(
	deck: readonly number[],
	players: number
): { any: boolean; aces: boolean } {
	const n = players;
	const board = new Array<number>(13).fill(0);
	for (const place of [2 * n + 1, 2 * n + 2, 2 * n + 3, 2 * n + 5, 2 * n + 7])
		board[rank(deck[place])] += 1;
	let any = false;
	let aces = false;
	for (let i = 0; i < n; i++) {
		const counts = [...board];
		counts[rank(deck[i])] += 1;
		counts[rank(deck[n + i])] += 1;
		for (let r = 0; r < 13; r++) {
			if (counts[r] === 4) {
				any = true;
				if (r === ACE) aces = true;
			}
		}
	}
	return { any, aces };
}

/**
 * The chance a Poisson count with mean `mean` is at least `seen`: P(seen, mean), the
 * regularized lower incomplete gamma function, which stays exact for large means.
 */
export function poissonAtLeast(seen: number, mean: number): number {
	return seen <= 0 ? 1 : gammaP(seen, mean);
}
