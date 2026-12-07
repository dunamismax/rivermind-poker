// P17.1 Phase 1 (D-32(4)): 100% seed-for-seed parity proof between unified Rust
// `ServedBot` / `ServedCoach` (`rivermind.node`) and the legacy TypeScript bot &
// coach modules across 2, 6, and 9 seats (both v1 `hu-m1`/`6max-s1`/`9max-o1` and
// v2 `hu-m2`/`6max-s2`/native `9max-s2`), plus end-to-end `createRuntime` unified
// wiring and zero Node-side `trees.json` parsing checks.
//
// Runs whenever `RIVERMIND_NATIVE` is set (including CI's `web` job) and skips
// cleanly with `it.skipIf(!hasNative)` when the native addon is absent.

import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { card } from '../../engine/cards.ts';
import { handRecord } from '../engine/history.ts';
import { Action, apply, handConfig, isOver, startHand } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { createRuntime, loadTrained, type Runtime } from '../api/runtime.ts';
import { quietLog } from '../api/tables.testing.ts';
import {
	bundlePath,
	ChampionPolicy,
	HARD,
	isNativeOnlyBundle,
	LIFELIKE,
	loadChampion,
	loadNineChampion,
	MEDIUM,
	MediumPolicy,
	NativeHardTablePolicy,
	NativeMediumPolicy,
	NativeMediumTablePolicy,
	NativeSimpleBotPolicy,
	REGISTRY_KIND,
	TablePolicy,
	TournamentLifelikePolicy,
	type Champion,
	type NativeSimpleBotKind
} from './champions.ts';
import {
	analyzeDecision,
	analyzeDecisionDeep,
	analyzeHandRecord,
	analyzeHandRecordDeep,
	NativeBlueprintCoach
} from './coach.ts';
import { TableLifelikePolicy } from './lifelike.ts';
import { PythonRandom } from './mt.ts';
import { nativeBot, nativeCoach, nativeLifelike } from './native.ts';
import { TablePersonaRoster } from './personas.ts';
import {
	CallingStationPolicy,
	HeuristicPolicy,
	HeuristicV1Policy,
	MinBetPolicy,
	RandomPolicy,
	ShovePolicy,
	type Policy
} from './policies.ts';
import { TableSessionTracker } from './session-tracker.ts';

const hasNative = Boolean(process.env.RIVERMIND_NATIVE);

function makeDeck(seed: number): number[] {
	const rng = new PythonRandom(BigInt(seed));
	const deck = Array.from({ length: 52 }, (_, i) => i);
	for (let i = deck.length - 1; i > 0; i--) {
		const j = rng.below(i + 1);
		[deck[i], deck[j]] = [deck[j], deck[i]];
	}
	return deck;
}

function makeFixedDeck(fixed: Map<number, number>): number[] {
	const used = new Set(fixed.values());
	const rest: number[] = [];
	for (let c = 0; c < 52; c++) if (!used.has(c)) rest.push(c);
	const deck = new Array<number>(52);
	let cursor = 0;
	for (let i = 0; i < 52; i++) {
		deck[i] = fixed.has(i) ? fixed.get(i)! : rest[cursor++];
	}
	return deck;
}

function expectProbsClose(
	actual: readonly number[] | null | undefined,
	expected: readonly number[] | null | undefined,
	label: string
): void {
	if (expected == null) return;
	expect(actual, label).not.toBeNull();
	expect(actual!.length, label).toBe(expected.length);
	for (let i = 0; i < expected.length; i++) {
		expect(Math.abs(actual![i] - expected[i]), `${label}[${i}]`).toBeLessThanOrEqual(1e-9);
	}
}

function championFromManifest(
	bundleDir: string,
	format: string,
	seats: number,
	name: string,
	abstraction: string,
	buildsOn?: string,
	tableSetOverride?: string
): Champion {
	const manifest = JSON.parse(readFileSync(join(bundleDir, 'manifest.json'), 'utf8')) as {
		cards?: { table_set: string };
		checkpoint: { manifest_sha256: string; strategy_sha256: string };
		files: Record<string, { sha256: string }>;
	};
	return {
		format,
		seats,
		name,
		abstraction,
		iterations: 1_000,
		promoted: '2026-12-07',
		replaced: null,
		...(buildsOn ? { builds_on: buildsOn } : {}),
		checkpoint: {
			manifest_sha256: manifest.checkpoint.manifest_sha256,
			files: { 'strategy.npy': manifest.checkpoint.strategy_sha256 }
		},
		bundle: {
			levels: 255,
			table_set: tableSetOverride ?? manifest.cards!.table_set,
			files: Object.fromEntries(Object.entries(manifest.files).map(([n, f]) => [n, f.sha256]))
		},
		evaluations: [
			{
				candidate: 'bundle',
				report: `evaluations/${name}-served`,
				deals: 1_000,
				seed: 0,
				blinds: [50, 100],
				evaluated_at: '0'.repeat(40),
				results: []
			}
		],
		levels: {
			medium: {
				share: 0.5,
				recorded: '2026-12-07',
				evaluation: {
					candidate: 'medium',
					report: `evaluations/${name}-medium`,
					deals: 1_000,
					seed: 0,
					blinds: [50, 100],
					evaluated_at: '0'.repeat(40),
					results: []
				}
			}
		}
	};
}

describe('P17.1 unified Rust ServedBot & ServedCoach seed-for-seed parity', () => {
	let dir = '';
	let v1Models = '';
	let v2Models = '';
	let v1HuDir = '';
	let v1SixDir = '';
	let v1NineDir = '';
	let v2HuDir = '';
	let v2SixDir = '';
	let v2NineDir = '';
	let v1Champs: { hu: Champion; six: Champion; nine: Champion };
	let v2Champs: { hu: Champion; six: Champion; nine: Champion };
	const runtimes: Runtime[] = [];

	beforeAll(() => {
		if (!hasNative) return;
		dir = mkdtempSync(join(tmpdir(), 'rivermind-p171-parity-'));
		v1Models = join(dir, 'v1');
		v2Models = join(dir, 'v2');
		v1HuDir = join(v1Models, 'syn-hu-v1', 'bundle');
		v1SixDir = join(v1Models, 'syn-six-v1', 'bundle');
		v1NineDir = join(v1Models, 'syn-nine-v1', 'bundle');
		v2HuDir = join(v2Models, 'syn-hu-v2', 'bundle');
		v2SixDir = join(v2Models, 'syn-six-v2', 'bundle');
		v2NineDir = join(v2Models, 'syn-nine-v2', 'bundle');
		for (const p of [v1HuDir, v1SixDir, v1NineDir, v2HuDir, v2SixDir, v2NineDir]) {
			mkdirSync(resolve(p, '..'), { recursive: true });
		}

		let binary = process.env.RIVERMIND_BOTS_REFERENCE;
		if (!binary) {
			const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
			const build = spawnSync(
				'cargo',
				['build', '--locked', '--release', '--quiet', '--bin', 'bots-reference'],
				{ cwd: crates, stdio: ['ignore', 'inherit', 'inherit'] }
			);
			if (build.error || build.status !== 0) {
				throw new Error('cargo could not build bots-reference');
			}
			binary = join(crates, 'target', 'release', 'bots-reference');
		}

		for (const args of [
			['synthetic', v1HuDir, '--abstraction', 'hu-m1', '--depths', '50,100', '--seed', '0'],
			['synthetic', v1SixDir, '--abstraction', '6max-s1', '--depths', '50', '--seed', '0'],
			['synthetic-nine', v1NineDir, v1SixDir, '--seed', '0'],
			['synthetic', v2HuDir, '--abstraction', 'hu-m2', '--depths', '50,100,200', '--seed', '0'],
			['synthetic', v2SixDir, '--abstraction', '6max-s2', '--depths', '50', '--seed', '0'],
			['synthetic', v2NineDir, '--abstraction', '9max-s2', '--depths', '50', '--seed', '0']
		]) {
			const res = spawnSync(binary, args, { stdio: 'inherit' });
			if (res.status !== 0) throw new Error(`bots-reference ${args.join(' ')} failed`);
		}

		const v1Hu = championFromManifest(v1HuDir, 'heads-up', 2, 'syn-hu-v1', 'hu-m1');
		const v1Six = championFromManifest(v1SixDir, '6-max', 6, 'syn-six-v1', '6max-s1');
		const v1Nine = championFromManifest(
			v1NineDir,
			'9-max',
			9,
			'syn-nine-v1',
			'9max-o1',
			'syn-six-v1',
			v1Six.bundle.table_set
		);
		v1Champs = { hu: v1Hu, six: v1Six, nine: v1Nine };
		writeFileSync(
			join(v1Models, 'champions.json'),
			JSON.stringify({ format: 1, kind: REGISTRY_KIND, champions: [v1Hu, v1Six, v1Nine] })
		);

		const v2Hu = championFromManifest(v2HuDir, 'heads-up', 2, 'syn-hu-v2', 'hu-m2');
		const v2Six = championFromManifest(v2SixDir, '6-max', 6, 'syn-six-v2', '6max-s2');
		const v2Nine = championFromManifest(v2NineDir, '9-max', 9, 'syn-nine-v2', '9max-s2');
		v2Champs = { hu: v2Hu, six: v2Six, nine: v2Nine };
		writeFileSync(
			join(v2Models, 'champions.json'),
			JSON.stringify({ format: 1, kind: REGISTRY_KIND, champions: [v2Hu, v2Six, v2Nine] })
		);
	}, 180_000);

	afterEach(async () => {
		while (runtimes.length) await runtimes.pop()!.close();
		vi.restoreAllMocks();
	});

	afterAll(() => {
		if (dir) rmSync(dir, { recursive: true, force: true });
	});

	it.skipIf(!hasNative)(
		'matches every simple TS bot seed-for-seed across 2, 6, and 9 seats via unified ServedBot',
		async () => {
			const addon = nativeBot();
			expect(addon).not.toBeNull();

			const pairs: [NativeSimpleBotKind, Policy][] = [
				['random', new RandomPolicy()],
				['calling_station', new CallingStationPolicy()],
				['heuristic', new HeuristicPolicy()],
				['heuristic_v1', new HeuristicV1Policy()],
				['min_bettor', new MinBetPolicy()],
				['shover', new ShovePolicy()]
			];

			for (const [kind, tsBot] of pairs) {
				const rustBot = new NativeSimpleBotPolicy(kind, addon!);
				for (const seats of [2, 6, 9]) {
					for (let dealIdx = 0; dealIdx < 5; dealIdx++) {
						const stacks = Array.from(
							{ length: seats },
							(_, s) => 5_000 + ((s + dealIdx) % 3) * 5_000
						);
						let state = startHand(handConfig(50, 100), stacks, dealIdx % seats, {
							deck: makeDeck(1000 * seats + dealIdx * 17 + kind.length)
						});
						const rngTs = new PythonRandom(BigInt(500 + seats * 31 + dealIdx));
						const rngRust = new PythonRandom(BigInt(500 + seats * 31 + dealIdx));
						rustBot.newHand();
						while (!isOver(state)) {
							const seat = state.toAct!;
							const view = seatView(state, seat);
							const actTs = tsBot.act(view, rngTs);
							const actRust = await rustBot.act(view, rngRust);
							expect(actRust, `${kind} ${seats}-seat deal ${dealIdx}`).toEqual(actTs);
							expect(rngRust.getState(), `${kind} rng ${seats}-seat deal ${dealIdx}`).toEqual(
								rngTs.getState()
							);
							state = apply(state, actTs);
						}
					}
				}
			}
		},
		60_000
	);

	it.skipIf(!hasNative)(
		'matches Hard and Coherent Medium seed-for-seed across 2, 6, and 9 seats on both v1 and v2 bundles',
		async () => {
			const botAddon = nativeBot()!;
			expect(botAddon).not.toBeNull();

			for (const [label, modelsDir, champs, depths] of [
				['v1', v1Models, v1Champs, [5_000, 10_000]] as const,
				['v2', v2Models, v2Champs, [5_000, 10_000, 20_000]] as const
			]) {
				// TS legacy path (loaded into TS Bundle)
				const tsHu = loadChampion(modelsDir, champs.hu);
				const tsSix = loadChampion(modelsDir, champs.six);
				const tsNine = champs.nine.builds_on
					? loadNineChampion(modelsDir, champs.nine, { champion: champs.six, bundle: tsSix })
					: loadChampion(modelsDir, champs.nine);
				const tsHard = new ChampionPolicy(
					champs.hu,
					tsHu,
					{ champion: champs.six, bundle: tsSix },
					{ champion: champs.nine, bundle: tsNine }
				);
				const tsMedium = new MediumPolicy(
					champs.hu,
					tsHu,
					{ champion: champs.six, bundle: tsSix },
					{ champion: champs.nine, bundle: tsNine }
				);

				// Unified Rust path via loadTrained with RIVERMIND_NATIVE (zero Node trees.json parse!)
				const trained = loadTrained(
					{
						RIVERMIND_MODELS: modelsDir,
						RIVERMIND_CHAMPIONS: join(modelsDir, 'champions.json'),
						RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
					},
					quietLog()
				);
				expect(trained.failed, label).toBeUndefined();
				const rustHard = trained.bots[HARD] as ChampionPolicy;
				const rustMedium = trained.bots[MEDIUM] as NativeMediumPolicy;
				expect(rustHard.unified, label).toBe(true);
				expect(isNativeOnlyBundle(rustHard.bundle), label).toBe(true);
				expect(rustMedium).toBeInstanceOf(NativeMediumPolicy);

				for (const seats of [2, 6, 9]) {
					const tsHardTable = tsHard.forTable() as TablePolicy;
					const rustHardTable = rustHard.forTable() as NativeHardTablePolicy;
					const tsMedTable = tsMedium.forTable();
					const rustMedTable = rustMedium.forTable() as NativeMediumTablePolicy;
					expect(rustHardTable).toBeInstanceOf(NativeHardTablePolicy);
					expect(rustMedTable).toBeInstanceOf(NativeMediumTablePolicy);

					for (let dealIdx = 0; dealIdx < 6; dealIdx++) {
						const stack = depths[dealIdx % depths.length];
						const stacks = new Array<number>(seats).fill(stack);
						const deck = makeDeck(7000 + seats * 97 + dealIdx * 13 + (label === 'v2' ? 500 : 0));

						// 1. Hard blueprint parity
						let sHard = startHand(handConfig(50, 100), stacks, dealIdx % seats, { deck });
						const rngTsH = new PythonRandom(BigInt(9000 + seats * 19 + dealIdx));
						const rngRustH = new PythonRandom(BigInt(9000 + seats * 19 + dealIdx));
						tsHardTable.newHand();
						rustHardTable.newHand();
						let step = 0;
						while (!isOver(sHard)) {
							const view = seatView(sHard, sHard.toAct!);
							const actTs = tsHardTable.act(view, rngTsH);
							const actRust = await rustHardTable.act(view, rngRustH);
							expect(actRust, `${label} hard ${seats}p deal ${dealIdx} step ${step}`).toEqual(
								actTs
							);
							expect(
								rngRustH.getState(),
								`${label} hard rng ${seats}p deal ${dealIdx} step ${step}`
							).toEqual(rngTsH.getState());
							expectProbsClose(
								rustHardTable.lastProbabilities,
								tsHardTable.lastProbabilities,
								`${label} hard probs ${seats}p deal ${dealIdx} step ${step}`
							);
							sHard = apply(sHard, actTs);
							step++;
						}

						// 2. Coherent Medium parity
						let sMed = startHand(handConfig(50, 100), stacks, dealIdx % seats, { deck });
						const rngTsM = new PythonRandom(BigInt(12000 + seats * 19 + dealIdx));
						const rngRustM = new PythonRandom(BigInt(12000 + seats * 19 + dealIdx));
						tsMedTable.newHand();
						rustMedTable.newHand();
						step = 0;
						while (!isOver(sMed)) {
							const view = seatView(sMed, sMed.toAct!);
							const actTs = tsMedTable.act(view, rngTsM);
							const actRust = await rustMedTable.act(view, rngRustM);
							expect(actRust, `${label} medium ${seats}p deal ${dealIdx} step ${step}`).toEqual(
								actTs
							);
							expect(
								rngRustM.getState(),
								`${label} medium rng ${seats}p deal ${dealIdx} step ${step}`
							).toEqual(rngTsM.getState());
							sMed = apply(sMed, actTs);
							step++;
						}
					}
				}
			}
		},
		120_000
	);

	it.skipIf(!hasNative)(
		'matches Lifelike via unified ServedBot against legacy ServedLifelike seed-for-seed across 2, 6, and 9 seats',
		async () => {
			const botAddon = nativeBot()!;
			const legacyAddon = nativeLifelike()!;
			const bundles = { heads: v2HuDir, multi: v2SixDir, nine: v2NineDir };

			for (const seats of [2, 6, 9]) {
				const session = TableSessionTracker.forTable(seats);
				const personas = TablePersonaRoster.forTable(seats, `p171-ll-${seats}`);
				for (let s = 0; s < seats; s++) personas.assignSeat(s);

				const unified = new TableLifelikePolicy(bundles, {
					nativeBot: botAddon,
					session,
					personas
				});
				const legacy = new TableLifelikePolicy(bundles, {
					addon: legacyAddon,
					nativeBot: null,
					session,
					personas
				});
				expect(unified.unified).toBe(true);
				expect(legacy.unified).toBe(false);
				expect(unified.describe()).toEqual(legacy.describe());

				for (let dealIdx = 0; dealIdx < 4; dealIdx++) {
					let state = startHand(
						handConfig(50, 100),
						new Array<number>(seats).fill(10_000),
						dealIdx % seats,
						{
							deck: makeDeck(20000 + seats * 41 + dealIdx)
						}
					);
					const rngU = new PythonRandom(BigInt(30000 + seats * 29 + dealIdx));
					const rngL = new PythonRandom(BigInt(30000 + seats * 29 + dealIdx));
					unified.newHand();
					legacy.newHand();
					while (!isOver(state)) {
						const view = seatView(state, state.toAct!);
						const actU = await unified.act(view, rngU);
						const actL = await legacy.act(view, rngL);
						expect(actU, `lifelike ${seats}p deal ${dealIdx}`).toEqual(actL);
						expect(rngU.getState()).toEqual(rngL.getState());
						expectProbsClose(unified.lastProbabilities, legacy.lastProbabilities, `ll ${seats}p`);
						expect(unified.lastEntropy).toBeCloseTo(legacy.lastEntropy!, 12);
						state = apply(state, actL);
					}
				}
			}
		},
		60_000
	);

	it.skipIf(!hasNative)(
		'matches unified Rust ServedCoach against legacy TS coach field-for-field across 2, 6, and 9 seats with zero hidden-card leakage (D-2)',
		async () => {
			const coachAddon = nativeCoach()!;
			expect(coachAddon).not.toBeNull();

			for (const [label, modelsDir, champs] of [
				['v1', v1Models, v1Champs] as const,
				['v2', v2Models, v2Champs] as const
			]) {
				const tsHu = loadChampion(modelsDir, champs.hu);
				const tsSix = loadChampion(modelsDir, champs.six);
				const tsNine = champs.nine.builds_on
					? loadNineChampion(modelsDir, champs.nine, { champion: champs.six, bundle: tsSix })
					: loadChampion(modelsDir, champs.nine);
				const tsHard = new ChampionPolicy(
					champs.hu,
					tsHu,
					{ champion: champs.six, bundle: tsSix },
					{ champion: champs.nine, bundle: tsNine }
				);
				const trained = loadTrained(
					{
						RIVERMIND_MODELS: modelsDir,
						RIVERMIND_CHAMPIONS: join(modelsDir, 'champions.json'),
						RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
					},
					quietLog()
				);
				const nativeHard = trained.bots[HARD] as ChampionPolicy;
				expect(nativeHard.nativeCoachHandle()).not.toBeNull();
				const directCoach = new NativeBlueprintCoach(nativeHard.coachConfig(), coachAddon);
				expect(directCoach.describe()).toMatchObject({
					heads: { champion: champs.hu.name, seats: 2 },
					multi: { champion: champs.six.name, seats: 6 },
					nine: { champion: champs.nine.name, seats: 9 }
				});

				const easy = new HeuristicPolicy();
				for (const seats of [2, 6, 9]) {
					let state = startHand(handConfig(50, 100), new Array<number>(seats).fill(10_000), 0, {
						deck: makeDeck(40000 + seats * 71 + (label === 'v2' ? 99 : 0))
					});
					const rng = new PythonRandom(BigInt(45000 + seats));
					while (!isOver(state)) {
						const acting = state.toAct!;
						const view = seatView(state, acting);
						const chosen = easy.act(view, rng);
						const chosenInput = { action: chosen.kind, amount: chosen.amount ?? null };
						if (acting === 0) {
							const tsAdvice = analyzeDecision(view, tsHard, { chosen: chosenInput });
							const rustAdvice = await analyzeDecisionDeep(view, nativeHard, {
								chosen: chosenInput,
								solve: false
							});
							expect(rustAdvice, `${label} coach decision ${seats}p`).toEqual(tsAdvice);
						}
						state = apply(state, chosen);
					}
					const record = handRecord(state);
					const tsHand = analyzeHandRecord(record, 0, tsHard);
					const rustHand = await analyzeHandRecordDeep(record, 0, nativeHard, { solve: false });
					expect(rustHand.canReplayFromHere, `${label} ${seats}p replay flag`).toBe(true);
					expect(rustHand, `${label} coach hand ${seats}p`).toEqual(tsHand);
				}
			}

			// D-2: zero hidden-card leakage in Rust ServedCoach when opponent hole cards change.
			const trainedV2 = loadTrained(
				{
					RIVERMIND_MODELS: v2Models,
					RIVERMIND_CHAMPIONS: join(v2Models, 'champions.json'),
					RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
				},
				quietLog()
			);
			const nativeHard = trainedV2.bots[HARD] as ChampionPolicy;
			const common = new Map<number, number>([
				[1, card('As')],
				[3, card('Ks')],
				[5, card('Qs')],
				[6, card('Js')],
				[7, card('2c')],
				[9, card('7d')],
				[11, card('3h')]
			]);
			const playLine = (deck: number[]) => {
				let s = startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck });
				s = apply(s, Action.raiseTo(250));
				s = apply(s, Action.call());
				s = apply(s, Action.check());
				s = apply(s, Action.bet(375));
				s = apply(s, Action.call());
				s = apply(s, Action.check());
				s = apply(s, Action.check());
				s = apply(s, Action.bet(600));
				s = apply(s, Action.call());
				return handRecord(s);
			};
			const recA = playLine(makeFixedDeck(new Map([...common, [0, card('Ah')], [2, card('Ad')]])));
			const recB = playLine(makeFixedDeck(new Map([...common, [0, card('7c')], [2, card('2d')]])));
			const coachA = await analyzeHandRecordDeep(recA, 0, nativeHard, { solve: false });
			const coachB = await analyzeHandRecordDeep(recB, 0, nativeHard, { solve: false });
			expect(coachA.decisions.length).toBe(4);
			expect(coachA).toEqual(coachB);
		},
		120_000
	);

	it.skipIf(!hasNative)(
		'routes all 6 bots and coach through unified Rust ServedBot/ServedCoach in createRuntime and still rejects tampered files (D-7)',
		async () => {
			vi.spyOn(console, 'log').mockImplementation(() => {});
			vi.spyOn(console, 'warn').mockImplementation(() => {});
			const runtime = createRuntime({
				RIVERMIND_MODELS: v2Models,
				RIVERMIND_CHAMPIONS: join(v2Models, 'champions.json'),
				RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE,
				RIVERMIND_HAND_PAUSE: '0',
				RIVERMIND_BOT_DELAY: '0'
			});
			runtimes.push(runtime);

			expect(runtime.tables.bots.random).toBeInstanceOf(NativeSimpleBotPolicy);
			expect(runtime.tables.bots.calling_station).toBeInstanceOf(NativeSimpleBotPolicy);
			expect(runtime.tables.bots.heuristic).toBeInstanceOf(NativeSimpleBotPolicy);
			expect(runtime.tables.bots[MEDIUM]).toBeInstanceOf(NativeMediumPolicy);
			expect(runtime.tables.bots[HARD]).toBeInstanceOf(ChampionPolicy);
			const hard = runtime.tables.bots[HARD] as ChampionPolicy;
			expect(hard.unified).toBe(true);
			expect(isNativeOnlyBundle(hard.bundle)).toBe(true);
			expect(hard.nativeCoachHandle()).not.toBeNull();
			expect(runtime.tables.bots[LIFELIKE]).toBeInstanceOf(TournamentLifelikePolicy);
			expect((runtime.tables.bots[LIFELIKE] as TournamentLifelikePolicy).unified).toBe(true);
			expect(await runtime.candidateChecks.champions()).toBe(true);

			// D-7: tampering strategy.u8 on disk is still caught and rejected without Node-side trees.json parsing!
			const tampered = join(dir, 'tampered');
			cpSync(v2Models, tampered, { recursive: true });
			const stratPath = join(bundlePath(tampered, v2Champs.six), 'strategy.u8');
			const bytes = readFileSync(stratPath);
			bytes[0] ^= 0xff;
			writeFileSync(stratPath, bytes);
			const checked = loadTrained(
				{
					RIVERMIND_MODELS: tampered,
					RIVERMIND_CHAMPIONS: join(tampered, 'champions.json'),
					RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
				},
				quietLog()
			);
			expect(checked.failed).toEqual(['syn-six-v2']);
		},
		60_000
	);
});
