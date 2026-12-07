// RiverMind Hard with real-time search (P5.8): a heads-up champion whose
// registry extract records a search level (`blueprint level`, only once it
// passed the raised gate) plays its heads-up hands through the searching bot
// in the Rust addon, with the recorded settings and a serving time limit,
// and refuses to open one that would play anything else. Hands of three or
// more stay the blueprints'. CI's web job sets RIVERMIND_NATIVE; without it
// only the settings conversion is checked. The bundle is `bots-reference
// synthetic`'s, as in search.spec.ts.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { Action, apply, handConfig, isOver, startHand } from '../engine/state.ts';
import { deal } from '../engine/testing.ts';
import { seatView } from '../engine/view.ts';
import { describeChampion, describeSearch, loadTrained } from '../api/runtime.ts';
import { ManualClock } from '../table/clock.ts';
import { TableRunner, runnerOptions } from '../table/runner.ts';
import { Table, tableConfig } from '../table/table.ts';
import { loadBundle } from './bundle.ts';
import {
	bundlePath,
	championFor,
	ChampionPolicy,
	HARD,
	isMultiwaySearchLevel,
	MULTIWAY_SEARCH_TIME_LIMIT_MS,
	multiwaySearchSettingsOf,
	NativeHardTablePolicy,
	openMultiwaySearch,
	openSearch,
	REGISTRY,
	REGISTRY_KIND,
	SEARCH_TIME_LIMIT_MS,
	SearchingTablePolicy,
	searchSettingsOf,
	TablePolicy,
	type Champion,
	type ChampionMultiwaySearch,
	type ChampionSearch,
	type RecordedMultiwaySearchSettings,
	type RecordedSearchSettings
} from './champions.ts';
import { PythonRandom } from './mt.ts';
import { MultiwaySearchPolicy, SearchPolicy, type SearchSettings } from './search.ts';

const river: RecordedSearchSettings = {
	iterations: 400,
	floor: 0.002,
	river_sizes: 'search-river'
};
const turn: RecordedSearchSettings = {
	...river,
	turn: {
		iterations: 100,
		rivers_per_iteration: 3,
		turn_sizes: 'search-turn',
		continuations: 4,
		bias: 5,
		carry: 'both'
	}
};

describe('the recorded settings as the addon takes them', () => {
	it('names every setting the addon can be told, with the time limit', () => {
		expect(searchSettingsOf(river, 2000)).toEqual({
			iterations: 400,
			timeLimitMs: 2000,
			turn: false
		});
		expect(searchSettingsOf({ ...river, safety: 'maxmargin' }, 2000)).toEqual({
			iterations: 400,
			timeLimitMs: 2000,
			safety: 'maxmargin',
			turn: false
		});
		expect(searchSettingsOf(turn, null)).toEqual({
			iterations: 400,
			turn: true,
			turnIterations: 100,
			riversPerIteration: 3,
			carry: 'both',
			turnSizes: 'search-turn'
		});
		expect(searchSettingsOf({ ...turn, safety: 'resolve' }, null)).toEqual({
			iterations: 400,
			safety: 'resolve',
			turn: true,
			turnIterations: 100,
			riversPerIteration: 3,
			carry: 'both',
			turnSizes: 'search-turn'
		});
	});

	it('maps P9.14 recorded multiway search settings with the 1500 ms serving budget', () => {
		const recorded: RecordedMultiwaySearchSettings = {
			hu_river_iterations: 150,
			hu_turn_iterations: 36,
			hu_turn_rivers: 2,
			multiway_iterations: 1600,
			preflop_shove_iterations: 2000,
			turn: false,
			flop: false,
			preflop_unequal: true,
			floor: 0.002,
			unequal_stack_threshold: 0.25,
			continuation_biases: 4,
			bias_scale: 5.0
		};
		expect(MULTIWAY_SEARCH_TIME_LIMIT_MS).toBe(1500);
		expect(MULTIWAY_SEARCH_TIME_LIMIT_MS).toBeLessThanOrEqual(SEARCH_TIME_LIMIT_MS);
		expect(multiwaySearchSettingsOf(recorded, MULTIWAY_SEARCH_TIME_LIMIT_MS)).toEqual({
			huRiverIterations: 150,
			huTurnIterations: 36,
			huTurnRivers: 2,
			multiwayIterations: 1600,
			preflopShoveIterations: 2000,
			turn: false,
			flop: false,
			preflopUnequal: true,
			floor: 0.002,
			unequalStackThreshold: 0.25,
			timeLimitMs: 1500
		});
		expect(multiwaySearchSettingsOf(recorded, null)).not.toHaveProperty('timeLimitMs');
	});
});

describe.runIf(process.env.RIVERMIND_NATIVE)('RiverMind Hard searching through the addon', () => {
	let models: string;
	let path: string;
	let champion: Champion;
	const quiet = { info: () => {}, warn: () => {}, error: () => {} };
	const logged: string[] = [];
	const log = {
		info: (m: string) => void logged.push(m),
		warn: (m: string) => void logged.push(m),
		error: (m: string) => void logged.push(m)
	};

	/** A bot opened with `settings` as given, whose description is what a report of it records. */
	const makeBot = (settings: SearchSettings) => new SearchPolicy(path, settings);

	function level(
		settings: RecordedSearchSettings,
		kind: ChampionSearch['level'] = 'search'
	): ChampionSearch {
		return {
			level: kind,
			settings,
			recorded: '2026-12-02',
			evaluation: {
				candidate: 'bundle',
				report: 'evaluations/synthetic-search',
				deals: 20_000,
				seed: 0,
				blinds: [50, 100],
				evaluated_at: '0'.repeat(40),
				results: [
					{
						opponent: 'heuristic',
						name: null,
						stack_bb: 100,
						hands: 40_000,
						bb_per_100: 60,
						ci95: [50, 70],
						gate: true
					},
					{
						opponent: 'calling_station',
						name: null,
						stack_bb: 100,
						hands: 40_000,
						bb_per_100: 220,
						ci95: [200, 240],
						gate: true
					},
					{
						opponent: 'blueprint',
						name: 'synthetic',
						stack_bb: 100,
						hands: 40_000,
						bb_per_100: 9,
						ci95: [3, 15],
						gate: true
					}
				]
			},
			lbr: {
				report: 'evaluations/synthetic-search-lbr',
				lbr_bb_per_100: 100,
				ci95: [90, 110],
				blueprint_lbr_bb_per_100: 126.52,
				blueprint_ci95: [120.41, 132.63]
			}
		};
	}

	beforeAll(() => {
		models = mkdtempSync(join(tmpdir(), 'rivermind-search-level-'));
		path = join(models, 'synthetic', 'bundle');
		mkdirSync(join(models, 'synthetic'));
		let binary = process.env.RIVERMIND_BOTS_REFERENCE;
		if (!binary) {
			const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
			const build = spawnSync(
				'cargo',
				['build', '--locked', '--release', '--quiet', '--bin', 'bots-reference'],
				{ cwd: crates, stdio: ['ignore', 'inherit', 'inherit'] }
			);
			if (build.error || build.status !== 0)
				throw new Error('cargo could not build bots-reference');
			binary = join(crates, 'target', 'release', 'bots-reference');
		}
		const wrote = spawnSync(binary, ['synthetic', path, '--seed', '0'], { stdio: 'inherit' });
		if (wrote.status !== 0) throw new Error('bots-reference could not write a synthetic bundle');
		const manifest = loadBundle(path).manifest;
		champion = {
			format: 'heads-up',
			seats: 2,
			name: 'synthetic',
			abstraction: 'hu-m1',
			iterations: 1_000,
			promoted: '2026-11-21',
			replaced: null,
			checkpoint: {
				manifest_sha256: manifest.checkpoint.manifest_sha256 as string,
				files: { 'strategy.npy': manifest.checkpoint.strategy_sha256 as string }
			},
			bundle: {
				levels: 255,
				table_set: manifest.cards.table_set,
				files: Object.fromEntries(Object.entries(manifest.files).map(([n, f]) => [n, f.sha256]))
			},
			evaluations: []
		};
	}, 600_000);
	afterAll(() => rmSync(models, { recursive: true, force: true }));

	it('opens a bot only with the recorded settings', () => {
		const settings = makeBot({ iterations: 30 }).describe();
		delete settings.time_limit_ms;
		const fine = level(settings as unknown as RecordedSearchSettings);
		const bot = openSearch(path, fine);
		expect(bot.describe()).toMatchObject({ iterations: 30, time_limit_ms: SEARCH_TIME_LIMIT_MS });
		expect(bot.name).toBe(HARD);
		const other = level({ ...fine.settings, floor: 0.01 });
		expect(() => openSearch(path, other)).toThrow(/not the recorded/);
		const turned = makeBot({ iterations: 30, turn: true, turnIterations: 10 }).describe();
		delete turned.time_limit_ms;
		expect(
			openSearch(path, level(turned as unknown as RecordedSearchSettings, 'turn-search')).settings
		).toMatchObject({
			turn: true,
			turnIterations: 10
		});
		const safeRiver = makeBot({ iterations: 30, safety: 'maxmargin' }).describe();
		delete safeRiver.time_limit_ms;
		const safeBot = openSearch(
			path,
			level(safeRiver as unknown as RecordedSearchSettings, 'search-maxmargin')
		);
		expect(safeBot.describe()).toMatchObject({
			iterations: 30,
			safety: 'maxmargin',
			time_limit_ms: SEARCH_TIME_LIMIT_MS
		});
		const safeTurn = makeBot({
			iterations: 30,
			safety: 'resolve',
			turn: true,
			turnIterations: 10
		}).describe();
		delete safeTurn.time_limit_ms;
		expect(
			openSearch(
				path,
				level(safeTurn as unknown as RecordedSearchSettings, 'turn-search-resolve')
			).describe()
		).toMatchObject({
			iterations: 30,
			safety: 'resolve',
			turn: { iterations: 10 }
		});
		const safeFlop = makeBot({
			iterations: 30,
			safety: 'maxmargin',
			turn: true,
			turnIterations: 10,
			flop: true,
			flopIterations: 10,
			runoutsPerIteration: 2,
			flopRunoutPool: 12
		}).describe();
		delete safeFlop.time_limit_ms;
		expect(
			openSearch(
				path,
				level(safeFlop as unknown as RecordedSearchSettings, 'flop-search-maxmargin')
			).describe()
		).toMatchObject({
			iterations: 30,
			safety: 'maxmargin',
			turn: { iterations: 10 },
			flop: { iterations: 10, runouts_per_iteration: 2, runout_pool: 12 }
		});
	});

	it('searches heads-up hands at each table with a memory of its own', async () => {
		const settings = makeBot({ iterations: 30 }).describe();
		delete settings.time_limit_ms;
		const search = openSearch(path, level(settings as unknown as RecordedSearchSettings));
		const hard = new ChampionPolicy(champion, loadBundle(path), null, null, search);
		const [one, two] = [hard.forTable(), hard.forTable()] as SearchingTablePolicy[];
		expect(one).toBeInstanceOf(SearchingTablePolicy);
		expect(one.table).toBeInstanceOf(TablePolicy);
		expect(one.search).not.toBe(two.search);
		expect(one.search).not.toBe(search);
		const rng = new PythonRandom(3n);
		const deals = new PythonRandom(4n);
		for (let hand = 0; hand < 20; hand++) {
			const deck = Array.from({ length: 52 }, (_, i) => i);
			for (let i = deck.length - 1; i > 0; i--) {
				const j = deals.below(i + 1);
				[deck[i], deck[j]] = [deck[j], deck[i]];
			}
			let state = startHand(handConfig(50, 100), [10_000, 10_000], hand % 2, { deck });
			while (!isOver(state)) {
				const seat = state.toAct as number;
				const answer = one.act(seatView(state, seat), rng);
				expect(answer).toBeInstanceOf(Promise);
				state = apply(state, (await answer) as Action);
			}
		}
		expect(one.stats.searched).toBeGreaterThan(0);
		expect(one.lastProbabilities).not.toBeNull();
		expect(two.stats.searched ?? 0).toBe(0);
		// Only Python's generator can be handed to the addon.
		const view = seatView(
			startHand(handConfig(50, 100), [10_000, 10_000], 0, { rng: new PythonRandom(1) }),
			0
		);
		expect(() =>
			one.act(view, { random: () => 0.5, below: () => 0, randint: () => 0, choice: (xs) => xs[0] })
		).toThrow(/PythonRandom/);
	}, 120_000);

	it('is what the server plays as Hard once the registry records it, unless turned off', () => {
		const settings = makeBot({}).describe();
		delete settings.time_limit_ms;
		const searching = {
			...champion,
			levels: { search: level(settings as unknown as RecordedSearchSettings) }
		};
		const extract = join(models, 'champions.json');
		const write = (c: Champion) =>
			writeFileSync(extract, JSON.stringify({ format: 1, kind: REGISTRY_KIND, champions: [c] }));
		const env = {
			RIVERMIND_MODELS: models,
			RIVERMIND_CHAMPIONS: extract,
			RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
		};

		write(searching);
		logged.length = 0;
		const found = loadTrained(env, log);
		const hard = found.bots[HARD] as ChampionPolicy;
		expect(hard.search?.describe()).toMatchObject({
			iterations: 400,
			time_limit_ms: SEARCH_TIME_LIMIT_MS
		});
		expect(
			logged.some((m) => m.includes('searches heads-up hands (search, recorded 2026-12-02)'))
		).toBe(true);
		expect(found.trained[HARD].champion).toEqual(describeSearch(searching));
		expect(found.trained[HARD].champion.report).toBe('docs/evaluations/synthetic-search.md');
		expect(found.trained[HARD].champion.results.map((r) => r.label)).toEqual([
			'RiverMind Easy',
			'Calling bot',
			'the same model without search'
		]);

		expect(
			(loadTrained({ ...env, RIVERMIND_SEARCH: 'off' }, quiet).bots[HARD] as ChampionPolicy).search
		).toBeNull();
		// Settings it cannot play: the blueprint alone, with the error logged.
		write({
			...searching,
			levels: { search: level({ ...searching.levels.search.settings, floor: 0.5 }) }
		});
		logged.length = 0;
		const refused = loadTrained(env, log);
		expect((refused.bots[HARD] as ChampionPolicy).search).toBeNull();
		expect(logged.some((m) => m.includes('plays its blueprint alone'))).toBe(true);
		expect(refused.trained[HARD].champion.report).toBeUndefined();
		// No search level, no search.
		write(champion);
		expect((loadTrained(env, quiet).bots[HARD] as ChampionPolicy).search).toBeNull();
	});

	it('wires P9.14 9-max MultiwaySearchPolicy, keeps 3-6 seats on blueprint (D-39), respects RIVERMIND_SEARCH=off, and falls back draw-for-draw on timeout', async () => {
		let binary = process.env.RIVERMIND_BOTS_REFERENCE;
		if (!binary) {
			const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
			binary = join(crates, 'target', 'release', 'bots-reference');
		}
		const sixPath = join(models, 'syn-six', 'bundle');
		const ninePath = join(models, 'syn-nine', 'bundle');
		mkdirSync(join(models, 'syn-six'), { recursive: true });
		mkdirSync(join(models, 'syn-nine'), { recursive: true });
		for (const args of [
			['synthetic', sixPath, '--abstraction', '6max-s2', '--depths', '50', '--seed', '0'],
			['synthetic', ninePath, '--abstraction', '9max-s2', '--depths', '50', '--seed', '0']
		]) {
			const res = spawnSync(binary, args, { stdio: 'inherit' });
			if (res.status !== 0) throw new Error(`bots-reference ${args.join(' ')} failed`);
		}

		const sixManifest = loadBundle(sixPath).manifest;
		const nineManifest = loadBundle(ninePath).manifest;
		const sampleMw = new MultiwaySearchPolicy({
			nine: ninePath,
			settings: {
				huRiverIterations: 24,
				huTurnIterations: 12,
				huTurnRivers: 2,
				multiwayIterations: 80,
				preflopShoveIterations: 80,
				turn: false,
				flop: false,
				preflopUnequal: true,
				floor: 0.002,
				unequalStackThreshold: 0.25
			}
		}).describe();
		delete sampleMw.time_limit_ms;
		delete sampleMw.max_seats;
		delete sampleMw.abstraction;

		const mwLevel: ChampionMultiwaySearch = {
			level: 'multiway-search',
			settings: sampleMw as unknown as RecordedMultiwaySearchSettings,
			recorded: '2026-12-07',
			evaluation: {
				candidate: 'multiway-search',
				report: 'evaluations/9max-s2-s0-12000m-mw-search-10k',
				deals: 10_000,
				seed: 0,
				blinds: [50, 100],
				evaluated_at: '0'.repeat(40),
				results: [
					{
						opponent: 'blueprint',
						name: 'syn-nine',
						stack_bb: 100,
						hands: 90_000,
						bb_per_100: 12.76,
						ci95: [5.78, 19.74],
						gate: true
					},
					{
						opponent: 'heuristic',
						name: null,
						stack_bb: 100,
						hands: 90_000,
						bb_per_100: 81.45,
						ci95: [66.08, 96.82],
						gate: true
					},
					{
						opponent: 'calling_station',
						name: null,
						stack_bb: 100,
						hands: 90_000,
						bb_per_100: 1283.62,
						ci95: [1198.85, 1368.38],
						gate: true
					}
				]
			},
			lbr: {
				report: 'evaluations/9max-s2-s0-12000m-mw-search-lbr',
				lbr_bb_per_100: 40.79,
				ci95: [31.39, 50.19],
				blueprint_lbr_bb_per_100: 47.37,
				blueprint_ci95: [45.26, 49.47]
			}
		};

		// Refuses settings that do not match the recorded evaluation (D-7).
		const opened = openMultiwaySearch({ nine: ninePath }, mwLevel);
		expect(opened.describe()).toMatchObject({
			max_seats: 9,
			abstraction: '9max-s2',
			time_limit_ms: MULTIWAY_SEARCH_TIME_LIMIT_MS
		});
		expect(() =>
			openMultiwaySearch(
				{ nine: ninePath },
				{ ...mwLevel, settings: { ...mwLevel.settings, bias_scale: 9.0 } }
			)
		).toThrow(/not the recorded/);

		const sixChamp: Champion = {
			format: '6-max',
			seats: 6,
			name: 'syn-six',
			abstraction: '6max-s2',
			iterations: 1_000,
			promoted: '2026-12-04',
			replaced: null,
			checkpoint: {
				manifest_sha256: sixManifest.checkpoint.manifest_sha256 as string,
				files: { 'strategy.npy': sixManifest.checkpoint.strategy_sha256 as string }
			},
			bundle: {
				levels: 255,
				table_set: sixManifest.cards.table_set,
				files: Object.fromEntries(Object.entries(sixManifest.files).map(([n, f]) => [n, f.sha256]))
			},
			evaluations: [],
			// Even if a registry had a 6-max multiway-search entry, D-39 keeps 3-6 seats on blueprint alone.
			levels: { search: mwLevel }
		};
		const nineChamp: Champion = {
			format: '9-max',
			seats: 9,
			name: 'syn-nine',
			abstraction: '9max-s2',
			iterations: 1_000,
			promoted: '2026-12-06',
			replaced: null,
			checkpoint: {
				manifest_sha256: nineManifest.checkpoint.manifest_sha256 as string,
				files: { 'strategy.npy': nineManifest.checkpoint.strategy_sha256 as string }
			},
			bundle: {
				levels: 255,
				table_set: nineManifest.cards.table_set,
				files: Object.fromEntries(Object.entries(nineManifest.files).map(([n, f]) => [n, f.sha256]))
			},
			evaluations: [],
			levels: { search: mwLevel }
		};

		const extract = join(models, 'champions-mw.json');
		writeFileSync(
			extract,
			JSON.stringify({ format: 1, kind: REGISTRY_KIND, champions: [champion, sixChamp, nineChamp] })
		);
		const env = {
			RIVERMIND_MODELS: models,
			RIVERMIND_CHAMPIONS: extract,
			RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
		};

		logged.length = 0;
		const found = loadTrained(env, log);
		expect(found.failed).toBeUndefined();
		const hard = found.bots[HARD] as ChampionPolicy;
		expect(hard.unified).toBe(true);
		expect(hard.nineSearch).not.toBeNull();
		expect(hard.nineSearch?.describe()).toMatchObject({
			max_seats: 9,
			time_limit_ms: MULTIWAY_SEARCH_TIME_LIMIT_MS
		});
		expect(
			logged.some((m) =>
				m.includes('searches 7-9 seat hands (multiway-search, recorded 2026-12-07)')
			)
		).toBe(true);
		// D-7: 9-max reports multiway-search evaluation; D-39: 6-max stays on blueprint description!
		expect(found.trained[HARD].champions).toEqual([
			describeChampion(champion, [2]),
			describeChampion(sixChamp, [3, 4, 5, 6]),
			describeSearch(nineChamp, [7, 8, 9])
		]);

		// RIVERMIND_SEARCH=off disables 9-max multiway search and reverts /api/config metadata to blueprint.
		const off = loadTrained({ ...env, RIVERMIND_SEARCH: 'off' }, quiet);
		const hardOff = off.bots[HARD] as ChampionPolicy;
		expect(hardOff.nineSearch).toBeNull();
		expect(off.trained[HARD].champions).toEqual([
			describeChampion(champion, [2]),
			describeChampion(sixChamp, [3, 4, 5, 6]),
			describeChampion(nineChamp, [7, 8, 9])
		]);

		// Verify 3-6 seat unequal-stack spot stays on blueprint (no search), while 9-seat spot searches.
		const tableHard = hard.forTable() as NativeHardTablePolicy;
		expect(tableHard).toBeInstanceOf(NativeHardTablePolicy);
		const sixShove = apply(
			deal([15_000, 15_000, 15_000, 3_500, 15_000, 15_000], 0),
			Action.raiseTo(3_500)
		);
		await tableHard.act(seatView(sixShove, sixShove.toAct!), new PythonRandom(17n));
		expect(tableHard.stats.mw_searched ?? 0).toBe(0);

		const nineShove = apply(
			deal([15_000, 15_000, 15_000, 3_500, 15_000, 15_000, 15_000, 15_000, 15_000], 0),
			Action.raiseTo(3_500)
		);
		const nineView = seatView(nineShove, nineShove.toAct!);
		const t0 = performance.now();
		await tableHard.act(nineView, new PythonRandom(18n));
		expect(performance.now() - t0).toBeLessThan(MULTIWAY_SEARCH_TIME_LIMIT_MS);
		expect(tableHard.nineSearch?.lastSearched).toBe(true);
		expect(tableHard.stats.mw_searched).toBeGreaterThan(0);

		// 0 ms timeout falls back draw-for-draw to the 9-max blueprint (identical action & RNG state).
		const timedOutSearch = openMultiwaySearch({ nine: ninePath }, mwLevel, { timeLimitMs: 0 });
		const bpOnly = hardOff.forTable() as NativeHardTablePolicy;
		const rTimeout = new PythonRandom(99n);
		const rBp = new PythonRandom(99n);
		const actTimeout = await timedOutSearch.act(nineView, rTimeout);
		const actBp = await bpOnly.act(nineView, rBp);
		expect(actTimeout).toEqual(actBp);
		expect(rTimeout.getState()).toEqual(rBp.getState());
		expect(timedOutSearch.stats.timed_out).toBeGreaterThan(0);

		// End-to-end TableRunner play at a 9-seat table completes cleanly within serving budget.
		const table = new Table(tableConfig({ seatCount: 9, smallBlind: 50, bigBlind: 100 }));
		for (let seat = 0; seat < 9; seat++) {
			table.sit(seat, `bot:hard:${seat}`, `RiverMind Hard ${seat + 1}`, 10_000, HARD);
		}
		const runner = new TableRunner(
			't-p914-9max',
			table,
			{ [HARD]: hard },
			runnerOptions({ clock: new ManualClock(), handPause: 0, botDelay: 0, requirePerson: false })
		);
		runner.start();
		await runner.waitUntil((t) => t.handNo >= 2);
		await runner.stop();
	}, 120_000);
});

describe('P9.14 real 9max-s2-s0-12000m model serving', () => {
	const modelsRoot = resolve(import.meta.dirname, '../../../../../artifacts/models');
	const realNine = championFor(REGISTRY, 9);
	const realSix = championFor(REGISTRY, 6);
	const realHu = championFor(REGISTRY, 2);
	const hasModels =
		realHu !== null &&
		realSix !== null &&
		realNine !== null &&
		existsSync(bundlePath(modelsRoot, realHu)) &&
		existsSync(bundlePath(modelsRoot, realSix)) &&
		existsSync(bundlePath(modelsRoot, realNine));
	const hasNative = Boolean(process.env.RIVERMIND_NATIVE);

	it.skipIf(!hasNative || !hasModels)(
		'loads real 9max-s2-s0-12000m multiway-search via loadTrained, keeps 6max-s2 blueprint-only (D-39), and falls back draw-for-draw on timeout',
		async () => {
			expect(isMultiwaySearchLevel(realNine!.levels?.search)).toBe(true);
			const quiet = { info: () => {}, warn: () => {}, error: () => {} };
			const env = {
				RIVERMIND_MODELS: modelsRoot,
				RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
			};
			const found = loadTrained(env, quiet);
			expect(found.failed).toBeUndefined();
			const hard = found.bots[HARD] as ChampionPolicy;
			expect(hard.unified).toBe(true);
			expect(hard.search).not.toBeNull();
			expect(hard.nineSearch).not.toBeNull();
			expect(hard.nineSearch?.describe()).toMatchObject({
				max_seats: 9,
				abstraction: '9max-s2',
				time_limit_ms: MULTIWAY_SEARCH_TIME_LIMIT_MS
			});
			// D-7 & D-39: /api/config reports HU search, 6-max blueprint alone, and 9-max multiway-search.
			expect(found.trained[HARD].champions?.map((c) => [c.name, c.seats, c.report])).toEqual([
				['hu-m2-s0-3500m', [2], 'docs/evaluations/hu-m2-s0-3500m-search-50k.md'],
				['6max-s2-s0-6000m', [3, 4, 5, 6], 'docs/evaluations/6max-s2-s0-6000m-served.md'],
				['9max-s2-s0-12000m', [7, 8, 9], 'docs/evaluations/9max-s2-s0-12000m-mw-search-10k.md']
			]);

			// Real 9-max preflop shove defence: BB holds KK facing UTG 100 bb open-shove.
			const shoveState = apply(
				deal(new Array<number>(9).fill(10_000), 0, { 2: 'Ks Kd', 3: '7c 2d' }),
				Action.raiseTo(10_000)
			);
			let cur = shoveState;
			while (cur.toAct !== 2) cur = apply(cur, Action.fold());
			const bbView = seatView(cur, 2);

			const tableHard = hard.forTable() as NativeHardTablePolicy;
			const started = performance.now();
			const chosen = await tableHard.act(bbView, new PythonRandom(42n));
			const elapsed = performance.now() - started;
			expect(elapsed).toBeLessThan(MULTIWAY_SEARCH_TIME_LIMIT_MS);
			expect(chosen.kind).toBe('call');
			expect(tableHard.nineSearch?.lastSearched).toBe(true);
			expect(tableHard.stats.mw_searched).toBeGreaterThan(0);

			// 0 ms timeout falls back draw-for-draw to the 12B 9-max blueprint.
			const off = loadTrained({ ...env, RIVERMIND_SEARCH: 'off' }, quiet);
			const hardOff = off.bots[HARD] as ChampionPolicy;
			expect(hardOff.search).toBeNull();
			expect(hardOff.nineSearch).toBeNull();
			const bpTable = hardOff.forTable() as NativeHardTablePolicy;
			const mwLevel = realNine!.levels!.search as ChampionMultiwaySearch;
			const zeroBudget = openMultiwaySearch({ nine: bundlePath(modelsRoot, realNine!) }, mwLevel, {
				timeLimitMs: 0
			});
			const r0 = new PythonRandom(77n);
			const r1 = new PythonRandom(77n);
			expect(await zeroBudget.act(bbView, r0)).toEqual(await bpTable.act(bbView, r1));
			expect(r0.getState()).toEqual(r1.getState());
			expect(zeroBudget.stats.timed_out).toBeGreaterThan(0);
		},
		120_000
	);
});
