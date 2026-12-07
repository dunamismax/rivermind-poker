// Test helpers: write small synthetic serving bundles via Rust's `bots-reference`
// (D-32(4), P17.1) for Vitest and Playwright, with optional process-local caching
// so parallel workers share the immutable synthetic templates without rebuilding.

import { spawnSync } from 'node:child_process';
import {
	cpSync,
	existsSync,
	mkdirSync,
	readFileSync,
	renameSync,
	rmSync,
	writeFileSync
} from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import type { Champion, ChampionRegistry } from './champions.ts';

// As champions.ts has it; not imported, so this file loads without the built-in registry.
const REGISTRY_KIND = 'rivermind-site-champions';

export interface BundleManifestDoc {
	format: number;
	kind: string;
	abstraction: string;
	seats?: number;
	checkpoint: {
		manifest_sha256: string;
		strategy_sha256: string;
		path?: string;
		iteration?: number;
	};
	cards?: { table_set: string };
	files: Record<string, { sha256: string; bytes: number }>;
}

export interface TestBundle {
	readonly path: string;
	readonly tableSet: string;
	/** Each file's SHA-256, as the bundle's manifest has it. */
	readonly files: Record<string, string>;
	/** The checkpoint hashes the manifest names. */
	readonly checkpoint: { manifest_sha256: string; strategy_sha256: string };
	readonly manifest: BundleManifestDoc;
}

let cachedBinary: string | null = null;

/** Locate or build Rust's `bots-reference` binary for synthetic test bundle creation. */
export function botsReferenceBinary(): string {
	const named = process.env.RIVERMIND_BOTS_REFERENCE;
	if (named) return named;
	if (cachedBinary && existsSync(cachedBinary)) return cachedBinary;
	const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
	const built = join(crates, 'target', 'release', 'bots-reference');
	if (existsSync(built)) {
		cachedBinary = built;
		return built;
	}
	const homeCargo = join(homedir(), '.cargo', 'bin', 'cargo');
	const cargo = process.env.CARGO ?? (existsSync(homeCargo) ? homeCargo : 'cargo');
	const res = spawnSync(
		cargo,
		['build', '--locked', '--release', '--quiet', '--bin', 'bots-reference'],
		{
			cwd: crates,
			stdio: ['ignore', 'inherit', 'inherit'],
			env: { ...process.env, PATH: `${dirname(homeCargo)}:${process.env.PATH ?? ''}` }
		}
	);
	if (res.error || res.status !== 0) {
		throw new Error(
			`cargo could not build bots-reference in ${crates}: ${res.error ?? res.status}`
		);
	}
	cachedBinary = built;
	return built;
}

function readManifest(dir: string): BundleManifestDoc {
	return JSON.parse(readFileSync(join(dir, 'manifest.json'), 'utf8')) as BundleManifestDoc;
}

function bundleFromDir(dir: string, tableSetOverride?: string): TestBundle {
	const manifest = readManifest(dir);
	const files = Object.fromEntries(
		Object.entries(manifest.files).map(([name, entry]) => [name, entry.sha256])
	);
	return {
		path: dir,
		tableSet: tableSetOverride ?? manifest.cards?.table_set ?? '',
		files,
		checkpoint: {
			manifest_sha256: manifest.checkpoint.manifest_sha256,
			strategy_sha256: manifest.checkpoint.strategy_sha256
		},
		manifest
	};
}

function cacheDir(): string {
	return join(tmpdir(), 'rivermind-synthetic-bundle-cache-v1');
}

function ensureCachedSynthetic(
	abstraction: string,
	depths: readonly number[],
	seed: number
): string {
	const key = `${abstraction}-${depths.join('_')}-s${seed}`;
	const target = join(cacheDir(), key);
	if (existsSync(join(target, 'manifest.json'))) return target;
	mkdirSync(cacheDir(), { recursive: true });
	const staging = `${target}.tmp-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2)}`;
	const binary = botsReferenceBinary();
	const args = [
		'synthetic',
		staging,
		'--abstraction',
		abstraction,
		'--depths',
		depths.join(','),
		'--seed',
		String(seed)
	];
	const res = spawnSync(binary, args, { stdio: 'inherit' });
	if (res.status !== 0) {
		rmSync(staging, { recursive: true, force: true });
		throw new Error(`bots-reference ${args.join(' ')} failed with status ${res.status}`);
	}
	try {
		renameSync(staging, target);
	} catch {
		// Another worker populated `target` first.
		rmSync(staging, { recursive: true, force: true });
	}
	return target;
}

/** Generate a synthetic format 1 or 2 serving bundle into `dir` using Rust's `bots-reference`. */
export function writeSyntheticBundle(
	dir: string,
	{
		abstraction = 'hu-m1',
		depths = abstraction.startsWith('hu-') ? [50, 100] : [50],
		seed = 0
	}: { abstraction?: string; depths?: readonly number[]; seed?: number } = {}
): TestBundle {
	const cached = ensureCachedSynthetic(abstraction, depths, seed);
	rmSync(dir, { recursive: true, force: true });
	mkdirSync(dirname(dir), { recursive: true });
	cpSync(cached, dir, { recursive: true });
	return bundleFromDir(dir);
}

/** Generate a synthetic legacy `9max-o1` early-seat bundle on top of `sixDir` via Rust `bots-reference`. */
export function writeSyntheticNineBundle(
	dir: string,
	sixDir: string,
	{ seed = 0 }: { seed?: number } = {}
): TestBundle {
	rmSync(dir, { recursive: true, force: true });
	mkdirSync(dirname(dir), { recursive: true });
	const binary = botsReferenceBinary();
	const args = ['synthetic-nine', dir, sixDir, '--seed', String(seed)];
	const res = spawnSync(binary, args, { stdio: 'inherit' });
	if (res.status !== 0) {
		throw new Error(`bots-reference ${args.join(' ')} failed with status ${res.status}`);
	}
	const sixManifest = readManifest(sixDir);
	return bundleFromDir(dir, sixManifest.cards?.table_set ?? '');
}

function seatsForAbstraction(abstraction: string): number {
	if (abstraction.startsWith('hu-')) return 2;
	if (abstraction.startsWith('6max-')) return 6;
	if (abstraction.startsWith('9max-')) return 9;
	throw new Error(`unknown abstraction ${abstraction}`);
}

/**
 * Write a synthetic champion under `<models>/<name>/bundle` and update `<models>/champions.json`.
 */
export function writeChampion(
	models: string,
	{
		name = 'test-champion',
		abstraction = 'hu-m1',
		depths = abstraction.startsWith('hu-') ? [50, 100] : [50],
		seed = 0,
		medium = false,
		others = []
	}: {
		name?: string;
		abstraction?: string;
		depths?: readonly number[];
		seed?: number;
		medium?: boolean;
		others?: readonly Champion[];
	} = {}
): { champion: Champion; registry: ChampionRegistry; bundle: TestBundle } {
	const seats = seatsForAbstraction(abstraction);
	const format = seats === 2 ? 'heads-up' : seats === 6 ? '6-max' : '9-max';
	const bundle = writeSyntheticBundle(join(models, name, 'bundle'), {
		abstraction,
		depths,
		seed
	});
	const result = (opponent: string, bb: number, lo: number, hi: number) => ({
		opponent,
		name: opponent === 'champion' ? 'older-champion' : null,
		stack_bb: 100,
		hands: 40_000,
		bb_per_100: bb,
		ci95: [lo, hi] as [number, number],
		gate: true
	});
	const champion: Champion = {
		format,
		seats,
		name,
		abstraction,
		iterations: 1_000,
		promoted: '2026-11-21',
		replaced: 'older-champion',
		checkpoint: {
			manifest_sha256: bundle.checkpoint.manifest_sha256,
			files: { 'regrets.npy': 'e'.repeat(64), 'strategy.npy': bundle.checkpoint.strategy_sha256 }
		},
		bundle: { levels: 255, table_set: bundle.tableSet, files: bundle.files },
		evaluations: [
			{
				candidate: 'bundle',
				report: `evaluations/${name}-served`,
				deals: 20_000,
				seed: 0,
				blinds: [50, 100],
				evaluated_at: '0'.repeat(40),
				results: [
					result('heuristic', 58.79, 50.09, 67.48),
					result('calling_station', 224.92, 208.64, 241.2),
					{ ...result('random', 209.67, 188.65, 230.68), gate: false },
					result('champion', 21.14, 10.45, 31.84)
				]
			}
		]
	};
	if (medium) {
		champion.levels = {
			medium: {
				share: 0.5,
				recorded: '2026-11-23',
				evaluation: {
					candidate: 'medium',
					report: `evaluations/${name}-medium`,
					deals: 20_000,
					seed: 0,
					blinds: [50, 100],
					evaluated_at: '0'.repeat(40),
					results: [
						{ ...result('heuristic', 29.4, 20.1, 38.7), gate: false },
						{ ...result('calling_station', 190.2, 172.5, 207.9), gate: false },
						{ ...result('random', 180.0, 160.0, 200.0), gate: false },
						{ ...result('hard', -30.5, -41.2, -19.8), name, gate: false },
						{ ...result('heuristic', 20.0, 12.0, 28.0), stack_bb: 40, gate: false }
					]
				}
			}
		};
	}
	const registry: ChampionRegistry = {
		format: 1,
		kind: REGISTRY_KIND,
		champions: [...others, champion]
	};
	writeFileSync(join(models, 'champions.json'), JSON.stringify(registry, null, 2));
	return { champion, registry, bundle };
}

/**
 * Write a synthetic legacy `9max-o1` nine-seat champion on top of `six` under
 * `<models>/<name>/bundle` and update `<models>/champions.json`.
 */
export function writeNineChampion(
	models: string,
	six: Champion,
	{
		name = 'test-nine',
		medium = false,
		others = [],
		seed = 7
	}: { name?: string; medium?: boolean; others?: readonly Champion[]; seed?: number } = {}
): { champion: Champion; registry: ChampionRegistry; bundle: TestBundle } {
	const dir = join(models, name, 'bundle');
	const sixDir = join(models, six.name, 'bundle');
	const bundle = writeSyntheticNineBundle(dir, sixDir, { seed });
	const result = (opponent: string, bb: number, lo: number, hi: number) => ({
		opponent,
		name: null,
		stack_bb: 100,
		hands: 180_000,
		bb_per_100: bb,
		ci95: [lo, hi] as [number, number],
		gate: true
	});
	const champion: Champion = {
		format: '9-max',
		seats: 9,
		name,
		abstraction: '9max-o1',
		iterations: 1_000,
		promoted: '2026-11-24',
		replaced: null,
		builds_on: six.name,
		checkpoint: {
			manifest_sha256: bundle.checkpoint.manifest_sha256,
			files: { 'regrets.npy': 'e'.repeat(64), 'strategy.npy': bundle.checkpoint.strategy_sha256 }
		},
		bundle: { levels: 255, table_set: six.bundle.table_set, files: bundle.files },
		evaluations: [
			{
				candidate: 'bundle',
				report: `evaluations/${name}-served`,
				deals: 20_000,
				seed: 0,
				blinds: [50, 100],
				evaluated_at: '0'.repeat(40),
				results: [
					result('heuristic', 15.2, 9.1, 21.3),
					result('calling_station', 610.4, 560.2, 660.6)
				]
			}
		]
	};
	if (medium) {
		champion.levels = {
			medium: {
				share: 0.5,
				recorded: '2026-11-24',
				evaluation: {
					candidate: 'medium',
					report: `evaluations/${name}-medium`,
					deals: 20_000,
					seed: 0,
					blinds: [50, 100],
					evaluated_at: '0'.repeat(40),
					results: [
						{ ...result('heuristic', 7.6, 3.5, 11.7), gate: false },
						{ ...result('calling_station', 760.1, 712.0, 808.2), gate: false },
						{ ...result('hard', -5.1, -9.6, -0.6), name, gate: false }
					]
				}
			}
		};
	}
	const registry: ChampionRegistry = {
		format: 1,
		kind: REGISTRY_KIND,
		champions: [...others, champion]
	};
	writeFileSync(join(models, 'champions.json'), JSON.stringify(registry, null, 2));
	return { champion, registry, bundle };
}
