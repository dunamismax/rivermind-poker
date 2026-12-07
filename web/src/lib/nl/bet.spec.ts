import { describe, expect, it } from 'vitest';
import type { HandInfo, HandResult, Legal, TableEvent } from '../protocol-v2.ts';
import {
	callLabel,
	clampAmount,
	describeEvent,
	formatAmount,
	formatBlinds,
	potFraction,
	potLines,
	presets,
	raiseLabel,
	stepAmount,
	streetPresets
} from './bet.ts';

function hand(pot: number, current_bet: number): HandInfo {
	return {
		hand_no: 1,
		button: 0,
		small_blind_seat: 1,
		big_blind_seat: 2,
		street: 'flop',
		board: [],
		pot,
		current_bet,
		to_act: 0,
		posts: [],
		actions: [],
		result: null
	};
}

const facing: Legal = {
	can_fold: true,
	can_check: false,
	call: 100,
	raise_kind: 'raise',
	min_to: 200,
	max_to: 5000
};
const opening: Legal = {
	can_fold: false,
	can_check: true,
	call: 0,
	raise_kind: 'bet',
	min_to: 100,
	max_to: 5000
};

describe('bet sizing', () => {
	it('sizes pot bets and raises the card-room way', () => {
		expect(potFraction(1, opening, hand(300, 0))).toBe(300);
		// Facing 100 into 250 (pot 350 with the bet): pot raise is to 100 + (350 + 100).
		expect(potFraction(1, facing, hand(350, 100))).toBe(550);
		expect(potFraction(0.5, facing, hand(350, 100))).toBe(325);
	});

	it('clamps every preset to the legal range', () => {
		expect(presets(opening, hand(300, 0))).toEqual([
			{ label: 'Min', amount: 100 },
			{ label: '½ pot', amount: 150 },
			{ label: '¾ pot', amount: 225 },
			{ label: 'Pot', amount: 300 },
			{ label: 'All-in', amount: 5000 }
		]);
		const small = presets(opening, hand(150, 0));
		expect(small.find((p) => p.label === '½ pot')?.amount).toBe(100); // below the minimum bet
		const short = { ...facing, max_to: 400 };
		expect(presets(short, hand(350, 100)).map((p) => p.amount)).toEqual([200, 325, 400, 400, 400]);
		expect(presets({ ...facing, raise_kind: null }, hand(350, 100))).toEqual([]);
	});

	it('keeps typed amounts whole and in range', () => {
		expect(clampAmount(50, facing)).toBe(200);
		expect(clampAmount(9999, facing)).toBe(5000);
		expect(clampAmount(333.7, facing)).toBe(333);
		expect(clampAmount(Number.NaN, facing)).toBe(200);
	});

	it('labels the buttons', () => {
		expect(callLabel(opening)).toBe('Check');
		expect(callLabel(facing)).toBe('Call 100');
		expect(raiseLabel(opening, 300)).toBe('Bet 300');
		expect(raiseLabel(facing, 600)).toBe('Raise to 600');
		expect(raiseLabel(facing, 5000)).toBe('Raise to 5000 (all-in)');
		const commas = (n: number) => n.toLocaleString('en-US');
		expect(callLabel({ ...facing, call: 1250 }, commas)).toBe('Call 1,250');
		expect(raiseLabel(facing, 5000, commas)).toBe('Raise to 5,000 (all-in)');
	});
});

describe('describeEvent', () => {
	const names = (seat: number) => `S${seat}`;
	const event = (fields: Partial<TableEvent>): TableEvent => ({
		seq: 1,
		kind: 'action',
		...fields
	});

	it('words actions with what they put in', () => {
		expect(describeEvent(event({ seat: 2, action: 'raise', amount: 600, added: 500 }), names)).toBe(
			'S2 raises to 600'
		);
		expect(describeEvent(event({ seat: 1, action: 'call', amount: 600, added: 550 }), names)).toBe(
			'S1 calls 550'
		);
		expect(describeEvent(event({ seat: 3, action: 'check', amount: 0, added: 0 }), names)).toBe(
			'S3 checks'
		);
		expect(
			describeEvent(event({ seat: 0, action: 'bet', amount: 900, added: 900, all_in: true }), names)
		).toBe('S0 bets 900 and is all-in');
	});

	it('words table events and skips the rest', () => {
		expect(describeEvent(event({ kind: 'hand_started', seat: 4, hand_no: 7 }), names)).toBe(
			'Hand #7 · S4 has the button'
		);
		expect(describeEvent(event({ kind: 'sat_out', seat: 1, reason: 'away' }), names)).toBe(
			'S1 is away and sits out'
		);
		expect(describeEvent(event({ kind: 'board', street: 'turn' }), names)).toBe('Turn dealt');
		expect(describeEvent(event({ kind: 'rebuy_dropped', seat: 1, amount: 900 }), names)).toBe(
			'S1’s rebuy of 900 no longer fits and goes back to the wallet'
		);
		expect(describeEvent(event({ kind: 'turn', seat: 1 }), names)).toBeNull();
		const commas = (n: number) => n.toLocaleString('en-US');
		expect(
			describeEvent(event({ kind: 'level', added: 500, amount: 1000, count: 100 }), names, commas)
		).toBe('Blinds go up to 500/1,000 ante 100');
		expect(
			describeEvent(
				event({ kind: 'action', seat: 2, action: 'raise', amount: 2400, added: 2200 }),
				names,
				commas
			)
		).toBe('S2 raises to 2,400');
	});
});

describe('potLines', () => {
	const result = (pots: { amount: number; winners: number[] }[]): HandResult => ({
		pots: pots.map((pot) => ({ ...pot, eligible: [0, 1, 2], shares: pot.winners.map(() => 0) })),
		uncalled: null,
		showdown: true,
		shown: [],
		mucked: [],
		winnings: [],
		net: []
	});
	const names = (seat: number) => ['Ann', 'Bob', 'Cy'][seat];

	it('names one pot plainly and marks the main and side pots', () => {
		expect(potLines(result([{ amount: 300, winners: [0] }]), names)).toEqual(['Ann wins 300']);
		expect(
			potLines(
				result([
					{ amount: 600, winners: [0, 1] },
					{ amount: 200, winners: [2] }
				]),
				names
			)
		).toEqual(['Ann and Bob split 600 (main pot)', 'Cy wins 200 (side pot)']);
		expect(
			potLines(result([{ amount: 12500, winners: [0] }]), names, (n) => n.toLocaleString('en-US'))
		).toEqual(['Ann wins 12,500']);
	});
});

describe('P13.1 display-in-BB and street-aware presets', () => {
	it('formats chips and big blinds cleanly without trailing zeros', () => {
		expect(formatAmount(4250, 100, false)).toBe('4,250');
		expect(formatAmount(4250, 100, true)).toBe('42.5 BB');
		expect(formatAmount(10000, 100, true)).toBe('100 BB');
		expect(formatAmount(50, 100, true)).toBe('0.5 BB');
		expect(formatAmount(25, 100, true)).toBe('0.25 BB');
		expect(formatAmount(0, 100, true)).toBe('0 BB');
		expect(formatAmount(4250, 0, true)).toBe('4,250');

		expect(formatBlinds(50, 100, 0, false)).toBe('50/100');
		expect(formatBlinds(50, 100, 10, false)).toBe('50/100 ante 10');
		expect(formatBlinds(50, 100, 0, true)).toBe('0.5/1 BB');
		expect(formatBlinds(50, 100, 10, true)).toBe('0.5/1 BB ante 0.1 BB');
	});

	it('builds distinct preflop open, preflop 3-bet, and postflop presets without duplicates', () => {
		const preflopUnopened = { ...hand(150, 100), street: 'pre-flop' as const };
		expect(streetPresets(facing, preflopUnopened, { bigBlind: 100 })).toEqual([
			{ label: '2× BB', shortLabel: '2×', amount: 200 },
			{ label: '2.5× BB', shortLabel: '2.5×', amount: 250 },
			{ label: '3× BB', shortLabel: '3×', amount: 300 },
			{ label: '4× BB', shortLabel: '4×', amount: 400 },
			{ label: 'All-in', shortLabel: 'All-in', amount: 5000 }
		]);

		// Custom preflop BB multiples.
		expect(
			streetPresets(facing, preflopUnopened, { bigBlind: 100, preflopBb: [2.5, 3.5] }).map((p) => [
				p.shortLabel,
				p.amount
			])
		).toEqual([
			['2.5×', 250],
			['3.5×', 350],
			['All-in', 5000]
		]);

		// Preflop facing a raise to 300 offers Min, 2.5×, 3× (3-bet), Pot and All-in.
		const facingRaise: Legal = { ...facing, call: 200, min_to: 500, max_to: 10000 };
		const preflopRaised = { ...hand(450, 300), street: 'pre-flop' as const };
		expect(
			streetPresets(facingRaise, preflopRaised, { bigBlind: 100 }).map((p) => [p.label, p.amount])
		).toEqual([
			['Min', 500],
			['2.5×', 750],
			['3×', 900],
			['Pot', 950],
			['All-in', 10000]
		]);

		// Postflop offers ⅓, ½, ¾, Pot, 1.25× pot and All-in.
		expect(
			streetPresets(opening, hand(600, 0), { bigBlind: 100 }).map((p) => [
				p.label,
				p.shortLabel,
				p.amount
			])
		).toEqual([
			['⅓ pot', '1/3', 200],
			['½ pot', '1/2', 300],
			['¾ pot', '3/4', 450],
			['Pot', 'Pot', 600],
			['1.25× pot', '1.25×', 750],
			['All-in', 'All-in', 5000]
		]);

		// Clamped duplicates and values equal to All-in are deduplicated.
		const shortStack: Legal = { ...opening, min_to: 200, max_to: 350 };
		const deduped = streetPresets(shortStack, hand(600, 0), { bigBlind: 100 });
		expect(deduped.map((p) => [p.label, p.amount])).toEqual([
			['⅓ pot', 200],
			['½ pot', 300],
			['All-in', 350]
		]);
		expect(new Set(deduped.map((p) => p.amount)).size).toBe(deduped.length);
	});

	it('steps amounts by ±BB clamped to legal bounds', () => {
		expect(stepAmount(200, 100, facing)).toBe(300);
		expect(stepAmount(200, -100, facing)).toBe(200);
		expect(stepAmount(4950, 100, facing)).toBe(5000);
	});
});
