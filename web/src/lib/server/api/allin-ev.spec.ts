import { describe, expect, it } from 'vitest';
import { card, DECK_SIZE } from '../../engine/cards.ts';
import { evaluate } from '../../engine/evaluator.ts';
import { shuffle } from '../engine/random.ts';
import { seededRandom } from '../engine/random.testing.ts';
import { handConfig, startHand } from '../engine/state.ts';
import { play } from '../engine/testing.ts';
import { allInEvWinnings, scoreSeven } from './allin-ev.ts';

/** Build a 52-card deck dealing specific hole cards to seats and specific board cards. */
function riggedDeck(holes: readonly [string, string][], board: readonly string[]): number[] {
	const n = holes.length;
	const holeCards = holes.map(([a, b]) => [card(a), card(b)] as const);
	const boardCards = board.map(card);
	const used = new Set<number>([...holeCards.flat(), ...boardCards]);
	const filler = Array.from({ length: DECK_SIZE }, (_, c) => c).filter((c) => !used.has(c));
	let f = 0;
	const takeFiller = () => filler[f++];
	const deck = new Array<number>(DECK_SIZE).fill(-1);
	// dealOrder deals 1st card to each seat, then 2nd card to each seat.
	for (let i = 0; i < n; i++) {
		deck[i] = holeCards[i][0];
		deck[n + i] = holeCards[i][1];
	}
	deck[2 * n] = takeFiller(); // burn
	deck[2 * n + 1] = boardCards[0] ?? takeFiller();
	deck[2 * n + 2] = boardCards[1] ?? takeFiller();
	deck[2 * n + 3] = boardCards[2] ?? takeFiller();
	deck[2 * n + 4] = takeFiller(); // burn
	deck[2 * n + 5] = boardCards[3] ?? takeFiller();
	deck[2 * n + 6] = takeFiller(); // burn
	deck[2 * n + 7] = boardCards[4] ?? takeFiller();
	for (let i = 2 * n + 8; i < DECK_SIZE; i++) deck[i] = takeFiller();
	return deck;
}

describe('allin-ev', () => {
	it('scoreSeven is strictly order-isomorphic to evaluator.evaluate across random and edge hands', () => {
		const rng = seededRandom(2026);
		const deck = Array.from({ length: DECK_SIZE }, (_, c) => c);
		const samples: number[][] = [
			['As', 'Ks', 'Qs', 'Js', 'Ts', '2c', '3d'].map(card), // Royal flush
			['As', '2s', '3s', '4s', '5s', 'Kc', 'Kd'].map(card), // Wheel straight flush
			['As', 'Ah', 'Ad', 'Ac', 'Ks', 'Kh', 'Kd'].map(card), // Quads + trips
			['As', 'Ah', 'Ad', 'Ks', 'Kh', 'Kd', '2c'].map(card), // Double trips full house
			['As', 'Ah', 'Ks', 'Kh', 'Qs', 'Qh', 'Jc'].map(card), // Three pairs (Q kicker)
			['As', 'Ks', '9s', '7s', '5s', '3s', '2s'].map(card), // 7-card flush
			['As', 'Ks', 'Qs', 'Js', '9s', '8s', '2c'].map(card), // 6-card flush
			['Ah', '2d', '3c', '4s', '5h', 'Kd', 'Qc'].map(card) // Wheel straight
		];
		for (let i = 0; i < 600; i++) {
			const s = shuffle([...deck], rng);
			samples.push(s.slice(0, 7));
		}
		const scored = samples.map((cards) => ({
			cards,
			ref: evaluate(cards),
			fast: scoreSeven(cards[0], cards[1], cards[2], cards[3], cards[4], cards[5], cards[6])
		}));
		for (let i = 0; i < scored.length; i++) {
			for (let j = i + 1; j < Math.min(scored.length, i + 25); j++) {
				const a = scored[i];
				const b = scored[j];
				const refCmp = Math.sign(b.ref - a.ref); // lower ref is better
				const fastCmp = Math.sign(a.fast - b.fast); // higher fast is better
				expect(fastCmp).toBe(refCmp);
			}
		}
	});

	it('matches exact textbook preflop equities and zero-sum pot invariants', () => {
		// Heads-up button = 0, so dealOrder is [1, 0]: holes[0] goes to seat 1 (BB), holes[1] to seat 0 (BTN).
		// AA (As Ah) vs KK (Ks Kh): exact AA equity = 1403159 / 1712304 (including half of 8436 ties)
		// Wait: textbook AA (AsAh) vs KK (KsKh) exact equity is ~0.819457...
		const aaKkDeck = riggedDeck(
			[
				['Ks', 'Kh'],
				['As', 'Ah']
			],
			['2c', '7d', '9c', 'Jd', 'Kc'] // KK rivers a set, winning actual pot!
		);
		const st1 = play(
			startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck: aaKkDeck }),
			'S0:r10000 S1:c'
		);
		expect(st1.result?.tabled).toBe(true);
		expect(st1.result?.winnings).toEqual([0, 20_000]); // KK won actual showdown
		const ev1 = allInEvWinnings(st1);
		expect(ev1[0] + ev1[1]).toBeCloseTo(20_000, 6);
		// Exact AA (AsAh) vs KK (KsKh, matching both suits) equity is 0.826366...
		expect(ev1[0] / 20_000).toBeCloseTo(0.826366, 4);
		expect(ev1[1] / 20_000).toBeCloseTo(0.173634, 4);

		// Matching one suit: AsAh vs KsKd exact equity is 0.819457...
		const aaKk1Suit = riggedDeck(
			[
				['Ks', 'Kd'],
				['As', 'Ah']
			],
			['2c', '7d', '9c', 'Jd', 'Kc']
		);
		const st1b = play(
			startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck: aaKk1Suit }),
			'S0:r10000 S1:c'
		);
		const ev1b = allInEvWinnings(st1b);
		expect(ev1b[0] / 20_000).toBeCloseTo(0.819457, 4);
		expect(ev1b[1] / 20_000).toBeCloseTo(0.180543, 4);

		// Same-suit AQ vs KJ (AsQs vs KsJs): exact equity is ~0.641047 (AQ dominates spade flush draws)
		const domDeck = riggedDeck(
			[
				['Ks', 'Js'],
				['As', 'Qs']
			],
			['2h', '3h', '4d', '8c', '9d']
		);
		const st2 = play(
			startHand(handConfig(50, 100), [5_000, 5_000], 0, { deck: domDeck }),
			'S0:r5000 S1:c'
		);
		const ev2 = allInEvWinnings(st2);
		expect(ev2[0] + ev2[1]).toBeCloseTo(10_000, 6);
		expect(ev2[0] / 10_000).toBeCloseTo(0.641047, 4);
		// Verify AsQs vs KsJs exactness against brute-force C(48, 5)
		const h0 = st2.holeCards[0]!;
		const h1 = st2.holeCards[1]!;
		const dead = new Set<number>([h0[0], h0[1], h1[0], h1[1]]);
		const rem = Array.from({ length: DECK_SIZE }, (_, c) => c).filter((c) => !dead.has(c));
		let w0 = 0;
		for (let a = 0; a < rem.length - 4; a++) {
			for (let b = a + 1; b < rem.length - 3; b++) {
				for (let c = b + 1; c < rem.length - 2; c++) {
					for (let d = c + 1; d < rem.length - 1; d++) {
						for (let e = d + 1; e < rem.length; e++) {
							const s0 = scoreSeven(h0[0], h0[1], rem[a], rem[b], rem[c], rem[d], rem[e]);
							const s1 = scoreSeven(h1[0], h1[1], rem[a], rem[b], rem[c], rem[d], rem[e]);
							if (s0 > s1) w0 += 1;
							else if (s0 === s1) w0 += 0.5;
						}
					}
				}
			}
		}
		expect(ev2[0] / 10_000).toBeCloseTo(w0 / 1_712_304, 10);
	});

	it('matches brute-force C(48, 5) enumeration on suited vs pair matchup', () => {
		// Compare exactPreflopEv against direct brute-force over all 1,712,304 boards for AsKs vs QhQd.
		const deck = riggedDeck(
			[
				['Qh', 'Qd'],
				['As', 'Ks']
			],
			['2c', '3c', '4c', '5d', '9h']
		);
		const st = play(
			startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck }),
			'S0:r10000 S1:c'
		);
		const t0 = performance.now();
		const fast = allInEvWinnings(st);
		const elapsedMs = performance.now() - t0;
		expect(elapsedMs).toBeLessThan(200);

		// Brute-force all C(48, 5) boards using scoreSeven
		const h0 = st.holeCards[0]!;
		const h1 = st.holeCards[1]!;
		const dead = new Set<number>([h0[0], h0[1], h1[0], h1[1]]);
		const rem = Array.from({ length: DECK_SIZE }, (_, c) => c).filter((c) => !dead.has(c));
		let w0 = 0;
		let total = 0;
		for (let a = 0; a < rem.length - 4; a++) {
			const ca = rem[a];
			for (let b = a + 1; b < rem.length - 3; b++) {
				const cb = rem[b];
				for (let c = b + 1; c < rem.length - 2; c++) {
					const cc = rem[c];
					for (let d = c + 1; d < rem.length - 1; d++) {
						const cd = rem[d];
						for (let e = d + 1; e < rem.length; e++) {
							const ce = rem[e];
							const s0 = scoreSeven(h0[0], h0[1], ca, cb, cc, cd, ce);
							const s1 = scoreSeven(h1[0], h1[1], ca, cb, cc, cd, ce);
							if (s0 > s1) w0 += 1;
							else if (s0 === s1) w0 += 0.5;
							total += 1;
						}
					}
				}
			}
		}
		expect(total).toBe(1_712_304);
		const exactEq0 = w0 / total;
		expect(fast[0] / 20_000).toBeCloseTo(exactEq0, 10);
		expect(fast[1] / 20_000).toBeCloseTo(1 - exactEq0, 10);
	});

	it('computes exact flop and turn all-in equity and multiway side pots', () => {
		// Turn all-in: flush draw (9 outs of 44 unseen cards) vs top pair with no redraws
		// Seat 0 (BTN): As Ks, Seat 1 (BB): Qh Qd, Board: 2s 7s 9c 4d | River: 3h
		// Live cards: As Ks Qh Qd + 4 board = 8 cards -> 44 unseen rivers.
		// Seat 0 wins on 9 spades + 3 remaining Aces + 3 remaining Kings = 15 outs (Qs makes flush for S0 too! Wait: Qs is a spade -> gives S0 flush AND S1 set, S0 wins! So 9 spades + 3 Aces + 3 Kings = 15 outs / 44!)
		const turnDeck = riggedDeck(
			[
				['Qh', 'Qd'],
				['As', 'Ks']
			],
			['2s', '7s', '9c', '4d', '3h']
		);
		let st = play(
			startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck: turnDeck }),
			'S0:c S1:k'
		);
		st = play(st, 'S1:k S0:k'); // flop check-check
		st = play(st, 'S1:b9900 S0:c'); // turn all-in
		expect(st.result?.tabled).toBe(true);
		const evTurn = allInEvWinnings(st);
		expect(evTurn[0] / 20_000).toBeCloseTo(15 / 44, 10);
		expect(evTurn[1] / 20_000).toBeCloseTo(29 / 44, 10);

		// 3-way preflop all-in with main pot + side pot:
		// Button = 0, seats 0(1000), 1(3000), 2(3000). dealOrder is [1, 2, 0].
		// Main pot = 3000 (eligible: 0, 1, 2), Side pot = 4000 (eligible: 1, 2).
		const mwDeck = riggedDeck(
			[
				['Ks', 'Kh'], // seat 1
				['Qs', 'Qh'], // seat 2
				['As', 'Ah'] // seat 0 (short stack)
			],
			['2c', '7d', '9c', 'Jd', '3d']
		);
		const stMw = play(
			startHand(handConfig(50, 100), [1_000, 3_000, 3_000], 0, { deck: mwDeck }),
			'S0:r1000 S1:r3000 S2:c'
		);
		expect(stMw.result?.tabled).toBe(true);
		expect(stMw.result?.pots).toHaveLength(2);
		const evMw = allInEvWinnings(stMw);
		expect(evMw[0] + evMw[1] + evMw[2]).toBeCloseTo(7_000, 6);
		// Seat 0 can never win more than main pot (3000)
		expect(evMw[0]).toBeGreaterThan(1_800);
		expect(evMw[0]).toBeLessThan(3_000);
		// Seat 1 (KK) beats Seat 2 (QQ) heavily in the 4000 side pot
		expect(evMw[1]).toBeGreaterThan(evMw[2]);
	});

	it('returns actual winnings on river all-ins and non-all-in hands', () => {
		const deck = riggedDeck(
			[
				['Qh', 'Qd'],
				['As', 'Ks']
			],
			['2s', '7s', '9c', '4d', '3h']
		);
		let st = play(startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck }), 'S0:c S1:k');
		st = play(st, 'S1:k S0:k');
		st = play(st, 'S1:k S0:k');
		st = play(st, 'S1:b9900 S0:c'); // river all-in
		expect(st.result?.tabled).toBe(true);
		expect(allInEvWinnings(st)).toEqual(st.result?.winnings);
	});
});
