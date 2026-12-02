// The statistics of the shuffle's tests (P7.9): chi-square statistics and their
// p-values, from the regularized incomplete gamma function. docs/fairness.md says
// which test uses which, and why the card-position test scales its statistic.

/** ln Γ(x) for x > 0 (Lanczos, g = 7, n = 9; about 15 significant digits). */
export function logGamma(x: number): number {
	if (x < 0.5) return Math.log(Math.PI / Math.sin(Math.PI * x)) - logGamma(1 - x);
	const g = 7;
	const c = [
		0.99999999999980993, 676.5203681218851, -1259.1392167224028, 771.32342877765313,
		-176.61502916214059, 12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6,
		1.5056327351493116e-7
	];
	const z = x - 1;
	let sum = c[0];
	for (let i = 1; i < g + 2; i++) sum += c[i] / (z + i);
	const t = z + g + 0.5;
	return 0.5 * Math.log(2 * Math.PI) + (z + 0.5) * Math.log(t) - t + Math.log(sum);
}

/**
 * The regularized incomplete gamma functions P(a, x) = γ(a, x) / Γ(a) (`lower`) and
 * Q(a, x) = 1 − P(a, x) (`upper`): the series for x < a + 1, the continued fraction
 * otherwise (Numerical Recipes 6.2), each computing the smaller side directly.
 */
function incompleteGamma(a: number, x: number): { lower: number; upper: number } {
	if (!(a > 0) || !(x >= 0)) throw new RangeError('the incomplete gamma takes a > 0 and x >= 0');
	if (x === 0) return { lower: 0, upper: 1 };
	const front = Math.exp(-x + a * Math.log(x) - logGamma(a));
	if (x < a + 1) {
		let term = 1 / a;
		let sum = term;
		for (let n = 1; n < 100_000; n++) {
			term *= x / (a + n);
			sum += term;
			if (Math.abs(term) < Math.abs(sum) * 1e-16) break;
		}
		const lower = Math.min(1, sum * front);
		return { lower, upper: Math.max(0, 1 - lower) };
	}
	const tiny = 1e-300;
	let b = x + 1 - a;
	let c = 1 / tiny;
	let d = 1 / b;
	let h = d;
	for (let i = 1; i < 100_000; i++) {
		const an = -i * (i - a);
		b += 2;
		d = an * d + b;
		if (Math.abs(d) < tiny) d = tiny;
		c = b + an / c;
		if (Math.abs(c) < tiny) c = tiny;
		d = 1 / d;
		const delta = d * c;
		h *= delta;
		if (Math.abs(delta - 1) < 1e-16) break;
	}
	const upper = Math.min(1, front * h);
	return { lower: Math.max(0, 1 - upper), upper };
}

/** The regularized upper incomplete gamma function Q(a, x) = Γ(a, x) / Γ(a). */
export function gammaQ(a: number, x: number): number {
	return incompleteGamma(a, x).upper;
}

/** The regularized lower incomplete gamma function P(a, x) = γ(a, x) / Γ(a). */
export function gammaP(a: number, x: number): number {
	return incompleteGamma(a, x).lower;
}

/** The chance a chi-square variable with `df` degrees of freedom is at least `x`. */
export function chiSquareP(x: number, df: number): number {
	return gammaQ(df / 2, x / 2);
}

/** A test's outcome: its statistic, degrees of freedom and p-value. */
export interface TestResult {
	readonly name: string;
	readonly statistic: number;
	readonly df: number;
	readonly p: number;
	/** Observations the test counted. */
	readonly samples: number;
}

/** Pearson's statistic, Σ (observed − expected)² / expected. */
export function pearson(observed: ArrayLike<number>, expected: ArrayLike<number>): number {
	if (observed.length !== expected.length) throw new RangeError('lengths differ');
	let total = 0;
	for (let i = 0; i < observed.length; i++) {
		const e = expected[i];
		if (!(e > 0)) throw new RangeError('every expected count must be positive');
		const d = observed[i] - e;
		total += (d * d) / e;
	}
	return total;
}
