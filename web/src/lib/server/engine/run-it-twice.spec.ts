import { describe, expect, it } from 'vitest';
import { cards } from '../../engine/cards.ts';
import {
	dumps,
	formatText,
	handRecord,
	loads,
	replayRecord,
	stateFromDict,
	stateToDict
} from './history.ts';
import { seededRandom } from './random.testing.ts';
import { dealOrder } from './seating.ts';
import {
	Action,
	apply,
	applyOrDeferAllIn,
	FLOP,
	finalStacks,
	handConfig,
	legalActions,
	options,
	rabbitHuntNextStreet,
	resolveRunout,
	RIVER,
	startHand,
	TURN,
	type HandState
} from './state.ts';

interface RitFixture {
	name: string;
	blinds?: [number, number];
	ante?: number;
	stacks: (number | null)[];
	button: number;
	holes: Record<number, string>;
	board: string;
	boardTwo: string;
	script: string;
	final: (number | null)[];
	pots: [number, number[], number[]][];
	run1Pots?: [number, number[], number[]][];
	run2Pots?: [number, number[], number[]][];
	uncalled?: [number, number] | null;
	shown: number[];
	mucked: number[];
	tabled: boolean;
}

/**
 * All 8 hand-worked `[[run_it_twice_hand]]` cases from `crates/rivermind-core/rule-hands.toml`
 * (P14.1 / D-41 / docs/rules.md section 14).
 */
const FIXTURES: readonly RitFixture[] = [
	{
		name: 'run it twice pre-flop all-in split',
		stacks: [1000, 1000],
		button: 0,
		holes: { 0: 'Ah Ad', 1: 'Kh Kd' },
		board: '2c 7d 9h Js 3s',
		boardTwo: 'Kc 4d 8h Ts 6c',
		script: 'S0:a S1:c',
		final: [1000, 1000],
		pots: [[2000, [1, 0], [1000, 1000]]],
		run1Pots: [[1000, [0], [1000]]],
		run2Pots: [[1000, [1], [1000]]],
		shown: [1, 0],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice flop all-in shared flop',
		stacks: [1000, 1000],
		button: 0,
		holes: { 0: 'As Ks', 1: 'Qh Qd' },
		board: '9s 4s 2d 5s 8c',
		boardTwo: '9s 4s 2d Tc 3h',
		script: 'S0:c S1:k S1:b100 S0:a S1:c',
		final: [1000, 1000],
		pots: [[2000, [1, 0], [1000, 1000]]],
		run1Pots: [[1000, [0], [1000]]],
		run2Pots: [[1000, [1], [1000]]],
		shown: [1, 0],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice turn all-in sweep',
		stacks: [1000, 1000],
		button: 0,
		holes: { 0: 'Ah Ad', 1: 'Kc Qc' },
		board: '2c 7c 9d 4h 3s',
		boardTwo: '2c 7c 9d 4h 8d',
		script: 'S0:c S1:k S1:k S0:k S1:b100 S0:a S1:c',
		final: [2000, 0],
		pots: [[2000, [0], [2000]]],
		run1Pots: [[1000, [0], [1000]]],
		run2Pots: [[1000, [0], [1000]]],
		shown: [1, 0],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice odd pot chip goes to board 1',
		ante: 1,
		stacks: [101, 101, 101],
		button: 0,
		holes: { 1: 'Kh Kd', 2: 'Ah Ad' },
		board: '2c 7d 9h Js 3s',
		boardTwo: 'Kc 4d 8h Ts 6c',
		script: 'S0:f S1:c',
		final: [100, 101, 102],
		pots: [[203, [1, 2], [101, 102]]],
		run1Pots: [[102, [2], [102]]],
		run2Pots: [[101, [1], [101]]],
		shown: [1, 2],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice odd chip within board tie goes left of button',
		ante: 1,
		stacks: [102, 102, 102],
		button: 0,
		holes: { 1: '2c 3d', 2: '2d 3c' },
		board: 'Ts Jh Qd Kc Ah',
		boardTwo: '9s Th Jd Qc Kh',
		script: 'S0:f S1:a S2:c',
		final: [101, 103, 102],
		pots: [[205, [1, 2], [103, 102]]],
		run1Pots: [[103, [1, 2], [52, 51]]],
		run2Pots: [[102, [1, 2], [51, 51]]],
		shown: [1, 2],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice multiway side pots split independently',
		stacks: [100, 300, 600, 600, 1000],
		button: 4,
		holes: { 0: 'Td Tc', 1: 'Ah Ad', 2: 'Kh Kd', 3: 'Qh Qd', 4: '5c 6d' },
		board: '2c 7d 9h Js 3s',
		boardTwo: 'Qs 8c 4d 5h 6s',
		script: 'S2:r200 S3:c S4:c S0:a S1:a S2:a S3:a S4:f',
		final: [0, 600, 300, 900, 800],
		pots: [
			[500, [1, 3], [250, 250]],
			[700, [1, 3], [350, 350]],
			[600, [2, 3], [300, 300]]
		],
		run1Pots: [
			[250, [1], [250]],
			[350, [1], [350]],
			[300, [2], [300]]
		],
		run2Pots: [
			[250, [3], [250]],
			[350, [3], [350]],
			[300, [3], [300]]
		],
		shown: [0, 1, 2, 3],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice uncalled bet returned before split',
		stacks: [1000, 400],
		button: 0,
		holes: { 0: 'Ah Ad', 1: 'Kh Kd' },
		board: '2c 7d 9h Js 3s',
		boardTwo: 'Kc 4d 8h Ts 6c',
		script: 'S0:a S1:c',
		final: [1000, 400],
		pots: [[800, [1, 0], [400, 400]]],
		run1Pots: [[400, [0], [400]]],
		run2Pots: [[400, [1], [400]]],
		uncalled: [0, 600],
		shown: [1, 0],
		mucked: [],
		tabled: true
	},
	{
		name: 'run it twice all-in on river uses single board',
		stacks: [1000, 1000],
		button: 0,
		holes: { 0: 'Ah Ad', 1: 'Kh Kd' },
		board: '2c 7d 9h Js 3s',
		boardTwo: '',
		script: 'S0:c S1:k S1:k S0:k S1:k S0:k S1:b100 S0:a S1:c',
		final: [2000, 0],
		pots: [[2000, [0], [2000]]],
		shown: [1, 0],
		mucked: [],
		tabled: true
	}
];

function buildRitDeck(fixture: RitFixture): number[] {
	const dealt = new Set<number>();
	fixture.stacks.forEach((s, i) => {
		if (s && s > 0) dealt.add(i);
	});
	const order = dealOrder(fixture.button, dealt, fixture.stacks.length);
	const n = order.length;
	const board1 = cards(fixture.board);
	const board2 = fixture.boardTwo ? cards(fixture.boardTwo) : [];

	// Count shared prefix between board1 and board2 (0 preflop, 3 flop, 4 turn).
	let shared = 0;
	while (shared < board1.length && shared < board2.length && board1[shared] === board2[shared]) {
		shared++;
	}

	const placed = new Map<number, number>();
	const used = new Set<number>();
	const place = (pos: number, c: number) => {
		if (used.has(c)) throw new Error(`duplicate card ${c}`);
		placed.set(pos, c);
		used.add(c);
	};

	order.forEach((seat, i) => {
		const spec = fixture.holes[seat];
		if (!spec) return;
		const [c0, c1] = cards(spec);
		place(i, c0);
		place(n + i, c1);
	});
	if (board1.length >= 3) {
		place(2 * n + 1, board1[0]);
		place(2 * n + 2, board1[1]);
		place(2 * n + 3, board1[2]);
	}
	if (board1.length >= 4) place(2 * n + 5, board1[3]);
	if (board1.length >= 5) place(2 * n + 7, board1[4]);

	if (board2.length === 5) {
		let cursor = 2 * n + 8;
		if (shared < 3) {
			cursor += 1; // burn
			place(cursor, board2[0]);
			place(cursor + 1, board2[1]);
			place(cursor + 2, board2[2]);
			cursor += 3;
		}
		if (shared < 4) {
			cursor += 1; // burn
			place(cursor, board2[3]);
			cursor += 1;
		}
		if (shared < 5) {
			cursor += 1; // burn
			place(cursor, board2[4]);
		}
	}

	const rest = Array.from({ length: 52 }, (_, i) => i).filter((c) => !used.has(c));
	let r = 0;
	const deck: number[] = [];
	for (let pos = 0; pos < 52; pos++) {
		deck.push(placed.get(pos) ?? rest[r++]);
	}
	return deck;
}

function stepToken(state: HandState, token: string): Action {
	const [seatText, actText] = token.split(':');
	const seat = Number(seatText.slice(1));
	expect(state.toAct).toBe(seat);
	const code = actText[0];
	if (code === 'f') return Action.fold();
	if (code === 'k') return Action.check();
	if (code === 'c') return Action.call();
	if (code === 'b') return Action.bet(Number(actText.slice(1)));
	if (code === 'r') return Action.raiseTo(Number(actText.slice(1)));
	if (code === 'a') {
		const legal = legalActions(state);
		return legal.raiseKind !== null ? Action.of(legal.raiseKind, legal.maxTo) : Action.call();
	}
	throw new Error(`unknown token ${token}`);
}

describe('Run It Twice engine parity with Rust rule-hands.toml (P14.1)', () => {
	for (const fixture of FIXTURES) {
		it(fixture.name, () => {
			const [sb, bb] = fixture.blinds ?? [50, 100];
			const config = handConfig(sb, bb, fixture.ante ?? 0, true);
			const deck = buildRitDeck(fixture);
			let state = startHand(config, fixture.stacks, fixture.button, { deck });
			for (const token of fixture.script.split(' ').filter(Boolean)) {
				state = apply(state, stepToken(state, token));
			}

			expect(finalStacks(state)).toEqual(fixture.final);
			const result = state.result!;
			expect(result).not.toBeNull();
			expect(result.pots.map((p) => [p.amount, [...p.winners], [...p.shares]])).toEqual(
				fixture.pots
			);
			expect(result.uncalled).toEqual(fixture.uncalled ?? null);
			expect([...result.shown]).toEqual(fixture.shown);
			expect([...result.mucked]).toEqual(fixture.mucked);
			expect(result.tabled).toBe(fixture.tabled);

			if (fixture.boardTwo) {
				expect(state.secondBoard).toEqual(cards(fixture.boardTwo));
				expect(result.runs).toHaveLength(2);
				expect(result.runs![0].pots.map((p) => [p.amount, [...p.winners], [...p.shares]])).toEqual(
					fixture.run1Pots
				);
				expect(result.runs![1].pots.map((p) => [p.amount, [...p.winners], [...p.shares]])).toEqual(
					fixture.run2Pots
				);
				expect(formatText(state)).toContain('*** Run 1 ***');
				expect(formatText(state)).toContain('*** Run 2 ***');
			} else {
				expect(state.secondBoard).toBeUndefined();
				expect(result.runs).toBeUndefined();
			}

			// Full JSON state & history record round-trip must be exact.
			expect(stateFromDict(loads(dumps(stateToDict(state))))).toEqual(state);
			expect(replayRecord(loads(dumps(handRecord(state))))).toEqual(state);
		});
	}

	it('applyOrDeferAllIn + resolveRunout matches direct apply byte-for-byte', () => {
		const fixture = FIXTURES[1]; // flop all-in shared flop
		const deck = buildRitDeck(fixture);
		const tokens = fixture.script.split(' ');
		const singleStart = startHand(handConfig(50, 100, 0, false), fixture.stacks, fixture.button, {
			deck
		});
		const ritStart = startHand(handConfig(50, 100, 0, true), fixture.stacks, fixture.button, {
			deck
		});

		let single = singleStart;
		let ritDirect = ritStart;
		let deferred = singleStart;
		let paused = false;

		for (const token of tokens) {
			const act = stepToken(single, token);
			single = apply(single, act);
			ritDirect = apply(ritDirect, act);
			const next = applyOrDeferAllIn(deferred, act);
			deferred = next.state;
			paused = next.pendingRunout;
		}

		expect(paused).toBe(true);
		expect(deferred.result).toBeNull();
		expect(deferred.toAct).toBeNull();
		expect(deferred.board).toHaveLength(3);

		const resolvedSingle = resolveRunout(deferred, false);
		const resolvedTwice = resolveRunout(deferred, true);

		expect(dumps(stateToDict(resolvedSingle))).toBe(dumps(stateToDict(single)));
		expect(dumps(handRecord(resolvedSingle))).toBe(dumps(handRecord(single)));
		expect(dumps(stateToDict(resolvedTwice))).toBe(dumps(stateToDict(ritDirect)));
		expect(dumps(handRecord(resolvedTwice))).toBe(dumps(handRecord(ritDirect)));
	});

	it('conserves chips and keeps dealt cards distinct across 600 fuzzed Run It Twice hands', () => {
		const rng = seededRandom(20261207);
		let ritHands = 0;
		for (let h = 0; h < 600; h++) {
			const seats = 2 + rng.below(8);
			const stacks = Array.from({ length: seats }, () => 100 + rng.below(1900));
			const button = rng.below(seats);
			const ante = h % 3 === 0 ? 5 : 0;
			const startTotal = stacks.reduce((a, b) => a + b, 0);
			let state = startHand(handConfig(25, 50, ante, true), stacks, button, { rng });
			while (state.result === null) {
				const opts = options(legalActions(state));
				// Bias toward calls/shoves so many hands go all-in before river.
				const pick = opts[opts.length - 1 - (rng.below(3) === 0 ? 0 : rng.below(opts.length))];
				state = apply(state, pick);
			}
			const endTotal = state.stacks.reduce((a, b) => a + b, 0);
			expect(endTotal).toBe(startTotal);
			if (state.secondBoard) {
				ritHands++;
				expect(state.board).toHaveLength(5);
				expect(state.secondBoard).toHaveLength(5);
				expect(state.result.runs).toHaveLength(2);
				// All newly dealt cards on board 2 must be distinct from holes & board 1.
				const holes: number[] = [];
				for (const hole of state.holeCards) if (hole) holes.push(...hole);
				const shared = state.board.filter((c, i) => state.secondBoard![i] === c).length;
				const seen = new Set([...holes, ...state.board, ...state.secondBoard.slice(shared)]);
				expect(seen.size).toBe(holes.length + 5 + (5 - shared));
			}
		}
		expect(ritHands).toBeGreaterThan(50);
	});
});

describe('Rabbit Hunting engine helper (P14.1, rule 14.4)', () => {
	const deck = Array.from({ length: 52 }, (_, i) => i);

	it('reveals flop after pre-flop fold, turn after flop fold, river after turn fold', () => {
		// Pre-flop fold: 2 players -> n=2, flop is deck[5..7]
		let s = startHand(handConfig(50, 100), [1000, 1000], 0, { deck });
		expect(rabbitHuntNextStreet(s)).toBeNull(); // still in progress
		s = apply(s, Action.fold());
		expect(rabbitHuntNextStreet(s)).toEqual({ street: FLOP, cards: [deck[5], deck[6], deck[7]] });

		// Flop fold: turn is deck[9]
		let s2 = startHand(handConfig(50, 100), [1000, 1000], 0, { deck });
		s2 = apply(s2, Action.call());
		s2 = apply(s2, Action.check());
		s2 = apply(s2, Action.bet(100));
		s2 = apply(s2, Action.fold());
		expect(rabbitHuntNextStreet(s2)).toEqual({ street: TURN, cards: [deck[9]] });

		// Turn fold: river is deck[11]
		let s3 = startHand(handConfig(50, 100), [1000, 1000], 0, { deck });
		s3 = apply(s3, Action.call());
		s3 = apply(s3, Action.check());
		s3 = apply(s3, Action.check());
		s3 = apply(s3, Action.check());
		s3 = apply(s3, Action.bet(100));
		s3 = apply(s3, Action.fold());
		expect(rabbitHuntNextStreet(s3)).toEqual({ street: RIVER, cards: [deck[11]] });

		// River fold: already 5 cards -> null
		let s4 = startHand(handConfig(50, 100), [1000, 1000], 0, { deck });
		s4 = apply(s4, Action.call());
		s4 = apply(s4, Action.check());
		s4 = apply(s4, Action.check());
		s4 = apply(s4, Action.check());
		s4 = apply(s4, Action.check());
		s4 = apply(s4, Action.check());
		s4 = apply(s4, Action.bet(100));
		s4 = apply(s4, Action.fold());
		expect(rabbitHuntNextStreet(s4)).toBeNull();

		// Showdown: null
		let s5 = startHand(handConfig(50, 100), [1000, 1000], 0, { deck });
		s5 = apply(s5, Action.call());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		s5 = apply(s5, Action.check());
		expect(rabbitHuntNextStreet(s5)).toBeNull();
	});
});
