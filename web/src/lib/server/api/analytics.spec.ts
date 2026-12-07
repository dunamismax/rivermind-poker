// The analytics (P11.3) on hands worked by hand: positions, 3-bet chances, streets seen,
// showdowns and aggression, then the figures, badges and graph built from them, and the
// leaderboards' ranking and pages.
import { describe, expect, it } from 'vitest';
import { checkDown, deal, play } from '../engine/testing.ts';
import {
	analyticsOf,
	deepAnalyticsOf,
	GRAPH_POINTS,
	graphOf,
	type AnalyticsHand
} from './analytics.ts';
import type { TotalsGroup } from './hands.ts';
import { boardPage, MIN_HANDS, PAGE_SIZE, ranked, standings, UNLISTED } from './leaderboard.ts';
import { positionOf, seatStats, statsFromGroups } from './stats.ts';

const STACKS = [10_000, 10_000, 10_000, 10_000, 10_000, 10_000];

describe('seatStats', () => {
	it('names the positions from the button, at every table size', () => {
		const six = deal(STACKS, 0);
		expect([0, 1, 2, 3, 4, 5].map((seat) => positionOf(six, seat))).toEqual([
			'BTN',
			'SB',
			'BB',
			'EP',
			'MP',
			'CO'
		]);
		const nine = deal([...STACKS, 10_000, 10_000, 10_000], 4);
		expect([5, 6, 7, 8, 0, 1, 2, 3].map((seat) => positionOf(nine, seat))).toEqual([
			'SB',
			'BB',
			'EP',
			'EP',
			'EP',
			'EP',
			'MP',
			'CO'
		]);
		const three = deal([10_000, 10_000, 10_000], 2);
		expect([0, 1, 2].map((seat) => positionOf(three, seat))).toEqual(['SB', 'BB', 'BTN']);
		// Heads-up the button posts the small blind, and is the button.
		const two = deal([10_000, 10_000], 1);
		expect([0, 1].map((seat) => positionOf(two, seat))).toEqual(['BB', 'BTN']);
		// An empty seat counts for nothing.
		const gap = deal([10_000, 10_000, 10_000, null, 10_000, 10_000], 0);
		expect([4, 5].map((seat) => positionOf(gap, seat))).toEqual(['MP', 'CO']);
	});

	it('finds the chance to 3-bet, who took it, and what each seat saw', () => {
		// Seat 3 opens, 4 folds, 5 three-bets, the rest fold and 3 calls; then it checks down.
		const state = checkDown(play(deal(STACKS, 0), 'S3:r300 S4:f S5:r900 S0:f S1:f S2:f S3:c'));
		const of = (seat: number) => seatStats(state, seat);
		expect(of(3)).toMatchObject({ vpip: true, pfr: true, threeBetChance: false, threeBet: false });
		expect(of(4)).toMatchObject({ vpip: false, threeBetChance: true, threeBet: false });
		expect(of(5)).toMatchObject({ vpip: true, pfr: true, threeBetChance: true, threeBet: true });
		for (const seat of [0, 1, 2]) expect(of(seat).threeBetChance, `S${seat}`).toBe(false);
		expect(of(3)).toMatchObject({ streetSeen: 3, showdown: true, pot: 1800 + 150 });
		expect(of(4)).toMatchObject({ streetSeen: 0, showdown: false, showdownWon: false });
		expect(of(3).showdownWon !== of(5).showdownWon || of(3).showdownWon).toBe(true);
		expect(of(3).bets).toEqual([0, 0, 0]);
	});

	it('counts bets, raises and calls by street, and a fold ends what was seen', () => {
		let state = play(deal([10_000, 10_000], 0), 'S0:c S1:k');
		state = play(state, 'S1:b200 S0:r600 S1:c');
		state = play(state, 'S1:k S0:b1000 S1:f');
		expect(seatStats(state, 0)).toMatchObject({
			position: 'BTN',
			streetSeen: 2,
			bets: [1, 1, 0],
			calls: [0, 0, 0],
			showdown: false
		});
		expect(seatStats(state, 1)).toMatchObject({
			position: 'BB',
			streetSeen: 2,
			bets: [1, 0, 0],
			calls: [1, 0, 0]
		});
		// A hand won without a showdown has no showdown for anyone.
		expect(state.result?.showdown).toBe(false);
	});

	it('computes P15.2 leak metrics: cbet, fold-to-cbet, fold-to-3bet, 4-bet, steal, fold-to-steal, limp, check-raise, wwsf, and showdown/non-showdown split', () => {
		// 6-max button = 0: S3=EP, S4=MP, S5=CO, S0=BTN, S1=SB, S2=BB.
		// Hand 1: folded to CO (S5) who steals (r300), BTN folds, SB (S1) folds to steal, BB (S2) calls.
		// Flop: BB checks, CO c-bets 400, BB check-raises to 1200, CO folds.
		const h1 = play(deal(STACKS, 0), 'S3:f S4:f S5:r300 S0:f S1:f S2:c S2:k S5:b400 S2:r1200 S5:f');
		expect(seatStats(h1, 5)).toMatchObject({
			position: 'CO',
			dealtCount: 6,
			stealChance: true,
			steal: true,
			cbetChance: true,
			cbet: true,
			wwsfWon: false,
			foldedStreet: 1,
			showdownNet: 0
		});
		expect(seatStats(h1, 5).nonShowdownNet).toBe(-700);
		expect(seatStats(h1, 1)).toMatchObject({
			position: 'SB',
			foldToStealChance: true,
			foldToSteal: true,
			foldedStreet: 0
		});
		expect(seatStats(h1, 2)).toMatchObject({
			position: 'BB',
			foldToStealChance: true,
			foldToSteal: false,
			foldToCbetChance: true,
			foldToCbet: false,
			checkRaiseChances: 1,
			checkRaises: 1,
			wwsfWon: true,
			foldedStreet: null
		});

		// Hand 2: EP (S3) limps, MP (S4) opens, CO (S5) 3-bets, BTN (S0) 4-bets, SB/BB fold, EP folds, MP folds (facing 4-bet, NOT 3-bet), CO folds.
		const h2 = play(deal(STACKS, 0), 'S3:c S4:r400 S5:r1200 S0:r3000 S1:f S2:f S3:f S4:f S5:f');
		expect(seatStats(h2, 3)).toMatchObject({ limpChance: true, limp: true });
		expect(seatStats(h2, 4)).toMatchObject({
			limpChance: true,
			limp: false,
			foldToThreeBetChance: false
		});
		expect(seatStats(h2, 0)).toMatchObject({ fourBetChance: true, fourBet: true });

		// Hand 3: CO (S5) opens, BTN (S0) 3-bets, SB/BB fold, CO folds to 3-bet.
		const h3 = play(deal(STACKS, 0), 'S3:f S4:f S5:r300 S0:r900 S1:f S2:f S5:f');
		expect(seatStats(h3, 5)).toMatchObject({
			stealChance: true,
			steal: true,
			foldToThreeBetChance: true,
			foldToThreeBet: true,
			fourBetChance: true,
			fourBet: false
		});

		// Hand 4: CO opens, BB calls; flop BB checks, CO c-bets, BB folds to c-bet.
		const h4 = play(deal(STACKS, 0), 'S3:f S4:f S5:r300 S0:f S1:f S2:c S2:k S5:b300 S2:f');
		expect(seatStats(h4, 2)).toMatchObject({
			foldToCbetChance: true,
			foldToCbet: true,
			checkRaiseChances: 1,
			checkRaises: 0,
			foldedStreet: 1
		});
	});
});

/** A wallet hand for the figures, with the seat's stats as given. */
function row(n: number, net: number, over: Partial<AnalyticsHand['stats']> = {}): AnalyticsHand {
	return {
		handId: String(n),
		at: 1_000 + n,
		net,
		stats: {
			bigBlind: 100,
			vpip: false,
			pfr: false,
			position: 'BB',
			threeBetChance: false,
			threeBet: false,
			streetSeen: 0,
			showdown: false,
			showdownWon: false,
			pot: 150,
			bets: [0, 0, 0],
			calls: [0, 0, 0],
			...over
		}
	};
}

describe('analyticsOf', () => {
	const stats = statsFromGroups([], 0);

	it('works out rates, aggression, streaks and the biggest pots', () => {
		// Oldest first: won, won, lost, won, won, won; the newest are a run of three.
		const oldest = [
			row(1, 50, { streetSeen: 1, showdown: true, showdownWon: true, bets: [1, 0, 0], pot: 400 }),
			row(2, 50, { threeBetChance: true, threeBet: true, position: 'BTN', pot: 12_000 }),
			row(3, -100, { streetSeen: 3, showdown: true, calls: [1, 1, 1], bets: [0, 1, 0] }),
			row(4, 75, { threeBetChance: true, position: 'SB' }),
			row(5, 75, { streetSeen: 2, bets: [2, 1, 0], calls: [1, 0, 0], pot: 900 }),
			row(6, 75)
		];
		const a = analyticsOf([...oldest].reverse(), stats);
		expect(a.three_bet).toBe(50);
		expect(a.saw_flop).toBe(50);
		expect(a.wtsd).toBe(66.7);
		expect(a.wsd).toBe(50);
		expect(a.af).toBe(1.25); // 5 bets and raises for 4 calls
		expect(a.streets).toEqual([
			{ street: 'flop', seen: 3, bets: 3, calls: 2, af: 1.5 },
			{ street: 'turn', seen: 2, bets: 2, calls: 1, af: 2 },
			{ street: 'river', seen: 1, bets: 0, calls: 1, af: 0 }
		]);
		expect(a.streaks).toEqual({ longest_won: 3, longest_lost: 1, current: 3 });
		expect(a.biggest_pots.map((p) => p.hand_id)).toEqual(['2', '5', '1', '6', '4']);
		expect(a.bb_won).toBe(2.3); // 2.25 big blinds, to one place
		expect(a.positions.find((p) => p.position === 'BB')).toMatchObject({ hands: 4, net: 100 });
		const earned = a.badges.filter((b) => b.earned).map((b) => b.key);
		expect(earned).toEqual(['first-hand', 'showdown', 'three-bet', 'big-pot']);
		expect(a.graph.at(-1)).toEqual({ hand: 6, net: 225, bb: 2.3 });
	});

	it('gives nulls before anything counts, and every badge unearned', () => {
		const a = analyticsOf([], stats);
		expect([a.three_bet, a.saw_flop, a.wtsd, a.wsd, a.af]).toEqual([null, null, null, null, null]);
		expect(a.badges.some((b) => b.earned)).toBe(false);
		expect(a.graph).toEqual([{ hand: 0, net: 0, bb: 0 }]);
		expect(a.streaks).toEqual({ longest_won: 0, longest_lost: 0, current: 0 });
	});

	it('spreads a long graph over a few hundred points that end at the last hand', () => {
		const many = Array.from({ length: 2_345 }, (_, i) => row(i + 1, i % 3 === 0 ? -100 : 60));
		const points = graphOf(many);
		expect(points.length).toBeLessThanOrEqual(GRAPH_POINTS + 2);
		expect(points[0]).toEqual({ hand: 0, net: 0, bb: 0 });
		expect(points.at(-1)?.hand).toBe(2_345);
		expect(points.at(-1)?.net).toBe(many.reduce((n, h) => n + h.net, 0));
	});

	it('aggregates deep leak stats, blue/red/EV curves, AFq, and HU vs ring BTN splits', () => {
		const oldest = [
			row(1, 500, {
				position: 'BTN',
				dealtCount: 2,
				streetSeen: 3,
				showdown: true,
				showdownWon: true,
				allInEvNet: 320,
				showdownNet: 500,
				nonShowdownNet: 0,
				stealChance: true,
				steal: true,
				cbetChance: true,
				cbet: true,
				wwsfWon: true,
				bets: [1, 1, 0],
				calls: [0, 0, 0],
				foldedStreet: null
			}),
			row(2, -200, {
				position: 'BTN',
				dealtCount: 6,
				streetSeen: 1,
				showdown: false,
				allInEvNet: -200,
				showdownNet: 0,
				nonShowdownNet: -200,
				limpChance: true,
				limp: true,
				foldToCbetChance: true,
				foldToCbet: true,
				checkRaiseChances: 1,
				checkRaises: 0,
				bets: [0, 0, 0],
				calls: [0, 0, 0],
				foldedStreet: 1
			})
		];
		const deep = deepAnalyticsOf([...oldest].reverse(), stats);
		expect(deep.all_in_ev_net).toBe(120);
		expect(deep.all_in_ev_bb).toBe(1.2);
		expect(deep.showdown_net).toBe(500);
		expect(deep.non_showdown_net).toBe(-200);
		expect(deep.showdown_net + deep.non_showdown_net).toBe(300);
		expect(deep.cbet).toBe(100);
		expect(deep.fold_to_cbet).toBe(100);
		expect(deep.steal).toBe(100);
		expect(deep.limp).toBe(100);
		expect(deep.wwsf).toBe(50);
		expect(deep.check_raise).toBe(0);
		// 2 bets, 0 calls, 1 postflop fold -> AFq = 2/3 = 66.7%
		expect(deep.afq).toBe(66.7);
		expect(deep.streets[0]).toMatchObject({ street: 'flop', bets: 1, calls: 0, folds: 1, afq: 50 });
		// HU BTN vs 6/9-max BTN split cleanly
		expect(deep.hu_positions.find((p) => p.position === 'BTN')).toMatchObject({
			hands: 1,
			net: 500
		});
		expect(deep.ring_positions.find((p) => p.position === 'BTN')).toMatchObject({
			hands: 1,
			net: -200
		});
		expect(deep.positions.find((p) => p.position === 'BTN')).toMatchObject({
			hands: 2,
			net: 300
		});
		expect(deep.graph.at(-1)).toMatchObject({
			hand: 2,
			net: 300,
			ev_net: 120,
			showdown_net: 500,
			non_showdown_net: -200
		});
	});
});

describe('the leaderboards', () => {
	const group = (playerId: string, hands: number, net: number, bigBlind = 100): TotalsGroup => ({
		playerId,
		name: null,
		bigBlind,
		hands,
		net
	});
	const names = new Map([
		['p_a', 'Ann'],
		['p_b', 'Bo'],
		['p_c', 'Cy']
	]);

	it('sums each player at their own big blinds, and lists only those named', () => {
		const found = standings(
			[group('p_a', 50, 5_000), group('p_a', 50, 1_000, 20), group('p_x', 500, 9_999)],
			names
		);
		expect(found).toEqual([
			{ playerId: 'p_a', name: 'Ann', hands: 100, net: 6_000, bbPer100: 100 }
		]);
	});

	it('ranks by chips or by big blinds per 100 hands, needing enough hands', () => {
		const found = standings(
			[group('p_a', 120, 3_000), group('p_b', 400, 6_000), group('p_c', 99, 90_000)],
			names
		);
		expect(ranked(found, 'net', MIN_HANDS.all).map((s) => s.name)).toEqual(['Bo', 'Ann']);
		expect(ranked(found, 'bb', MIN_HANDS.all).map((s) => s.name)).toEqual(['Ann', 'Bo']);
	});

	it('pages a board and says where the asker stands, or why not', () => {
		const many = Array.from({ length: 60 }, (_, i) => ({
			playerId: `p_${i}`,
			name: `P${i}`,
			hands: 100,
			net: 1_000 - i,
			bbPer100: null
		}));
		const second = boardPage(many, {
			period: 'all',
			rank: 'net',
			page: 2,
			viewer: 'p_30',
			mine: many[30],
			barred: null
		});
		expect(second).toMatchObject({ page: 2, pages: 3, total: 60, min_hands: MIN_HANDS.all });
		expect(second.entries).toHaveLength(PAGE_SIZE);
		expect(second.entries[0].place).toBe(26);
		expect(second.entries.find((e) => e.you)?.name).toBe('P30');
		expect(second.you).toMatchObject({ place: 31, unlisted: null });
		// A page past the end is the last page.
		expect(
			boardPage(many, { ...second, page: 9, viewer: 'p_1', mine: null, barred: null }).page
		).toBe(3);
		const asGuest = {
			period: 'day',
			rank: 'net',
			page: 1,
			viewer: 'p_guest',
			mine: { playerId: 'p_guest', name: 'Guest', hands: 7, net: 500, bbPer100: 71.4 },
			barred: UNLISTED.guest
		} as const;
		const guest = boardPage(many, asGuest);
		expect(guest.you).toEqual({
			place: null,
			hands: 7,
			net: 500,
			bb_per_100: 71.4,
			unlisted: UNLISTED.guest
		});
		const few = boardPage(many, { ...asGuest, barred: null });
		expect(few.you.unlisted).toBe(UNLISTED.hands(MIN_HANDS.day - 7));
	});
});
