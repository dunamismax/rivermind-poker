// P17.1 (D-32(4)): Unified Rust `ServedBot` & `ServedCoach` (`rivermind.node`)
// verification across 2, 6, and 9 seats (both v1 `hu-m1`/`6max-s1`/`9max-o1` and
// v2 `hu-m2`/`6max-s2`/native `9max-s2`), `Lifelike` unified vs legacy N-API
// parity, D-2 zero-hidden-card leakage in Rust `ServedCoach`, `createRuntime`
// unified wiring, and D-7 tampering rejection without Node-side `trees.json` parsing.

import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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
	HeuristicPolicy,
	isEarlyNineRef,
	isNativeOnlyBundle,
	LIFELIKE,
	loadChampion,
	MEDIUM,
	MediumPolicy,
	NativeHardTablePolicy,
	NativeMediumTablePolicy,
	NativeSimpleBotPolicy,
	seatsFor,
	TournamentLifelikePolicy,
	type Champion
} from './champions.ts';
import {
	analyzeDecision,
	analyzeDecisionDeep,
	analyzeHandRecord,
	analyzeHandRecordDeep,
	NativeBlueprintCoach
} from './coach.ts';
import { TableLifelikePolicy } from './lifelike.ts';
import { nativeBot, nativeCoach, nativeLifelike } from './native.ts';
import { TablePersonaRoster } from './personas.ts';
import { PythonRandom } from './rng.ts';
import { TableSessionTracker } from './session-tracker.ts';
import { writeChampion, writeNineChampion } from './testing.ts';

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

describe('P17.1 unified Rust ServedBot & ServedCoach end-to-end serving (D-32(4))', () => {
	let dir = '';
	let v1Models = '';
	let v2Models = '';
	let v1Champs: { hu: Champion; six: Champion; nine: Champion };
	let v2Champs: { hu: Champion; six: Champion; nine: Champion };
	const runtimes: Runtime[] = [];

	beforeAll(() => {
		dir = mkdtempSync(join(tmpdir(), 'rivermind-p171-unified-'));
		v1Models = join(dir, 'v1');
		v2Models = join(dir, 'v2');

		const { champion: v1Hu } = writeChampion(v1Models, {
			name: 'syn-hu-v1',
			abstraction: 'hu-m1',
			depths: [50, 100],
			seed: 0,
			medium: true
		});
		const { champion: v1Six } = writeChampion(v1Models, {
			name: 'syn-six-v1',
			abstraction: '6max-s1',
			depths: [50],
			seed: 0,
			medium: true,
			others: [v1Hu]
		});
		const { champion: v1Nine } = writeNineChampion(v1Models, v1Six, {
			name: 'syn-nine-v1',
			seed: 0,
			medium: true,
			others: [v1Hu, v1Six]
		});
		v1Champs = { hu: v1Hu, six: v1Six, nine: v1Nine };

		const { champion: v2Hu } = writeChampion(v2Models, {
			name: 'syn-hu-v2',
			abstraction: 'hu-m2',
			depths: [50, 100, 200],
			seed: 0,
			medium: true
		});
		const { champion: v2Six } = writeChampion(v2Models, {
			name: 'syn-six-v2',
			abstraction: '6max-s2',
			depths: [50],
			seed: 0,
			medium: true,
			others: [v2Hu]
		});
		const { champion: v2Nine } = writeChampion(v2Models, {
			name: 'syn-nine-v2',
			abstraction: '9max-s2',
			depths: [50],
			seed: 0,
			medium: true,
			others: [v2Hu, v2Six]
		});
		v2Champs = { hu: v2Hu, six: v2Six, nine: v2Nine };
	}, 180_000);

	afterEach(async () => {
		while (runtimes.length) await runtimes.pop()!.close();
		vi.restoreAllMocks();
	});

	afterAll(() => {
		if (dir) rmSync(dir, { recursive: true, force: true });
	});

	it('serves Hard and Medium deterministically across 2, 6, and 9 seats for both v1 and v2 (native 9max-s2)', async () => {
		for (const [label, modelsDir, champs] of [
			['v1', v1Models, v1Champs] as const,
			['v2', v2Models, v2Champs] as const
		]) {
			const trained = loadTrained(
				{
					RIVERMIND_MODELS: modelsDir,
					RIVERMIND_CHAMPIONS: join(modelsDir, 'champions.json')
				},
				quietLog()
			);
			expect(trained.failed, label).toBeUndefined();
			const hard = trained.bots[HARD] as ChampionPolicy;
			const med = trained.bots[MEDIUM] as MediumPolicy;
			expect(hard.unified).toBe(true);
			expect(med.unified).toBe(true);
			expect(hard.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
			expect(med.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
			expect(isEarlyNineRef(hard.nine!.bundle)).toBe(label === 'v1');
			expect(trained.trained[HARD].champions?.map((c) => [c.name, c.seats])).toEqual([
				[champs.hu.name, [2]],
				[champs.six.name, [3, 4, 5, 6]],
				[champs.nine.name, [7, 8, 9]]
			]);

			const hardA = hard.forTable();
			const hardB = hard.forTable();
			const medA = med.forTable();
			const medB = med.forTable();
			expect(hardA).toBeInstanceOf(NativeHardTablePolicy);
			expect(medA).toBeInstanceOf(NativeMediumTablePolicy);

			for (const seats of [2, 6, 9]) {
				const deck = makeDeck(20_000 + seats * 17 + (label === 'v2' ? 500 : 0));
				let sH = startHand(handConfig(50, 100), new Array<number>(seats).fill(10_000), 0, { deck });
				const rngHA = new PythonRandom(BigInt(22_000 + seats));
				const rngHB = new PythonRandom(BigInt(22_000 + seats));
				hardA.newHand();
				hardB.newHand();
				while (!isOver(sH)) {
					const view = seatView(sH, sH.toAct!);
					const a = await hardA.act(view, rngHA);
					const b = await hardB.act(view, rngHB);
					expect(a, `${label} hard ${seats}p`).toEqual(b);
					expect(rngHA.getState()).toEqual(rngHB.getState());
					expectProbsClose(hardA.lastProbabilities, hardB.lastProbabilities, `${label} hard`);
					sH = apply(sH, a);
				}

				let sM = startHand(handConfig(50, 100), new Array<number>(seats).fill(10_000), 0, { deck });
				const rngMA = new PythonRandom(BigInt(33_000 + seats));
				const rngMB = new PythonRandom(BigInt(33_000 + seats));
				medA.newHand();
				medB.newHand();
				while (!isOver(sM)) {
					const view = seatView(sM, sM.toAct!);
					const a = await medA.act(view, rngMA);
					const b = await medB.act(view, rngMB);
					expect(a, `${label} medium ${seats}p`).toEqual(b);
					expect(rngMA.getState()).toEqual(rngMB.getState());
					sM = apply(sM, a);
				}
			}
		}

		// Standalone native 9-seat champion (no 6-max champion loaded) still serves 2..9 seats.
		const huRef = loadChampion(v2Models, v2Champs.hu);
		const nineRef = loadChampion(v2Models, v2Champs.nine);
		expect(seatsFor(null, { champion: v2Champs.nine, bundle: nineRef })).toEqual([
			2, 3, 4, 5, 6, 7, 8, 9
		]);
		const standaloneHard = new ChampionPolicy(v2Champs.hu, huRef, null, {
			champion: v2Champs.nine,
			bundle: nineRef
		});
		expect(standaloneHard.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
	}, 60_000);

	it('matches unified Rust Lifelike (botAct) seed-for-seed against legacy lifelikeAct across 2, 6, and 9 seats', async () => {
		const botAddon = nativeBot()!;
		const legacyAddon = nativeLifelike()!;
		const bundles = {
			heads: bundlePath(v2Models, v2Champs.hu),
			multi: bundlePath(v2Models, v2Champs.six),
			nine: bundlePath(v2Models, v2Champs.nine)
		};
		for (const seats of [2, 6, 9]) {
			const session = TableSessionTracker.forTable(seats);
			const roster = TablePersonaRoster.forTable(seats, `p171-ll-${seats}`);
			for (let s = 0; s < seats; s++) roster.assignSeat(s);
			const unified = new TableLifelikePolicy(bundles, {
				nativeBot: botAddon,
				session,
				personas: roster
			});
			const legacy = new TableLifelikePolicy(bundles, {
				addon: legacyAddon,
				nativeBot: null,
				session,
				personas: roster
			});
			expect(unified.unified).toBe(true);
			expect(legacy.unified).toBe(false);
			expect(unified.describe()).toEqual(legacy.describe());

			for (let h = 0; h < 3; h++) {
				let state = startHand(
					handConfig(50, 100),
					new Array<number>(seats).fill(10_000),
					h % seats,
					{ deck: makeDeck(30_000 + seats * 41 + h) }
				);
				const rngU = new PythonRandom(BigInt(35_000 + seats * 13 + h));
				const rngL = new PythonRandom(BigInt(35_000 + seats * 13 + h));
				unified.newHand();
				legacy.newHand();
				while (!isOver(state)) {
					const view = seatView(state, state.toAct!);
					const actU = await unified.act(view, rngU);
					const actL = await legacy.act(view, rngL);
					expect(actU).toEqual(actL);
					expect(rngU.getState()).toEqual(rngL.getState());
					expectProbsClose(
						unified.lastProbabilities,
						legacy.lastProbabilities,
						`lifelike ${seats}p`
					);
					state = apply(state, actL);
				}
			}
		}
	}, 60_000);

	it('serves unified Rust ServedCoach across 2, 6, and 9 seats (including 200 bb v2) with zero hidden-card leakage (D-2)', async () => {
		const coachAddon = nativeCoach()!;
		const trainedV2 = loadTrained(
			{
				RIVERMIND_MODELS: v2Models,
				RIVERMIND_CHAMPIONS: join(v2Models, 'champions.json')
			},
			quietLog()
		);
		const nativeHard = trainedV2.bots[HARD] as ChampionPolicy;
		expect(nativeHard.nativeCoachHandle()).not.toBeNull();
		const directCoach = new NativeBlueprintCoach(nativeHard.coachConfig(), coachAddon);
		expect(directCoach.describe()).toMatchObject({
			heads: { champion: v2Champs.hu.name, seats: 2 },
			multi: { champion: v2Champs.six.name, seats: 6 },
			nine: { champion: v2Champs.nine.name, seats: 9 }
		});

		// Coach analyzes 200 bb hu-m2 and native 9max-s2 decisions cleanly.
		const hu200 = startHand(handConfig(100, 200), [40_000, 40_000], 0, { deck: makeDeck(77) });
		const huAdvice = await analyzeDecision(seatView(hu200, hu200.toAct!), nativeHard);
		expect(huAdvice.bot?.trained_depths).toEqual([50, 100, 200]);
		expect(huAdvice.bot?.depth_used).toBe(200);
		expect(huAdvice.bot?.actions.length).toBeGreaterThan(0);

		const nineState = startHand(handConfig(100, 200), new Array<number>(9).fill(10_000), 0, {
			deck: makeDeck(88)
		});
		const nineAdvice = await analyzeDecision(seatView(nineState, nineState.toAct!), nativeHard);
		expect(nineAdvice.bot?.champion).toBe('syn-nine-v2');
		expect(nineAdvice.bot?.actions.length).toBeGreaterThan(0);

		const easy = new HeuristicPolicy();
		for (const seats of [2, 6, 9]) {
			let state = startHand(handConfig(50, 100), new Array<number>(seats).fill(10_000), 0, {
				deck: makeDeck(40_000 + seats * 71)
			});
			const rng = new PythonRandom(BigInt(45_000 + seats));
			while (!isOver(state)) {
				const acting = state.toAct!;
				const view = seatView(state, acting);
				const chosen = await easy.act(view, rng);
				const chosenInput = { action: chosen.kind, amount: chosen.amount ?? null };
				if (acting === 0) {
					const advice = await analyzeDecisionDeep(view, nativeHard, {
						chosen: chosenInput,
						solve: false
					});
					expect(advice.principles.length).toBeGreaterThan(0);
					expect(advice.bot).not.toBeNull();
				}
				state = apply(state, chosen);
			}
			const record = handRecord(state);
			const handA = await analyzeHandRecord(record, 0, nativeHard);
			const handB = await analyzeHandRecordDeep(record, 0, nativeHard, { solve: false });
			expect(handA.canReplayFromHere).toBe(true);
			expect(handB).toEqual(handA);
		}

		// D-2: zero hidden-card leakage in Rust ServedCoach when opponent hole cards change.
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
	}, 120_000);

	it('routes all 6 bots and coach through unified Rust ServedBot/ServedCoach in createRuntime and still rejects tampered files (D-7)', async () => {
		vi.spyOn(console, 'log').mockImplementation(() => {});
		vi.spyOn(console, 'warn').mockImplementation(() => {});
		const runtime = createRuntime({
			RIVERMIND_MODELS: v2Models,
			RIVERMIND_CHAMPIONS: join(v2Models, 'champions.json'),
			RIVERMIND_HAND_PAUSE: '0',
			RIVERMIND_BOT_DELAY: '0'
		});
		runtimes.push(runtime);

		expect(runtime.tables.bots.random).toBeInstanceOf(NativeSimpleBotPolicy);
		expect(runtime.tables.bots.calling_station).toBeInstanceOf(NativeSimpleBotPolicy);
		expect(runtime.tables.bots.heuristic).toBeInstanceOf(NativeSimpleBotPolicy);
		expect(runtime.tables.bots[MEDIUM]).toBeInstanceOf(MediumPolicy);
		expect(runtime.tables.bots[HARD]).toBeInstanceOf(ChampionPolicy);
		const hard = runtime.tables.bots[HARD] as ChampionPolicy;
		expect(hard.unified).toBe(true);
		expect(isNativeOnlyBundle(hard.bundle)).toBe(true);
		expect(hard.nativeCoachHandle()).not.toBeNull();
		expect(runtime.tables.bots[LIFELIKE]).toBeInstanceOf(TournamentLifelikePolicy);
		expect((runtime.tables.bots[LIFELIKE] as TournamentLifelikePolicy).unified).toBe(true);
		expect(await runtime.candidateChecks.champions()).toBe(true);

		// D-7: tampering strategy.u8 on disk is caught and rejected by Rust's ServingBundle::open.
		const tampered = join(dir, 'tampered');
		cpSync(v2Models, tampered, { recursive: true });
		const stratPath = join(bundlePath(tampered, v2Champs.six), 'strategy.u8');
		const bytes = readFileSync(stratPath);
		bytes[0] ^= 0xff;
		writeFileSync(stratPath, bytes);
		const checked = loadTrained(
			{
				RIVERMIND_MODELS: tampered,
				RIVERMIND_CHAMPIONS: join(tampered, 'champions.json')
			},
			quietLog()
		);
		expect(checked.failed).toEqual(['syn-six-v2']);
	}, 60_000);
});
