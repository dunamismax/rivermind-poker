// RiverMind Lifelike's published evaluation (P10.3, D-7): the one place the site's
// numbers for it live. The lobby's line (`describeLifelike` in runtime.ts, through
// `GET /api/config`, which the app reads too) and the table on /bots both come from
// here, and `lifelike-eval.spec.ts` holds every number to the report's own files in
// docs/evaluations, so a re-run that is not copied here fails the suite. Until
// 2026-12-09 the lobby and /bots each kept their own copy, and both were left on
// models the site no longer served.
//
// After a new run: write the report's files, then copy its cells here and run the spec.
// The match against the searching RiverMind Hard has a file of its own (LIFELIKE_SEARCH_FILE).

/** Who `RiverMind Lifelike` played in a matchup of its 100 bb operating-point matrix. */
export type LifelikeOpponent = 'heuristic' | 'medium' | 'hard' | 'calling_station' | 'shover';

export interface LifelikeMatch {
	opponent: LifelikeOpponent;
	hands: number;
	/** Big blinds won per 100 hands. */
	bb_per_100: number;
	/** The two bounds of the 95% interval. */
	ci95: readonly [number, number];
}

export interface LifelikeFormat {
	/** The table size the matches were played at: every seat but one is the opponent. */
	seats: 2 | 6 | 9;
	/** The format's name in the report's files. */
	format: 'hu' | '6max' | '9max';
	/** How the page names it. */
	title: string;
	/** The champion Lifelike is built on, which is also the `hard` opponent, playing its model alone. */
	model: string;
	/** Duplicate deals a matchup: each is played once from every seat. */
	deals: number;
	results: readonly LifelikeMatch[];
}

/** The report's high-sample 100 bb matrix (`pikl-eval --matrix-only`), as a path in the repository. */
export const LIFELIKE_EVAL_FILE = 'docs/evaluations/pikl-lifelike-v2-100bb.json';
/** The full run it extends, with the human-likeness and session-read figures below. */
export const LIFELIKE_FULL_FILE = 'docs/evaluations/pikl-lifelike-v2.json';
/** The seed and the operating point of both. */
export const LIFELIKE_EVAL_SEED = 20261203;
export const LIFELIKE_TAU = 0.5;

/** `RiverMind Lifelike` at tau 0.50 and 100 bb against each opponent, by format. */
export const LIFELIKE_EVAL: readonly LifelikeFormat[] = [
	{
		seats: 2,
		format: 'hu',
		title: 'Heads-up',
		model: 'hu-m2-s0-3500m',
		deals: 50_000,
		results: [
			{ opponent: 'heuristic', hands: 100_000, bb_per_100: 108.18, ci95: [93.53, 122.83] },
			{ opponent: 'medium', hands: 100_000, bb_per_100: 73.27, ci95: [61.08, 85.45] },
			{ opponent: 'hard', hands: 100_000, bb_per_100: 15.26, ci95: [5.2, 25.31] },
			{ opponent: 'calling_station', hands: 100_000, bb_per_100: 209.01, ci95: [194.82, 223.19] },
			{ opponent: 'shover', hands: 100_000, bb_per_100: 50.8, ci95: [31.04, 70.56] }
		]
	},
	{
		seats: 6,
		format: '6max',
		title: '6-max',
		model: '6max-s2-s0-6000m',
		deals: 20_000,
		results: [
			{ opponent: 'heuristic', hands: 120_000, bb_per_100: 82.38, ci95: [72.6, 92.16] },
			{ opponent: 'medium', hands: 120_000, bb_per_100: 42.88, ci95: [35.11, 50.65] },
			{ opponent: 'hard', hands: 120_000, bb_per_100: 3.85, ci95: [-0.67, 8.37] },
			{ opponent: 'calling_station', hands: 120_000, bb_per_100: 555.15, ci95: [515.1, 595.21] },
			{ opponent: 'shover', hands: 120_000, bb_per_100: 359.5, ci95: [316.37, 402.62] }
		]
	},
	{
		seats: 9,
		format: '9max',
		title: '9-max',
		model: '9max-s2-s0-12000m',
		deals: 20_000,
		results: [
			{ opponent: 'heuristic', hands: 180_000, bb_per_100: 78.39, ci95: [70.06, 86.71] },
			{ opponent: 'medium', hands: 180_000, bb_per_100: 53.19, ci95: [46.57, 59.81] },
			{ opponent: 'hard', hands: 180_000, bb_per_100: 7.05, ci95: [3.19, 10.91] },
			{ opponent: 'calling_station', hands: 180_000, bb_per_100: 55.44, ci95: [48.38, 62.51] },
			{ opponent: 'shover', hands: 180_000, bb_per_100: 386.71, ci95: [344.32, 429.1] }
		]
	}
];

/** The heads-up match against RiverMind Hard as the site serves it (`pikl-eval --versus-search`). */
export const LIFELIKE_SEARCH_FILE = 'docs/evaluations/pikl-lifelike-v2-vs-search.json';

/**
 * `RiverMind Lifelike` at tau 0.50 and 100 bb against the heads-up champion playing at its
 * search level, on the deals of the heads-up matchup against that model alone. A positive
 * number is Lifelike's win.
 */
export const LIFELIKE_VS_SEARCH = {
	/** The heads-up champion, which both bots are built on. */
	model: 'hu-m2-s0-3500m',
	/** The champion's search level in the registry, which is how RiverMind Hard plays it. */
	level: 'turn-search',
	deals: 50_000,
	hands: 100_000,
	bb_per_100: 7.41,
	ci95: [-2.53, 17.35]
} as const;

/** Whether a result's 95% interval holds zero: the match then shows neither side to be ahead. */
export function holdsZero(ci95: readonly [number, number]): boolean {
	return ci95[0] <= 0 && ci95[1] >= 0;
}

/** The format measured at tables of `seats` seats: the next one up, as the bots are served. */
export function lifelikeFormat(seats: number): LifelikeFormat {
	return LIFELIKE_EVAL.find((f) => seats <= f.seats) ?? LIFELIKE_EVAL[LIFELIKE_EVAL.length - 1];
}

/**
 * How well Lifelike predicts held-out human decisions (the PHH split no prior saw),
 * against the blueprints alone (tau 0): the mean negative log-likelihood in nats and the
 * share of decisions whose most likely action class was the one the person took.
 */
export const LIFELIKE_HUMAN_LIKENESS = {
	decisions: 19_619,
	players: 5,
	blueprint_nll: 1.8147,
	nll: 0.6528,
	top1_pct: 82
} as const;

/** How far the negative log-likelihood falls from the blueprints alone, as a percentage. */
export function lifelikeNllCut(): number {
	const { blueprint_nll, nll } = LIFELIKE_HUMAN_LIKENESS;
	return ((blueprint_nll - nll) / blueprint_nll) * 100;
}

/** Heads-up at 100 bb against the Shove probe with its in-memory session reads on. */
export const LIFELIKE_SESSION_READS: LifelikeMatch = {
	opponent: 'shover',
	hands: 3_000,
	bb_per_100: 330.17,
	ci95: [175.54, 484.79]
};
