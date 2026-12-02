// Caller-supplied randomness for the engine (rule 1.1, D-8). Live tables deal
// from `cryptoRandom`; seeded generators are only for tests, evaluation and
// training, and live in `random.testing.ts`, which no production module may
// import (P7.9, fairness/guard.spec.ts).

import { randomInt } from 'node:crypto';

/** A source of uniform whole numbers. */
export interface Random {
	/** A uniform whole number from 0 to `bound - 1`. */
	below(bound: number): number;
}

/** The operating system's cryptographic randomness, for live tables (D-8). */
export const cryptoRandom: Random = {
	below: (bound) => randomInt(bound)
};

/** Shuffle in place the way Python's `random.shuffle` does (Fisher-Yates from the end). */
export function shuffle<T>(items: T[], rng: Random): T[] {
	for (let i = items.length - 1; i > 0; i--) {
		const j = rng.below(i + 1);
		[items[i], items[j]] = [items[j], items[i]];
	}
	return items;
}
