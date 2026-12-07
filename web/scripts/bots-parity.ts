// Differential test of the Node-to-Rust (`rivermind-node`) bot wrappers against
// Rust's `bots-reference` (P4B.6, P9.3c, P17.1, D-32(4)). Checks with the same
// deals and MT19937 seeds that the Node N-API boundary (`NativeSimpleBotPolicy`,
// `NativeTournamentBot`, `SearchPolicy`) produces byte-identical hand records,
// matching probabilities (to within 1e-9), and identical statistics across:
//
//   1. All 6 simple bots on fuzz deals across 2–9 seats;
//   2. Heads-up v1 (`hu-m1`) blueprint, Medium, and real-time search;
//   3. Multiway v1 (`6max-s1`) blueprint and Medium;
//   4. Legacy 9-seat (`9max-o1`) blueprint and Medium;
//   5. Playtest-hardened v2 abstractions (`hu-m2`, `6max-s2`, native `9max-s2`).
//
//   node scripts/bots-parity.ts [--hands 250] [--seats 2-9] [--seed 0]
//     [--bundle <dir>] [--decisions 2000]
//     [--multiway-bundle <dir>] [--multiway-decisions 2000]
//     [--nine-model <dir>] [--nine-decisions 2000]
//     [--search-decisions 300] [--search-settings '{"iterations":100,...}']

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { NativeTournamentBot } from '../src/lib/server/bots/champions.ts';
import { nativeSearch, requireNativeBot } from '../src/lib/server/bots/native.ts';
import {
	asTrainedPolicy,
	largestDifference,
	replayLine,
	replayMediumLine,
	replaySearchLine,
	simpleBots,
	type AsyncTrainedPolicy
} from '../src/lib/server/bots/parity.ts';
import type { Policy } from '../src/lib/server/bots/rng.ts';
import { SearchPolicy } from '../src/lib/server/bots/search.ts';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const argv = process.argv.slice(2);
const { values } = parseArgs({
	args: argv[0] === '--' ? argv.slice(1) : argv,
	options: {
		hands: { type: 'string', default: '250' },
		seats: { type: 'string', default: '2-9' },
		seed: { type: 'string', default: '0' },
		bundle: { type: 'string' },
		decisions: { type: 'string', default: '2000' },
		'multiway-bundle': { type: 'string' },
		'multiway-decisions': { type: 'string', default: '2000' },
		'nine-model': { type: 'string' },
		'nine-decisions': { type: 'string', default: '2000' },
		'search-decisions': { type: 'string', default: '300' },
		'search-settings': {
			type: 'string',
			default: '{"iterations":100,"turn":true,"turnIterations":20}'
		}
	}
});
const TOLERANCE = 1e-9;

function fail(message: string): never {
	console.error(`bots parity FAILED: ${message}`);
	process.exit(1);
}

function referenceBinary(): string {
	const named = process.env.RIVERMIND_BOTS_REFERENCE;
	if (named) return named;
	const crates = resolve(root, 'crates');
	const built = resolve(crates, 'target', 'release', 'bots-reference');
	if (existsSync(built)) return built;
	const homeCargo = join(homedir(), '.cargo', 'bin', 'cargo');
	const cargo = process.env.CARGO ?? (existsSync(homeCargo) ? homeCargo : 'cargo');
	const build = spawnSync(
		cargo,
		['build', '--locked', '--release', '--quiet', '--bin', 'bots-reference'],
		{
			cwd: crates,
			stdio: ['ignore', 'inherit', 'inherit'],
			env: { ...process.env, PATH: `${dirname(homeCargo)}:${process.env.PATH ?? ''}` }
		}
	);
	if (build.error || build.status !== 0) {
		fail(`cargo could not build bots-reference in ${crates}: ${build.error ?? build.status}`);
	}
	return built;
}

const binary = referenceBinary();
const addon = requireNativeBot();

function reference(args: string[]) {
	const child = spawn(binary, args, { cwd: root, stdio: ['ignore', 'pipe', 'inherit'] });
	const exited = new Promise<void>((resolveExit, reject) => {
		child.on('error', reject);
		child.on('close', (code) =>
			code === 0
				? resolveExit()
				: reject(new Error(`bots-reference ${args[0]} exited with ${code}`))
		);
	});
	return { child, exited };
}

async function collectLines(args: string[]): Promise<[string, string][]> {
	const { child, exited } = reference(args);
	const out: [string, string][] = [];
	for await (const line of createInterface({ input: child.stdout, crlfDelay: Infinity })) {
		const fields = line.split('\t');
		if (fields.length !== 2) fail(`${args[0]} line ${out.length + 1} does not have two fields`);
		out.push([fields[0], fields[1]]);
	}
	await exited;
	if (out.length === 0) fail(`the reference wrote no ${args[0]} lines`);
	return out;
}

function readManifest(dir: string) {
	return JSON.parse(readFileSync(join(dir, 'manifest.json'), 'utf8')) as {
		abstraction: string;
		seats?: number;
		cards?: { table_set: string };
		checkpoint: { path?: string; iteration?: number };
		game?: { trees?: { depth: number }[] };
	};
}

function seatsForAbstraction(name: string): number {
	if (name.startsWith('hu-')) return 2;
	if (name.startsWith('6max-')) return 6;
	if (name.startsWith('9max-')) return 9;
	return 6;
}

const started = performance.now();
const report: Record<string, unknown> = {};
const seed = values.seed;
let blueprintReport: Record<string, unknown> = {};
let mediumReport: Record<string, unknown> = {};

const bots = simpleBots(addon);

async function checkBlueprint(
	label: string,
	args: string[],
	blueprint: AsyncTrainedPolicy & Policy
): Promise<number> {
	const withBlueprint = { ...bots, blueprint };
	let decisions = 0;
	let largest = 0;
	let exact = true;
	const rows = await collectLines(args);
	for (const [idx, [metaText, record]] of rows.entries()) {
		const n = idx + 1;
		const meta = JSON.parse(metaText);
		const result = await replayLine(meta, JSON.parse(record), withBlueprint, blueprint);
		const gap = largestDifference(result.probabilities, meta.probabilities);
		if (gap === null || gap > TOLERANCE) {
			fail(
				`${label} line ${n}: probabilities differ (${gap}):\n  reference: ${JSON.stringify(meta.probabilities)}\n  node:      ${JSON.stringify(result.probabilities)}`
			);
		}
		if (JSON.stringify(result.probabilities) !== JSON.stringify(meta.probabilities)) exact = false;
		largest = Math.max(largest, gap);
		if (JSON.stringify(result.stats) !== JSON.stringify(meta.stats)) {
			fail(
				`${label} line ${n}: statistics differ:\n  reference: ${JSON.stringify(meta.stats)}\n  node:      ${JSON.stringify(result.stats)}`
			);
		}
		if (result.record !== record) {
			fail(`${label} line ${n} differs:\n  reference: ${record}\n  node:      ${result.record}`);
		}
		decisions += result.probabilities.length;
	}
	blueprintReport = {
		decisions,
		largest_difference: largest,
		identical: exact,
		stats: blueprint.stats
	};
	return rows.length;
}

async function checkMedium(
	label: string,
	args: string[],
	mixed: AsyncTrainedPolicy & Policy,
	opponent: AsyncTrainedPolicy & Policy
): Promise<number> {
	const withMedium = { ...bots, blueprint: opponent, medium: mixed };
	let decisions = 0;
	const rows = await collectLines(args);
	for (const [idx, [metaText, record]] of rows.entries()) {
		const n = idx + 1;
		const meta = JSON.parse(metaText);
		const result = await replayMediumLine(meta, JSON.parse(record), withMedium, mixed, opponent);
		if (JSON.stringify(result.strong) !== JSON.stringify(meta.strong)) {
			fail(
				`${label} line ${n}: the bots chosen differ:\n  reference: ${JSON.stringify(meta.strong)}\n  node:      ${JSON.stringify(result.strong)}`
			);
		}
		const gap = largestDifference(result.probabilities, meta.probabilities);
		if (gap === null || gap > TOLERANCE) {
			fail(`${label} line ${n}: probabilities differ (${gap})`);
		}
		if (JSON.stringify(result.stats) !== JSON.stringify(meta.stats)) {
			fail(
				`${label} line ${n}: statistics differ:\n  reference: ${JSON.stringify(meta.stats)}\n  node:      ${JSON.stringify(result.stats)}`
			);
		}
		if (result.record !== record) {
			fail(`${label} line ${n} differs:\n  reference: ${record}\n  node:      ${result.record}`);
		}
		decisions += result.strong.length;
	}
	mediumReport = { decisions, stats: mixed.stats };
	return rows.length;
}

// 1. Simple bots on the fuzz deals.
const policyRows = await collectLines([
	'policies',
	'--hands',
	values.hands,
	'--seats',
	values.seats,
	'--seed',
	seed
]);
for (const [idx, [meta, record]] of policyRows.entries()) {
	const result = await replayLine(JSON.parse(meta), JSON.parse(record), bots);
	if (result.record !== record) {
		fail(
			`policies line ${idx + 1} (${meta}) differs:\n  reference: ${record}\n  node:      ${result.record}`
		);
	}
}
report.policy_hands = policyRows.length;

// 2. Heads-up blueprint, Medium, and search on a real or synthetic bundle.
let scratch: string | null = null;
let bundlePath = values.bundle;
if (bundlePath === undefined) {
	scratch = mkdtempSync(join(tmpdir(), 'rivermind-bundle-'));
	bundlePath = join(scratch, 'synthetic');
	await reference(['synthetic', bundlePath, '--seed', seed]).exited;
}
bundlePath = resolve(bundlePath);
try {
	const loadStarted = performance.now();
	const manifest = readManifest(bundlePath);
	const blueprint = asTrainedPolicy(
		'blueprint',
		new NativeTournamentBot({ kind: 'hard', heads: bundlePath }, { addon })
	);
	report.bundle = {
		path: values.bundle ?? 'synthetic',
		checkpoint: manifest.checkpoint.path ?? 'synthetic',
		iteration: manifest.checkpoint.iteration ?? null,
		table_set: manifest.cards?.table_set ?? null,
		load_seconds: Math.round((performance.now() - loadStarted) / 100) / 10
	};
	report.blueprint_hands = await checkBlueprint(
		'blueprint',
		['blueprint', bundlePath, '--decisions', values.decisions, '--seed', seed],
		blueprint
	);
	report.blueprint = blueprintReport;

	const mediumBot = asTrainedPolicy(
		'medium',
		new NativeTournamentBot({ kind: 'medium', heads: bundlePath }, { addon })
	);
	const opponent = asTrainedPolicy(
		'blueprint',
		new NativeTournamentBot({ kind: 'hard', heads: bundlePath }, { addon })
	);
	report.medium_hands = await checkMedium(
		'medium',
		['medium', bundlePath, '--decisions', values.decisions, '--seed', seed],
		mediumBot,
		opponent
	);
	report.medium = mediumReport;

	if (nativeSearch() === null) {
		fail('nativeSearch() returned null; rivermind.node must expose search*');
	}
	const settings = JSON.parse(values['search-settings']);
	const search = new SearchPolicy(bundlePath, settings);
	const searchOpponent = asTrainedPolicy(
		'blueprint',
		new NativeTournamentBot({ kind: 'hard', heads: bundlePath }, { addon })
	);
	let searchDecisions = 0;
	const searchRows = await collectLines([
		'search',
		bundlePath,
		'--settings',
		values['search-settings'],
		'--decisions',
		values['search-decisions'],
		'--seed',
		seed
	]);
	for (const [idx, [metaText, record]] of searchRows.entries()) {
		const meta = JSON.parse(metaText);
		const result = await replaySearchLine(meta, JSON.parse(record), bots, search, searchOpponent);
		if (JSON.stringify(result.probabilities) !== JSON.stringify(meta.probabilities)) {
			fail(
				`search line ${idx + 1}: probabilities differ:\n  reference: ${JSON.stringify(meta.probabilities)}\n  node:      ${JSON.stringify(result.probabilities)}`
			);
		}
		if (JSON.stringify(result.stats) !== JSON.stringify(meta.stats)) {
			fail(
				`search line ${idx + 1}: statistics differ:\n  reference: ${JSON.stringify(meta.stats)}\n  node:      ${JSON.stringify(result.stats)}`
			);
		}
		if (result.record !== record) {
			fail(
				`search line ${idx + 1} differs:\n  reference: ${record}\n  node:      ${result.record}`
			);
		}
		searchDecisions += result.probabilities.length;
	}
	report.search_hands = searchRows.length;
	const searched = (search.stats.searched ?? 0) + (search.stats.turn_searched ?? 0);
	report.search = {
		decisions: searchDecisions,
		searched,
		settings: search.describe(),
		stats: search.stats
	};
} finally {
	if (scratch) rmSync(scratch, { recursive: true, force: true });
}

// 3. Multiway blueprint, Medium, and legacy nine-seat model.
let multiwayScratch: string | null = null;
let multiwayPath = values['multiway-bundle'];
if (multiwayPath === undefined) {
	multiwayScratch = mkdtempSync(join(tmpdir(), 'rivermind-bundle-'));
	multiwayPath = join(multiwayScratch, 'synthetic');
	await reference([
		'synthetic',
		multiwayPath,
		'--seed',
		seed,
		'--abstraction',
		'6max-s1',
		'--depths',
		'50'
	]).exited;
}
multiwayPath = resolve(multiwayPath);
try {
	const loadStarted = performance.now();
	const manifest = readManifest(multiwayPath);
	const seats = manifest.seats ?? seatsForAbstraction(manifest.abstraction);
	const slot = seats === 9 ? 'nine' : 'multi';
	report.multiway_bundle = {
		path: values['multiway-bundle'] ?? 'synthetic',
		abstraction: manifest.abstraction,
		seats,
		depths: manifest.game?.trees?.map((t) => t.depth) ?? [],
		table_set: manifest.cards?.table_set ?? null,
		load_seconds: Math.round((performance.now() - loadStarted) / 100) / 10
	};
	const multiBp = asTrainedPolicy(
		'blueprint',
		new NativeTournamentBot({ kind: 'hard', [slot]: multiwayPath }, { addon })
	);
	report.multiway_hands = await checkBlueprint(
		'multiway',
		['multiway', multiwayPath, '--decisions', values['multiway-decisions'], '--seed', seed],
		multiBp
	);
	report.multiway = blueprintReport;

	report.multiway_medium_hands = await checkMedium(
		'multiway medium',
		['medium', multiwayPath, '--decisions', values['multiway-decisions'], '--seed', seed],
		asTrainedPolicy(
			'medium',
			new NativeTournamentBot({ kind: 'medium', [slot]: multiwayPath }, { addon })
		),
		asTrainedPolicy(
			'blueprint',
			new NativeTournamentBot({ kind: 'hard', [slot]: multiwayPath }, { addon })
		)
	);
	report.multiway_medium = mediumReport;

	if (seats !== 6) {
		if (values['nine-model'] !== undefined) fail('--nine-model needs a six-seat --multiway-bundle');
		report.nine_model = { path: 'none: the multiway bundle seats ' + seats };
	} else {
		let ninePath = values['nine-model'];
		if (ninePath === undefined) {
			ninePath = join(multiwayScratch ?? mkdtempSync(join(tmpdir(), 'rivermind-nine-')), 'nine');
			await reference(['synthetic-nine', ninePath, multiwayPath, '--seed', seed]).exited;
		}
		ninePath = resolve(ninePath);
		const nineManifest = readManifest(ninePath);
		report.nine_model = {
			path: values['nine-model'] ?? 'synthetic',
			iteration: nineManifest.checkpoint.iteration ?? null
		};
		report.nine_hands = await checkBlueprint(
			'nine',
			['nine', ninePath, '--decisions', values['nine-decisions'], '--seed', seed],
			asTrainedPolicy(
				'blueprint',
				new NativeTournamentBot({ kind: 'hard', nine: ninePath, nineBase: multiwayPath }, { addon })
			)
		);
		report.nine = blueprintReport;
		report.nine_medium_hands = await checkMedium(
			'nine medium',
			['nine', ninePath, '--medium', '--decisions', values['nine-decisions'], '--seed', seed],
			asTrainedPolicy(
				'medium',
				new NativeTournamentBot(
					{ kind: 'medium', nine: ninePath, nineBase: multiwayPath },
					{ addon }
				)
			),
			asTrainedPolicy(
				'blueprint',
				new NativeTournamentBot({ kind: 'hard', nine: ninePath, nineBase: multiwayPath }, { addon })
			)
		);
		report.nine_medium = mediumReport;
	}
} finally {
	if (multiwayScratch) rmSync(multiwayScratch, { recursive: true, force: true });
}

// 4. Playtest-hardened v2 abstractions (P9.13): hu-m2 (50/100/200 bb), 6max-s2, and native 9max-s2.
if (
	values.bundle === undefined &&
	values['multiway-bundle'] === undefined &&
	values['nine-model'] === undefined
) {
	const v2Scratch = mkdtempSync(join(tmpdir(), 'rivermind-v2-'));
	try {
		const hu2Path = join(v2Scratch, 'hu-m2');
		await reference([
			'synthetic',
			hu2Path,
			'--seed',
			seed,
			'--abstraction',
			'hu-m2',
			'--depths',
			'50,100,200'
		]).exited;
		report.hu_m2_hands = await checkBlueprint(
			'hu-m2',
			['blueprint', hu2Path, '--decisions', values.decisions, '--seed', seed],
			asTrainedPolicy(
				'blueprint',
				new NativeTournamentBot({ kind: 'hard', heads: hu2Path }, { addon })
			)
		);
		report.hu_m2 = blueprintReport;

		const six2Path = join(v2Scratch, '6max-s2');
		await reference([
			'synthetic',
			six2Path,
			'--seed',
			seed,
			'--abstraction',
			'6max-s2',
			'--depths',
			'50'
		]).exited;
		report.six_max_s2_hands = await checkBlueprint(
			'6max-s2',
			['multiway', six2Path, '--decisions', values['multiway-decisions'], '--seed', seed],
			asTrainedPolicy(
				'blueprint',
				new NativeTournamentBot({ kind: 'hard', multi: six2Path }, { addon })
			)
		);
		report.six_max_s2 = blueprintReport;

		const nine2Path = join(v2Scratch, '9max-s2');
		await reference([
			'synthetic',
			nine2Path,
			'--seed',
			seed,
			'--abstraction',
			'9max-s2',
			'--depths',
			'50'
		]).exited;
		report.nine_max_s2_hands = await checkBlueprint(
			'9max-s2',
			['multiway', nine2Path, '--decisions', values['nine-decisions'], '--seed', seed],
			asTrainedPolicy(
				'blueprint',
				new NativeTournamentBot({ kind: 'hard', nine: nine2Path }, { addon })
			)
		);
		report.nine_max_s2 = blueprintReport;
	} finally {
		rmSync(v2Scratch, { recursive: true, force: true });
	}
}
report.seconds = Math.round((performance.now() - started) / 100) / 10;
console.log(JSON.stringify({ parity: 'ok', ...report }, null, 2));
