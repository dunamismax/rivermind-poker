// Playtest-hardened v2 abstractions, multi-depth log-space selection, and
// native 9-seat blueprint serving (P9.13): hu-m2, 6max-s2, and native 9max-s2
// (zero early.u8) verified against Rust's compiled SHA-256s and serving rules.

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
	Action,
	FLOP,
	PREFLOP,
	RIVER,
	TURN,
	apply,
	handConfig,
	isOver,
	legalActions,
	potTotal,
	seatOrder,
	startHand,
	type HandState
} from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { loadTrained } from '../api/runtime.ts';
import { quietLog } from '../api/tables.testing.ts';
import {
	HU_M1,
	HU_M2,
	NINE_MAX_S2,
	SIX_MAX_S1,
	SIX_MAX_S2,
	abstractActionsIn,
	actionContext,
	isLegacyRules,
	sizingRules,
	type Abstraction
} from './abstraction.ts';
import { BlueprintPolicy, depthClass } from './blueprint.ts';
import { loadBundle, type Bundle, type GraphDocument } from './bundle.ts';
import {
	ChampionPolicy,
	HARD,
	MEDIUM,
	MediumPolicy,
	TablePolicy,
	isNineEarlyBundle,
	loadChampion,
	seatsFor
} from './champions.ts';
import { analyzeDecision } from './coach.ts';
import { MultiwayBlueprintPolicy } from './multiway.ts';
import { PythonRandom } from './mt.ts';
import { nativeMap } from './native.ts';
import { CallingStationPolicy, HeuristicPolicy, RandomPolicy, type Policy } from './policies.ts';
import { strategySize, writeBundle, writeChampion } from './testing.ts';
import { compileGraph, compileTree } from './tree.ts';

const DECK = Array.from({ length: 52 }, (_, c) => c);

function deal(
	stacks: readonly (number | null)[],
	button = 0,
	blinds: [number, number] = [100, 200],
	deck: readonly number[] = DECK
): HandState {
	return startHand(handConfig(...blinds), stacks, button, { deck });
}

describe('P9.13 multi-depth log-space depthClass', () => {
	it('preserves exact SPLIT_DEPTH_BB = 71 for legacy [50, 100] bundles', () => {
		expect(depthClass([50, 100], 70.9)).toBe(0);
		expect(depthClass([50, 100], 71.0)).toBe(1);
		expect(depthClass([50, 100], 200.0)).toBe(1);
		expect(depthClass([100, 50], 70.9)).toBe(1);
		expect(depthClass([100, 50], 71.0)).toBe(0);
	});

	it('selects 50 (<70.7), 100 (70.7..141.4), and 200 (>=141.4) in log-space for v2 bundles', () => {
		expect(depthClass([50, 100, 200], 0)).toBe(0);
		expect(depthClass([50, 100, 200], 40)).toBe(0);
		expect(depthClass([50, 100, 200], 70)).toBe(0);
		expect(depthClass([50, 100, 200], 71)).toBe(1);
		expect(depthClass([50, 100, 200], 100)).toBe(1);
		expect(depthClass([50, 100, 200], 141)).toBe(1);
		expect(depthClass([50, 100, 200], 142)).toBe(2);
		expect(depthClass([50, 100, 200], 150)).toBe(2);
		expect(depthClass([50, 100, 200], 200)).toBe(2);
		expect(depthClass([50, 100, 200], 300)).toBe(2);
	});
});

describe('P9.13 v2 action abstractions (opens, limpers, IP/OOP 3-bets, postflop re-raises)', () => {
	it('keeps legacy abstractions on legacy rules', () => {
		expect(isLegacyRules(sizingRules(HU_M1))).toBe(true);
		expect(isLegacyRules(sizingRules(SIX_MAX_S1))).toBe(true);
		expect(isLegacyRules(sizingRules(HU_M2))).toBe(false);
		expect(isLegacyRules(sizingRules(SIX_MAX_S2))).toBe(false);
		expect(isLegacyRules(sizingRules(NINE_MAX_S2))).toBe(false);
	});

	it.each([SIX_MAX_S2, NINE_MAX_S2])(
		'%s covers 2.5x/4.5x opens, +1 BB/limper iso-raises, IP 3x vs OOP 4x 3-bets, 2.25x 4-bet, and postflop re-raises',
		(abs) => {
			const state = deal(new Array<number>(abs.seats).fill(20_000), 0, [100, 200]);
			const seat = state.toAct!;
			const openCtx = actionContext(state.actions, seatOrder(state), state.folded, seat, PREFLOP);
			const openOpts = abstractActionsIn(
				legalActions(state),
				PREFLOP,
				0,
				potTotal(state),
				state.currentBet,
				state.streetBets,
				abs,
				openCtx
			);
			const openAmts = openOpts.filter((a) => a.token.startsWith('r')).map((a) => a.action.amount);
			expect(openAmts).toEqual([500, 900]);

			// 1 limper -> +1 BB iso-raise (700 instead of bare 500).
			const afterLimp1 = apply(state, Action.call());
			const s1 = afterLimp1.toAct!;
			const ctx1 = actionContext(
				afterLimp1.actions,
				seatOrder(afterLimp1),
				afterLimp1.folded,
				s1,
				PREFLOP
			);
			expect(ctx1.limpers).toBe(1);
			const iso1 = abstractActionsIn(
				legalActions(afterLimp1),
				PREFLOP,
				0,
				potTotal(afterLimp1),
				afterLimp1.currentBet,
				afterLimp1.streetBets,
				abs,
				ctx1
			);
			expect(iso1.find((a) => a.token === 'r0')?.action.amount).toBe(700);

			// 2 limpers -> +2 BB iso-raise (900).
			const afterLimp2 = apply(afterLimp1, Action.call());
			const s2 = afterLimp2.toAct!;
			const ctx2 = actionContext(
				afterLimp2.actions,
				seatOrder(afterLimp2),
				afterLimp2.folded,
				s2,
				PREFLOP
			);
			expect(ctx2.limpers).toBe(2);
			const iso2 = abstractActionsIn(
				legalActions(afterLimp2),
				PREFLOP,
				0,
				potTotal(afterLimp2),
				afterLimp2.currentBet,
				afterLimp2.streetBets,
				abs,
				ctx2
			);
			expect(iso2.find((a) => a.token === 'r0')?.action.amount).toBe(900);

			// UTG opens 500 -> next seat (IP) gets 3x = 1500 3-bet; folded to BB (OOP) gets 4x = 2000.
			const opened = apply(state, Action.raiseTo(500));
			const ipSeat = opened.toAct!;
			const ipCtx = actionContext(
				opened.actions,
				seatOrder(opened),
				opened.folded,
				ipSeat,
				PREFLOP
			);
			expect(ipCtx.oopThreeBet).toBe(false);
			const ip3b = abstractActionsIn(
				legalActions(opened),
				PREFLOP,
				1,
				potTotal(opened),
				opened.currentBet,
				opened.streetBets,
				abs,
				ipCtx
			);
			expect(ip3b.find((a) => a.token === 'r0')?.action.amount).toBe(1_500);

			let toBb = opened;
			while (toBb.toAct !== toBb.bigBlindSeat) {
				toBb = apply(toBb, Action.fold());
			}
			const bb = toBb.bigBlindSeat;
			const oopCtx = actionContext(toBb.actions, seatOrder(toBb), toBb.folded, bb, PREFLOP);
			expect(oopCtx.oopThreeBet).toBe(true);
			const oop3b = abstractActionsIn(
				legalActions(toBb),
				PREFLOP,
				1,
				potTotal(toBb),
				toBb.currentBet,
				toBb.streetBets,
				abs,
				oopCtx
			);
			expect(oop3b.find((a) => a.token === 'r0')?.action.amount).toBe(2_000);

			// Non-all-in 4-bet over the 2000 3-bet (2.25x = 4500) at 100 bb.
			const threeBet = apply(toBb, Action.raiseTo(2_000));
			const fourCtx = actionContext(
				threeBet.actions,
				seatOrder(threeBet),
				threeBet.folded,
				threeBet.toAct!,
				PREFLOP
			);
			const fourB = abstractActionsIn(
				legalActions(threeBet),
				PREFLOP,
				2,
				potTotal(threeBet),
				threeBet.currentBet,
				threeBet.streetBets,
				abs,
				fourCtx
			);
			expect(fourB.find((a) => a.token === 'r0')?.action.amount).toBe(4_500);

			// Heads-up post-flop re-raise (level 2) has a non-all-in r0 on flop, turn and river.
			let post = apply(toBb, Action.call());
			expect(post.street).toBe(FLOP);
			for (const street of [FLOP, TURN, RIVER] as const) {
				expect(post.street).toBe(street);
				const b = apply(post, Action.bet(800));
				const r = apply(b, Action.raiseTo(2_400));
				const rrCtx = actionContext(r.actions, seatOrder(r), r.folded, r.toAct!, street);
				expect(rrCtx.livePlayers).toBe(2);
				const rr = abstractActionsIn(
					legalActions(r),
					street,
					2,
					potTotal(r),
					r.currentBet,
					r.streetBets,
					abs,
					rrCtx
				);
				expect(rr.some((a) => a.token === 'r0')).toBe(true);
				if (street !== RIVER) {
					post = apply(apply(post, Action.check()), Action.check());
				}
			}
		}
	);

	it('hu-m2 adds +1 BB over SB limp (3.5x = 700, 5.5x = 1100 on 100/200)', () => {
		const hu = deal([20_000, 20_000], 0, [100, 200]);
		const sbLimp = apply(hu, Action.call());
		const bbCtx = actionContext(
			sbLimp.actions,
			seatOrder(sbLimp),
			sbLimp.folded,
			sbLimp.toAct!,
			PREFLOP
		);
		expect(bbCtx.limpers).toBe(1);
		const iso = abstractActionsIn(
			legalActions(sbLimp),
			PREFLOP,
			0,
			potTotal(sbLimp),
			sbLimp.currentBet,
			sbLimp.streetBets,
			HU_M2,
			bbCtx
		);
		expect(iso.filter((a) => a.token.startsWith('r')).map((a) => a.action.amount)).toEqual([
			700, 1_100
		]);
	});

	it('context-aware merge_key never merges states with differing limpers or IP/OOP 3-bet rules', () => {
		const merged: Abstraction = {
			name: '6max-s2',
			seats: 3,
			preflop: [
				[
					[5, 2],
					[9, 2]
				],
				[[3, 1]],
				[[9, 4]]
			],
			postflop: {
				1: [[[3, 4]], [[1, 1]], [[3, 4]]],
				2: [[[3, 4]]],
				3: [[[3, 4]]]
			},
			depths: [50],
			merged: true
		};
		const unmerged: Abstraction = { ...merged, merged: false };
		const g = compileGraph(50, merged);
		const u = compileGraph(50, unmerged);
		expect(g.player.length).toBeLessThan(u.player.length);

		const firstOf = (doc: GraphDocument): number[] => {
			const out = [0];
			for (let v = 0; v < doc.player.length; v++) {
				out.push(out[v] + doc.token_sets[doc.tokens[v]].length);
			}
			return out;
		};
		const gFirst = firstOf(g);
		const uFirst = firstOf(u);
		const walk = (gv: number, uv: number) => {
			expect(g.player[gv]).toBe(u.player[uv]);
			expect(g.street[gv]).toBe(u.street[uv]);
			expect(g.token_sets[g.tokens[gv]]).toEqual(u.token_sets[u.tokens[uv]]);
			expect(g.measure_sets[g.measure[gv]]).toEqual(u.measure_sets[u.measure[uv]]);
			const count = gFirst[gv + 1] - gFirst[gv];
			for (let i = 0; i < count; i++) {
				const gc = g.children[gFirst[gv] + i];
				const uc = u.children[uFirst[uv] + i];
				expect(gc < 0).toBe(uc < 0);
				if (gc < 0) {
					const gt = ~gc;
					const ut = ~uc;
					expect([
						g.terminal_kind[gt],
						g.terminal_value[gt],
						g.terminal_pot[gt],
						g.terminal_live[gt]
					]).toEqual([
						u.terminal_kind[ut],
						u.terminal_value[ut],
						u.terminal_pot[ut],
						u.terminal_live[ut]
					]);
				} else {
					walk(gc, uc);
				}
			}
		};
		walk(0, 0);
	});
});

describe('P9.13 compiled hu-m2, 6max-s2, and native 9max-s2 trees & serving', () => {
	let dir: string;
	let hu2Bundle: Bundle;
	let six2Doc: GraphDocument;
	let nine2Doc: GraphDocument;
	let six2Bundle: Bundle;
	let nine2Bundle: Bundle;

	beforeAll(() => {
		dir = mkdtempSync(join(tmpdir(), 'rivermind-v2-'));
		const huTrees = [compileTree(50, HU_M2), compileTree(100, HU_M2), compileTree(200, HU_M2)];
		const huStrategy = new Uint8Array(strategySize(huTrees)).fill(1);
		writeBundle(join(dir, 'hu2'), huTrees, { strategy: huStrategy });
		hu2Bundle = loadBundle(join(dir, 'hu2'));

		six2Doc = compileGraph(50, SIX_MAX_S2);
		const sixStrategy = new Uint8Array(strategySize([six2Doc])).fill(1);
		writeBundle(join(dir, 'six2'), [six2Doc], { strategy: sixStrategy });
		six2Bundle = loadBundle(join(dir, 'six2'));

		nine2Doc = compileGraph(50, NINE_MAX_S2);
		const nineStrategy = new Uint8Array(strategySize([nine2Doc])).fill(1);
		writeBundle(join(dir, 'nine2'), [nine2Doc], { strategy: nineStrategy });
		nine2Bundle = loadBundle(join(dir, 'nine2'));
	}, 90_000);

	afterAll(() => rmSync(dir, { recursive: true, force: true }));

	it('compiles hu-m2 (50/100/200 bb), 6max-s2 (50 bb), and 9max-s2 (50 bb) to Rust SHA-256s', () => {
		expect(hu2Bundle.trees.map((t) => t.player.length)).toEqual([4_958, 11_050, 22_276]);
		expect(hu2Bundle.trees[0].sha256).toMatch(/^470fe7c5.*b943b0e$/);
		expect(hu2Bundle.trees[1].sha256).toMatch(/^366f7acb.*721592c$/);
		expect(hu2Bundle.trees[2].sha256).toMatch(/^dabde51c.*4b894a7$/);
		// 200 bb has a non-all-in 5-bet and non-all-in flop/turn/river re-raises.
		const t200 = hu2Bundle.trees[2];
		expect(t200.history).toContain('r0r0r0r0');
		expect(t200.history).toContain('r0c/kb0r0r0');
		expect(t200.history).toContain('r0c/kk/kb0r0r0');
		expect(t200.history).toContain('r0c/kk/kk/kb0r0r0');

		expect(six2Doc.player.length).toBe(354_571);
		expect(six2Doc.sha256).toMatch(/^1281d327.*fa57073$/);
		expect(six2Bundle.seats).toBe(6);
		expect(new MultiwayBlueprintPolicy(six2Bundle).seats).toBe(6);
		expect(nine2Doc.player.length).toBe(408_378);
		expect(nine2Doc.sha256).toMatch(/^0110c57b.*90bae3f$/);
	});

	it('selects 200 bb depth class in BlueprintPolicy and has 0% ghost-all-in mapping on 4-4.5 bb raises', () => {
		const always = (depth: number, history: string, token: string) => {
			const d = hu2Bundle.trees.findIndex((t) => t.depth === depth);
			const tree = hu2Bundle.trees[d];
			const node = tree.history.indexOf(history);
			const slot = hu2Bundle.base[d][tree.street[node]] + tree.offset[node];
			const n = tree.tokens[node].length;
			hu2Bundle.strategy.fill(0, slot, slot + n);
			hu2Bundle.strategy[slot + tree.tokens[node].indexOf(token)] = 255;
		};
		try {
			const bot = new BlueprintPolicy(hu2Bundle);
			// Verify 50 / 100 / 200 bb depth selection.
			expect(bot.depthIndex(seatView(deal([10_000, 10_000], 0, [100, 200]), 0))).toBe(0);
			expect(bot.depthIndex(seatView(deal([20_000, 20_000], 0, [100, 200]), 0))).toBe(1);
			expect(bot.depthIndex(seatView(deal([40_000, 40_000], 0, [100, 200]), 0))).toBe(2);

			// 0% ghost-all-in mapping on 4 bb (800) and 4.5 bb (900) opens at 100 bb and 200 bb:
			// set r0 and r1 to call, and `a` (all-in) to fold — any ghost all-in mapping would fold!
			for (const depth of [100, 200]) {
				always(depth, 'r0', 'c');
				always(depth, 'r1', 'c');
				always(depth, 'a', 'f');
			}
			const rng = new PythonRandom(42);
			for (const stack of [20_000, 40_000]) {
				for (const openAmt of [800, 850, 900]) {
					const opened = apply(deal([stack, stack], 0, [100, 200]), Action.raiseTo(openAmt));
					for (let i = 0; i < 200; i++) {
						bot.newHand();
						const action = bot.act(seatView(opened, 1), rng);
						expect(action.kind).toBe('call');
					}
				}
			}
		} finally {
			hu2Bundle.strategy.fill(1);
		}
	});

	it('serves native 9max-s2 (zero early.u8) cleanly through MultiwayBlueprintPolicy, TablePolicy, runtime, and Coach', () => {
		expect(nine2Bundle.seats).toBe(9);
		expect(isNineEarlyBundle(nine2Bundle)).toBe(false);
		const bot = new MultiwayBlueprintPolicy(nine2Bundle);
		expect(bot.seats).toBe(9);

		// Play hands at 3, 6, 7, 8, and 9 seats with zero early-table fallback and zero lost decisions at equal stacks.
		const rng = new PythonRandom(99);
		const others = [new RandomPolicy(), new CallingStationPolicy(), new HeuristicPolicy()];
		for (const dealt of [3, 6, 7, 8, 9]) {
			const stacks: (number | null)[] = Array.from({ length: 9 }, (_, s) =>
				s < dealt ? 10_000 : null
			);
			let state = deal(stacks, 0, [100, 200]);
			bot.newHand();
			let steps = 0;
			while (!isOver(state)) {
				const seat = state.toAct!;
				const policy: Policy = seat === 0 ? bot : others[seat % others.length];
				state = apply(state, policy.act(seatView(state, seat), rng));
				if (++steps > 500) throw new Error('hand did not finish');
			}
		}
		expect(bot.stats.decisions).toBeGreaterThan(0);
		expect(bot.stats.early ?? 0).toBe(0);
		expect(bot.stats.easy ?? 0).toBe(0);

		// Native 9-seat champion loads in loadTrained without builds_on or early.u8 (both with and without 6-max).
		const models = join(dir, 'models');
		const { champion: heads } = writeChampion(models, hu2Bundle.trees, {
			name: 'hu-m2-test',
			medium: true
		});
		const { champion: six } = writeChampion(models, [six2Doc], {
			name: '6max-s2-test',
			medium: true,
			others: [heads]
		});
		const { champion: nine } = writeChampion(models, [nine2Doc], {
			name: '9max-s2-test',
			medium: true,
			others: [heads, six]
		});
		expect(nine.builds_on).toBeUndefined();
		expect(nine.seats).toBe(9);
		expect(nine.format).toBe('9-max');

		const trained = loadTrained(
			{
				RIVERMIND_MODELS: models,
				RIVERMIND_CHAMPIONS: join(models, 'champions.json')
			},
			quietLog()
		);
		expect(trained.failed).toBeUndefined();
		const hard = trained.bots[HARD] as ChampionPolicy;
		const med = trained.bots[MEDIUM] as MediumPolicy;
		expect(hard.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
		expect(med.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
		expect(trained.trained[HARD].champions?.map((c) => [c.name, c.seats])).toEqual([
			['hu-m2-test', [2]],
			['6max-s2-test', [3, 4, 5, 6]],
			['9max-s2-test', [7, 8, 9]]
		]);

		// TablePolicy routes 7-9 seats to native MultiwayBlueprintPolicy (not NineSeatPolicy).
		const tablePolicy = new TablePolicy(
			HARD,
			loadChampion(models, heads),
			loadChampion(models, six),
			loadChampion(models, nine)
		);
		expect(tablePolicy.nine).toBeInstanceOf(MultiwayBlueprintPolicy);
		const nineState = deal(new Array<number>(9).fill(10_000), 0, [100, 200]);
		tablePolicy.act(seatView(nineState, nineState.toAct!), new PythonRandom(1));
		expect(tablePolicy.nine!.stats.decisions).toBe(1);
		expect(tablePolicy.nine!.stats.early ?? 0).toBe(0);

		// Standalone native 9-seat (no 6-max champion loaded) still serves 2..9 seats.
		const standaloneHard = new ChampionPolicy(heads, hu2Bundle, null, {
			champion: nine,
			bundle: nine2Bundle
		});
		expect(seatsFor(null, { champion: nine, bundle: nine2Bundle })).toEqual([
			2, 3, 4, 5, 6, 7, 8, 9
		]);
		expect(standaloneHard.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);

		// Coach analyzes both 200 bb hu-m2 and native 9max-s2 decisions cleanly.
		const hu200 = deal([40_000, 40_000], 0, [100, 200]);
		const huCoach = analyzeDecision(seatView(hu200, hu200.toAct!), hard);
		expect(huCoach.bot?.trained_depths).toEqual([50, 100, 200]);
		expect(huCoach.bot?.depth_used).toBe(200);
		expect(huCoach.bot?.actions.length).toBeGreaterThan(0);

		const nineCoach = analyzeDecision(seatView(nineState, nineState.toAct!), hard);
		expect(nineCoach.bot?.champion).toBe('9max-s2-test');
		expect(nineCoach.bot?.actions.length).toBeGreaterThan(0);
	});

	it.runIf(process.env.RIVERMIND_NATIVE)(
		'loads synthetic v2 bundles (hu-m2, 6max-s2, native 9max-s2) identically via rivermind-node mmap',
		() => {
			const map = nativeMap();
			expect(map).not.toBeNull();
			for (const name of ['hu2', 'six2', 'nine2']) {
				const mapped = loadBundle(join(dir, name), { map });
				const read = loadBundle(join(dir, name), { map: null });
				expect([mapped.mapped, read.mapped]).toEqual([true, false]);
				expect(Buffer.from(mapped.strategy).equals(Buffer.from(read.strategy))).toBe(true);
				expect(mapped.seats).toBe(read.seats);
				expect(mapped.trees.length).toBe(read.trees.length);
				expect(mapped.graphs.length).toBe(read.graphs.length);
			}
		}
	);
});
