// A seeded generator for tests and measurements only (D-8). No production module may
// import a `*.testing.ts` file (P7.9, fairness/guard.spec.ts).
import type { Random } from './random.ts';

/**
 * A seeded generator for tests (SplitMix32 on a 32-bit state). It is not the
 * Python engine's Mersenne Twister, so seeded deals differ between the two;
 * differential tests pass whole deck orders instead.
 */
export function seededRandom(seed: number): Random {
	let state = seed >>> 0;
	const next = () => {
		state = (state + 0x9e3779b9) >>> 0;
		let z = state;
		z = Math.imul(z ^ (z >>> 16), 0x21f0aaad);
		z = Math.imul(z ^ (z >>> 15), 0x735a2d97);
		return (z ^ (z >>> 15)) >>> 0;
	};
	return {
		below(bound) {
			if (!Number.isInteger(bound) || bound < 1 || bound > 2 ** 32) {
				throw new RangeError('bound must be a whole number from 1 to 2^32');
			}
			// Rejection sampling keeps every result equally likely.
			const limit = 2 ** 32 - (2 ** 32 % bound);
			for (;;) {
				const value = next();
				if (value < limit) return value % bound;
			}
		}
	};
}
