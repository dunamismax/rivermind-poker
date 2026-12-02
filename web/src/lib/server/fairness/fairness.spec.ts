// The shuffle proved fair (P7.9): the exact odds against counts any reader can
// check, the statistics against known values, a quick run of the live dealer's
// tests through Table.startHand, and generators biased on purpose failing them.
// The long run is `node scripts/fairness.ts dealer`, recorded in docs/fairness.md.
import { describe, expect, it } from 'vitest';
import ODDS from '../../fairness-odds.json' with { type: 'json' };
import { card } from '../../engine/cards.ts';
import { cryptoDealer } from '../table/runner.ts';
import { parseCardList, poissonAtLeast, quadsDealt } from './audit.ts';
import { BIASED, dealHands, mergeRare, testRun } from './dealer.ts';
import {
	anyonePocketPair,
	anyoneQuads,
	anyoneQuadsOfRank,
	categoryCounts,
	choose,
	fraction,
	toNumber
} from './odds.ts';
import { chiSquareP, gammaQ, logGamma } from './stats.ts';

const ALPHA = 1e-6;
// Counting and dealing take seconds, more on a loaded machine.
const SLOW = 180_000;
const SEVEN = ODDS.sevenCards.counts.map((c) =>
	toNumber(fraction(BigInt(c), BigInt(ODDS.sevenCards.total)))
);

describe('exact odds', { timeout: SLOW }, () => {
	it('counts every five-card hand into the textbook categories', () => {
		expect(categoryCounts(5).map(Number)).toEqual([
			40, 624, 3_744, 5_108, 10_200, 54_912, 123_552, 1_098_240, 1_302_540
		]);
	});

	it('records the seven-card categories, which sum to C(52, 7)', () => {
		const counts = ODDS.sevenCards.counts.map(BigInt);
		expect(String(counts.reduce((a, b) => a + b, 0n))).toBe(String(choose(52, 7)));
		// The published counts (straight flush includes the royal flush).
		expect(counts.map(Number)).toEqual([
			41_584, 224_848, 3_473_184, 4_047_644, 6_180_020, 6_461_620, 31_433_400, 58_627_800,
			23_294_460
		]);
	});

	it('gives pocket pairs for one player and for anyone at a table', () => {
		expect(anyonePocketPair(1, 1)).toEqual({ num: 1n, den: 221n });
		expect(anyonePocketPair(1, 13)).toEqual({ num: 1n, den: 17n });
		// Two players: one or the other holds aces, less both (6 × 1 of 1326 × 1225).
		const two = 2 * (6 / 1326) - 6 / (1326 * 1225);
		expect(toNumber(anyonePocketPair(2, 1))).toBeCloseTo(two, 15);
		for (let n = 2; n <= 9; n++) {
			expect(ODDS.anyone[n as 2].aces).toBe(fractionText(anyonePocketPair(n, 1)));
			expect(ODDS.anyone[n as 2].anyPair).toBe(fractionText(anyonePocketPair(n, 13)));
		}
	});

	it('gives four of a kind for one player as the seven-card count', () => {
		// One player alone: the seven-card count of four of a kind, and a thirteenth of it per rank.
		expect(anyoneQuads(1)).toEqual(fraction(224_848n, choose(52, 7)));
		expect(anyoneQuadsOfRank(1)).toEqual(fraction(224_848n / 13n, choose(52, 7)));
		expect(ODDS.anyone[9].quadsOfRank).toBe('11/10829');
		for (const n of [2, 9]) expect(ODDS.anyone[n as 2].anyQuads).toBe(fractionText(anyoneQuads(n)));
	});
});

function fractionText(f: { num: bigint; den: bigint }): string {
	return `${f.num}/${f.den}`;
}

describe('statistics', () => {
	it('matches known values', () => {
		expect(Math.exp(logGamma(10))).toBeCloseTo(362_880, 6);
		expect(logGamma(0.5)).toBeCloseTo(Math.log(Math.sqrt(Math.PI)), 12);
		expect(chiSquareP(3.841458820694124, 1)).toBeCloseTo(0.05, 10);
		expect(chiSquareP(15.50731305586545, 8)).toBeCloseTo(0.05, 10);
		expect(chiSquareP(2, 2)).toBeCloseTo(Math.exp(-1), 12);
		expect(gammaQ(1, 3)).toBeCloseTo(Math.exp(-3), 12);
		// Large degrees of freedom: the median is near df (1 − 2 / 9df)³.
		const df = 2_601;
		expect(chiSquareP(df * (1 - 2 / (9 * df)) ** 3, df)).toBeCloseTo(0.5, 3);
		expect(poissonAtLeast(0, 3)).toBe(1);
		expect(poissonAtLeast(1, 3)).toBeCloseTo(1 - Math.exp(-3), 12);
		expect(poissonAtLeast(3, 3)).toBeCloseTo(1 - Math.exp(-3) * (1 + 3 + 4.5), 12);
		// A large mean, where e^-mean underflows: about 1.63 standard deviations out.
		const big = poissonAtLeast(26_661, 26_395.64);
		expect(big).toBeGreaterThan(0.04);
		expect(big).toBeLessThan(0.07);
	});
});

describe('the live dealer through Table.startHand', { timeout: SLOW }, () => {
	const HANDS = 30_000;

	it('passes every test', () => {
		const results = testRun(dealHands(HANDS, cryptoDealer), SEVEN);
		for (const r of results) expect(r.p, `${r.name} p = ${r.p}`).toBeGreaterThanOrEqual(ALPHA);
	});

	it('fails with an off-by-one Fisher–Yates or a modulo-biased draw', () => {
		for (const [name, generator] of Object.entries(BIASED)) {
			const results = testRun(dealHands(HANDS, generator), SEVEN);
			const positions = results.find((r) => r.name === 'positions')!;
			expect(positions.p, `${name} positions`).toBeLessThan(1e-12);
		}
	});
});

describe('the audit of stored deals', () => {
	it('reads stored decks and finds four of a kind run out', () => {
		expect(parseCardList(['As'])).toBeNull();
		const order = ['As', '2c', 'Ad', '3c', '4c', 'Ah', 'Ac', 'Kd', '5c', 'Kh', '6c', 'Ks'];
		const rest = [];
		for (const r of '23456789TJQKA')
			for (const s of 'cdhs') if (!order.includes(r + s)) rest.push(r + s);
		const deck = parseCardList([...order, ...rest])!;
		expect(deck.slice(0, 3)).toEqual([card('As'), card('2c'), card('Ad')]);
		// Two players: holes As Ad and 2c 3c (places 0 and 2, 1 and 3); burn 4c, board Ah Ac Kd,
		// burn 5c, Kh, burn 6c, Ks.
		expect(quadsDealt(deck, 2)).toEqual({ any: true, aces: true });
		expect(quadsDealt(deck, 3).any).toBe(false);
	});
});

describe('merging rare categories', () => {
	it('merges from the rare end until each bin expects five', () => {
		expect(mergeRare([1, 0, 4, 9], [0.5, 2, 6, 10])).toEqual([
			[5, 9],
			[8.5, 10]
		]);
		expect(mergeRare([1, 2, 3], [10, 10, 1])).toEqual([
			[1, 5],
			[10, 11]
		]);
		expect(mergeRare([2], [1])).toEqual([[2], [1]]);
	});
});
