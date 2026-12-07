import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { card } from '../../engine/cards.ts';
import { DRILLS } from '../../nl/coach.ts';
import { handRecord } from '../engine/history.ts';
import { seededRandom } from '../engine/random.testing.ts';
import { Action, apply, handConfig, isOver, startHand } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { ChampionPolicy, loadChampion } from './champions.ts';
import { analyzeDecision, analyzeHandRecord, preflopHandCode } from './coach.ts';
import { buildDrillSetup, buildReplaySetup, materializeSetupHand } from './drills.ts';
import { writeChampion } from './testing.ts';

let modelsDir: string;
let hardPolicy: ChampionPolicy;

beforeAll(() => {
	modelsDir = mkdtempSync(join(tmpdir(), 'rivermind-coach-'));
	const { champion } = writeChampion(modelsDir, {
		name: 'hu-test',
		abstraction: 'hu-m1',
		depths: [50, 100]
	});
	const bundle = loadChampion(modelsDir, champion);
	hardPolicy = new ChampionPolicy(champion, bundle);
});

afterAll(() => rmSync(modelsDir, { recursive: true, force: true }));

function makeDeck(fixed: Map<number, number>): number[] {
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

describe('Strategy coach analyzer (P8.6, P10.6)', () => {
	it('formats preflop hand codes and extracts RiverMind Hard action mix with D-7 report link', async () => {
		expect(preflopHandCode([card('As'), card('Ks')])).toBe('AKs');
		expect(preflopHandCode([card('Kh'), card('Ad')])).toBe('AKo');
		expect(preflopHandCode([card('Qc'), card('Qd')])).toBe('QQ');

		const state = startHand(handConfig(50, 100), [10_000, 10_000], 0, {
			rng: seededRandom(42)
		});
		const view = seatView(state, 0);
		const advice = await analyzeDecision(view, hardPolicy);
		expect(advice.street).toBe('pre-flop');
		expect(advice.position).toBe('Button (SB)');
		expect(advice.effective_bb).toBe(100);
		expect(advice.principles.length).toBeGreaterThan(0);
		expect(advice.bot).not.toBeNull();
		expect(advice.bot!.champion).toBe('hu-test');
		expect(advice.bot!.report).toBe('docs/evaluations/hu-test-served.md');
		expect(advice.bot!.trained_depths).toEqual([50, 100]);
		expect(advice.bot!.depth_used).toBe(100);
		expect(advice.bot!.actions.length).toBeGreaterThan(0);
		const sum = advice.bot!.actions.reduce((s, a) => s + a.probability, 0);
		expect(sum).toBeGreaterThan(0.95);
		expect(sum).toBeLessThanOrEqual(1.02);
	});

	it('never leaks or depends on opponent hidden hole cards or undealt deck cards', async () => {
		const config = handConfig(50, 100);
		// Seat 0 = Button (SB) holds As Ks; flop = Qs Js 2c; turn = 7d; river = 3h.
		// Deal order HU starts left of button (button=0 => order=[1, 0]):
		// seat 1 gets [0, 2], seat 0 gets [1, 3]. Board: flop=[5,6,7], turn=9, river=11.
		const common = new Map<number, number>([
			[1, card('As')],
			[3, card('Ks')],
			[5, card('Qs')],
			[6, card('Js')],
			[7, card('2c')],
			[9, card('7d')],
			[11, card('3h')]
		]);

		const deckA = makeDeck(new Map([...common, [0, card('Ah')], [2, card('Ad')]]));
		const deckB = makeDeck(new Map([...common, [0, card('7c')], [2, card('2d')]]));

		const playLine = (deck: number[]) => {
			let s = startHand(config, [10_000, 10_000], 0, { deck });
			s = apply(s, Action.raiseTo(250)); // seat 0 opens
			s = apply(s, Action.call()); // seat 1 calls
			s = apply(s, Action.check()); // flop seat 1 checks
			s = apply(s, Action.bet(375)); // flop seat 0 bets
			s = apply(s, Action.call()); // flop seat 1 calls
			s = apply(s, Action.check()); // turn seat 1 checks
			s = apply(s, Action.check()); // turn seat 0 checks
			s = apply(s, Action.bet(600)); // river seat 1 bets
			s = apply(s, Action.call()); // river seat 0 calls -> showdown
			expect(isOver(s)).toBe(true);
			return handRecord(s);
		};

		const recA = playLine(deckA);
		const recB = playLine(deckB);
		const coachA = await analyzeHandRecord(recA, 0, hardPolicy);
		const coachB = await analyzeHandRecord(recB, 0, hardPolicy);

		expect(coachA.canReplayFromHere).toBe(true);
		expect(coachA.decisions.length).toBe(4);
		// Every single field of every decision must be byte-for-byte identical despite completely different villain cards!
		expect(coachA).toEqual(coachB);
		// Double-check no villain cards appear anywhere in serialized output
		const serialized = JSON.stringify(coachA);
		expect(serialized).not.toContain('7c');
		expect(serialized).not.toContain('Ah');
	});

	it('flags spots outside trained stack depths and off-tree bet sizes as approximate', async () => {
		// 250 bb deep stacks (far above hu-m1's [50, 100] bb) + off-tree raise to 333
		let state = startHand(handConfig(50, 100), [25_000, 25_000], 0, { rng: seededRandom(9) });
		state = apply(state, Action.raiseTo(333));
		const view = seatView(state, 1);
		const advice = await analyzeDecision(view, hardPolicy);
		expect(advice.effective_bb).toBe(250);
		expect(advice.bot).not.toBeNull();
		expect(advice.bot!.approximate).toBe(true);
		expect(advice.bot!.notes.some((n) => n.includes('deeper'))).toBe(true);
		expect(advice.bot!.notes.some((n) => n.includes('trained sizes'))).toBe(true);
	});

	it('teaches limper iso-raise sizing, IP/OOP 3-bet sizing, pot odds, draws, and river nuts', async () => {
		// 1. Limper isolation (+1 BB per limper)
		let limped = startHand(handConfig(50, 100), [10_000, 10_000], 0, { rng: seededRandom(1) });
		limped = apply(limped, Action.call()); // button limps
		const bbAdvice = await analyzeDecision(seatView(limped, 1), null);
		expect(bbAdvice.principles.join(' ')).toContain('+ 1 BB per limper');

		// 2. Facing an open OOP -> 3.5x-4x 3-bet sizing
		let opened = startHand(handConfig(50, 100), [10_000, 10_000], 0, { rng: seededRandom(2) });
		opened = apply(opened, Action.raiseTo(250));
		const oopAdvice = await analyzeDecision(seatView(opened, 1), null);
		expect(oopAdvice.principles.join(' ')).toContain('3.5×–4×');
		expect(oopAdvice.pot_odds_pct).toBeCloseTo((150 / 500) * 100, 1);

		// 3. River nuts detection -> never fold (button=0 => seat 0 gets [1, 3])
		const nutsDeck = makeDeck(
			new Map([
				[1, card('As')],
				[3, card('Ks')],
				[5, card('Qs')],
				[6, card('Js')],
				[7, card('Ts')],
				[9, card('2c')],
				[11, card('4d')]
			])
		);
		let river = startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck: nutsDeck });
		river = apply(river, Action.call());
		river = apply(river, Action.check());
		river = apply(river, Action.check());
		river = apply(river, Action.check());
		river = apply(river, Action.check());
		river = apply(river, Action.check());
		river = apply(river, Action.bet(500));
		const riverAdvice = await analyzeDecision(seatView(river, 0), null, {
			chosen: { action: 'fold', amount: null }
		});
		expect(riverAdvice.principles.join(' ').toLowerCase()).toContain('nuts');
		expect(riverAdvice.verdict?.rating).toBe('unusual');
	});
});

describe('Set-up replay hands and focused drills (P8.6, P10.6)', () => {
	it('replays from a finished HU decision preserving viewer cards/board/pot while dealing fresh opponent cards', () => {
		const config = handConfig(50, 100);
		const origDeck = makeDeck(
			new Map([
				[1, card('Ah')],
				[3, card('Qh')],
				[0, card('Kc')],
				[2, card('Kd')],
				[5, card('Jh')],
				[6, card('Th')],
				[7, card('2s')],
				[9, card('9c')],
				[11, card('4c')]
			])
		);
		let s = startHand(config, [10_000, 10_000], 0, { deck: origDeck });
		s = apply(s, Action.raiseTo(250)); // idx 0: seat 0
		s = apply(s, Action.call()); // idx 1: seat 1
		s = apply(s, Action.bet(200)); // idx 2: flop seat 1 bets
		s = apply(s, Action.call()); // idx 3: flop seat 0 calls
		s = apply(s, Action.check()); // idx 4: turn seat 1
		s = apply(s, Action.check()); // idx 5: turn seat 0
		s = apply(s, Action.check()); // idx 6: river seat 1
		s = apply(s, Action.check()); // idx 7: river seat 0
		const rec = handRecord(s);

		// Replay from action index 3 (flop facing seat 1's 200 bet)
		const spec = buildReplaySetup('42', rec, 0, 3, seededRandom(12345));
		const state = materializeSetupHand(spec);
		expect(state.toAct).toBe(0);
		expect(state.holeCards[0]).toEqual([card('Ah'), card('Qh')]);
		expect(state.board).toEqual([card('Jh'), card('Th'), card('2s')]);
		expect(state.streetBets[1]).toBe(200);
		expect(spec.setup).toEqual({
			kind: 'replay',
			label: 'Set-up hand',
			source_hand_id: '42',
			source_action_index: 3
		});

		// Opponent hole cards and undealt turn/river must vary freshly across seeds (never locked to Kc/Kd or 9c/4c)
		const oppHands = new Set<string>();
		const turns = new Set<number>();
		for (let seed = 1; seed <= 12; seed++) {
			const next = materializeSetupHand(buildReplaySetup('42', rec, 0, 3, seededRandom(seed)));
			oppHands.add(JSON.stringify(next.holeCards[1]));
			turns.add(next.deck[9]);
		}
		expect(oppHands.size).toBeGreaterThan(5);
		expect(turns.size).toBeGreaterThan(5);
	});

	it('generates valid, immediately playable hands for all four focused drills', () => {
		for (const drill of DRILLS) {
			for (let seed = 1; seed <= 10; seed++) {
				const spec = buildDrillSetup(drill.kind, seededRandom(seed));
				const state = materializeSetupHand(spec);
				expect(state.toAct).toBe(0);
				expect(isOver(state)).toBe(false);
				expect(spec.setup.kind).toBe('drill');
				expect(spec.setup.drill).toBe(drill.kind);
				if (drill.kind === 'river_bluff_catch') {
					expect(state.board.length).toBe(5);
					expect(state.currentBet).toBeGreaterThan(0);
				} else if (drill.kind === 'facing_3bet') {
					expect(state.actions.length).toBe(2);
					expect(state.currentBet).toBe(900);
				} else if (drill.kind === 'short_stack') {
					expect(state.startingStacks[0]).toBe(1500);
				}
			}
		}
	});
});
