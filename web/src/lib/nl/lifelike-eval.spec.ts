import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { LIFELIKE_REPORT_PATH } from './content.ts';
import {
	LIFELIKE_EVAL,
	LIFELIKE_EVAL_FILE,
	LIFELIKE_EVAL_SEED,
	LIFELIKE_FULL_FILE,
	LIFELIKE_HUMAN_LIKENESS,
	LIFELIKE_SEARCH_FILE,
	LIFELIKE_SESSION_READS,
	LIFELIKE_TAU,
	LIFELIKE_VS_SEARCH,
	holdsZero,
	lifelikeFormat,
	lifelikeNllCut
} from './lifelike-eval.ts';
import registry from '../champions.json' with { type: 'json' };

// What the site says about RiverMind Lifelike is what its report's files say (D-7). The
// lobby and /bots once kept their own copies of these numbers, and both went stale when
// the models under Lifelike were replaced.

const root = resolve(import.meta.dirname, '../../../..');
const read = (path: string): unknown => JSON.parse(readFileSync(join(root, path), 'utf8'));

interface Stats {
	deals: number;
	hands: number;
	bb_per_100: number;
	ci_low: number;
	ci_high: number;
}
interface Cell {
	format: string;
	seats: number;
	stack_bb: number;
	opponent: string;
	result: Stats;
}
interface MatrixReport {
	tau: number;
	seed: number;
	hu_bundle: string;
	six_bundle: string;
	nine_bundle: string;
	operating_matrix: Cell[];
}
interface SearchReport {
	tau: number;
	seed: number;
	hu_bundle: string;
	value_net: string;
	opponent: string;
	stack_bb: number;
	lifelike_vs_search: Stats;
}
interface FullReport {
	seed: number;
	phh_held_out_decisions: number;
	phh_held_out_players: string[];
	pareto: { tau: number | null; phh_nll: number; phh_top1_pct: number }[];
	session_reads: Record<string, Stats>;
}

describe("RiverMind Lifelike's published numbers", () => {
	const matrix = read(LIFELIKE_EVAL_FILE) as MatrixReport;
	const full = read(LIFELIKE_FULL_FILE) as FullReport;

	it('are every 100 bb cell of the high-sample matrix, and nothing else', () => {
		expect(matrix.tau).toBe(LIFELIKE_TAU);
		expect(matrix.seed).toBe(LIFELIKE_EVAL_SEED);
		const cells = matrix.operating_matrix;
		expect(cells.every((c) => c.stack_bb === 100)).toBe(true);
		const published = LIFELIKE_EVAL.flatMap((f) =>
			f.results.map((r) => ({
				format: f.format,
				seats: f.seats,
				stack_bb: 100,
				opponent: r.opponent,
				result: {
					deals: f.deals,
					hands: r.hands,
					bb_per_100: r.bb_per_100,
					ci_low: r.ci95[0],
					ci_high: r.ci95[1]
				}
			}))
		);
		expect(published).toEqual(
			cells.map((c) => ({
				format: c.format,
				seats: c.seats,
				stack_bb: c.stack_bb,
				opponent: c.opponent,
				result: {
					deals: c.result.deals,
					hands: c.result.hands,
					bb_per_100: c.result.bb_per_100,
					ci_low: c.result.ci_low,
					ci_high: c.result.ci_high
				}
			}))
		);
		for (const f of LIFELIKE_EVAL) {
			for (const r of f.results) expect(r.hands).toBe(f.deals * f.seats);
		}
	});

	it('were measured on the champions the site serves', () => {
		const bundles = { hu: matrix.hu_bundle, '6max': matrix.six_bundle, '9max': matrix.nine_bundle };
		const champions = (registry as { champions: { seats: number; name: string }[] }).champions;
		for (const f of LIFELIKE_EVAL) {
			expect(bundles[f.format]).toBe(`artifacts/models/${f.model}/bundle`);
			expect(champions.find((c) => c.seats === f.seats)?.name).toBe(f.model);
		}
	});

	it('name the format a table size is served by', () => {
		expect(lifelikeFormat(2).format).toBe('hu');
		expect([3, 4, 5, 6].map((n) => lifelikeFormat(n).format)).toEqual(Array(4).fill('6max'));
		expect([7, 8, 9].map((n) => lifelikeFormat(n).format)).toEqual(Array(3).fill('9max'));
	});

	it('take the human-likeness and session-read figures from the full run', () => {
		expect(full.seed).toBe(LIFELIKE_EVAL_SEED);
		expect(full.phh_held_out_decisions).toBe(LIFELIKE_HUMAN_LIKENESS.decisions);
		expect(full.phh_held_out_players).toHaveLength(LIFELIKE_HUMAN_LIKENESS.players);
		const at = (tau: number) => full.pareto.find((row) => row.tau === tau)!;
		expect(at(0).phh_nll).toBe(LIFELIKE_HUMAN_LIKENESS.blueprint_nll);
		expect(at(LIFELIKE_TAU).phh_nll).toBe(LIFELIKE_HUMAN_LIKENESS.nll);
		expect(at(LIFELIKE_TAU).phh_top1_pct).toBe(LIFELIKE_HUMAN_LIKENESS.top1_pct);
		expect(lifelikeNllCut()).toBeCloseTo(64.0, 1);
		const reads = full.session_reads.shover_100bb_adaptive;
		expect(LIFELIKE_SESSION_READS).toEqual({
			opponent: 'shover',
			hands: reads.hands,
			bb_per_100: reads.bb_per_100,
			ci95: [reads.ci_low, reads.ci_high]
		});
	});

	it('give the match against the searching RiverMind Hard as its own file has it', () => {
		const match = read(LIFELIKE_SEARCH_FILE) as SearchReport;
		const { model, level, deals, hands, bb_per_100, ci95 } = LIFELIKE_VS_SEARCH;
		expect(match.tau).toBe(LIFELIKE_TAU);
		expect(match.seed).toBe(LIFELIKE_EVAL_SEED);
		expect(match.stack_bb).toBe(100);
		const bundle = `artifacts/models/${model}/bundle`;
		expect(match.hu_bundle).toBe(bundle);
		expect(match.opponent).toBe(`${level}:${bundle}`);
		expect({
			deals: match.lifelike_vs_search.deals,
			hands: match.lifelike_vs_search.hands,
			bb_per_100: match.lifelike_vs_search.bb_per_100,
			ci95: [match.lifelike_vs_search.ci_low, match.lifelike_vs_search.ci_high]
		}).toEqual({ deals, hands, bb_per_100, ci95: [...ci95] });
		// The same deals as the heads-up matchup against the model alone, which it stands beside.
		const alone = lifelikeFormat(2);
		expect(alone.model).toBe(model);
		expect(alone.deals).toBe(deals);
		// It is the level the site serves RiverMind Hard at, with the value network it serves.
		const champion = (
			registry as {
				champions: {
					seats: number;
					name: string;
					levels?: { search?: { level: string; value_net?: { file: string } } };
				}[];
			}
		).champions.find((c) => c.seats === 2);
		expect(champion?.name).toBe(model);
		expect(champion?.levels?.search?.level).toBe(level);
		expect(match.value_net).toBe(
			`artifacts/models/${model}/${champion?.levels?.search?.value_net?.file}`
		);
	});

	it('say an interval holds zero only when it does', () => {
		expect(holdsZero([-2.53, 17.35])).toBe(true);
		expect(holdsZero([5.2, 25.31])).toBe(false);
		expect(holdsZero([-25.31, -5.2])).toBe(false);
		expect(holdsZero(LIFELIKE_VS_SEARCH.ci95)).toBe(true);
	});

	it('are in the report the site links, which names the file they come from', () => {
		expect(existsSync(join(root, LIFELIKE_REPORT_PATH))).toBe(true);
		const report = readFileSync(join(root, LIFELIKE_REPORT_PATH), 'utf8');
		expect(report).toContain(LIFELIKE_EVAL_FILE.replace('docs/evaluations/', ''));
		expect(report).toContain(LIFELIKE_SEARCH_FILE.replace('docs/evaluations/', ''));
		expect(report).toContain(LIFELIKE_VS_SEARCH.bb_per_100.toFixed(2));
		for (const f of LIFELIKE_EVAL) {
			for (const r of f.results) expect(report).toContain(r.bb_per_100.toFixed(2));
		}
	});
});
