// RiverMind Hard with real-time search (P5.8): a heads-up champion whose
// registry extract records a search level (`blueprint level`, only once it
// passed the raised gate) plays its heads-up hands through the searching bot
// in the Rust addon, with the recorded settings and a serving time limit,
// and refuses to open one that would play anything else. Hands of three or
// more stay the blueprints'. CI's web job sets RIVERMIND_NATIVE; without it
// only the settings conversion is checked. The bundle is `bots-reference
// synthetic`'s, as in search.spec.ts.

import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { apply, handConfig, isOver, startHand, type Action } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { describeSearch, loadTrained } from '../api/runtime.ts';
import { loadBundle } from './bundle.ts';
import {
	ChampionPolicy,
	HARD,
	openSearch,
	REGISTRY_KIND,
	SEARCH_TIME_LIMIT_MS,
	SearchingTablePolicy,
	searchSettingsOf,
	TablePolicy,
	type Champion,
	type ChampionSearch,
	type RecordedSearchSettings
} from './champions.ts';
import { PythonRandom } from './mt.ts';
import { SearchPolicy, type SearchSettings } from './search.ts';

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
});
