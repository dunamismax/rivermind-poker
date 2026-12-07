// The seeded dealer, for tests and measurements only (D-8). No production module may
// import a `*.testing.ts` file, so a live table can only deal from `cryptoDealer`
// (P7.9, fairness/guard.spec.ts).
import { PythonRandom } from '../bots/rng.ts';
import type { Dealer } from './runner.ts';

/**
 * A seeded dealer for tests: CPython's generator, drawing as serve-nl did
 * with `rng_factory=lambda: random.Random(seed)`, so a seeded table deals the
 * same cards and its bots make the same choices as the recorded sessions.
 */
export function seededDealer(seed: number | bigint): Dealer {
	const rng = new PythonRandom(seed);
	return {
		below: (bound) => rng.below(bound),
		// `getrandbits(64)`: two words, the low one first.
		botSeed: () => {
			const low = BigInt(rng.uint32());
			return (BigInt(rng.uint32()) << 32n) | low;
		}
	};
}
