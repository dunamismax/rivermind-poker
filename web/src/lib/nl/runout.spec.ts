// An all-in runout a street at a time on the page (P6A.16).
import { describe, expect, it } from 'vitest';
import type {
	Card,
	HandInfo,
	HandResult,
	SeatInfo,
	TableEvent,
	TableView
} from '../protocol-v2.ts';
import { runoutBoards, runoutLog, runoutView } from './table.ts';

const card = (rank: number, suit: Card['suit']): Card => ({ rank, suit });
const BOARD = [
	card(14, 'spades'),
	card(13, 'diamonds'),
	card(7, 'hearts'),
	card(2, 'clubs'),
	card(9, 'spades')
];
const QUEENS = [card(12, 'hearts'), card(12, 'diamonds')];

function seat(n: number, stack: number, bet: number): SeatInfo {
	return {
		seat: n,
		name: `P${n}`,
		kind: 'human',
		ref: null,
		bot: null,
		stack,
		bet,
		in_hand: true,
		folded: false,
		all_in: stack === 0,
		sitting_out: false,
		leaving: false,
		connected: true,
		has_cards: true,
		cards: QUEENS
	};
}

function ended(lastStreet: HandInfo['street'], board: Card[], showdown = true): TableView {
	const result: HandResult = {
		pots: [{ amount: 20_000, eligible: [0, 1], winners: [1], shares: [20_000] }],
		uncalled: null,
		showdown,
		shown: showdown ? [0, 1] : [],
		mucked: [],
		winnings: [0, 20_000],
		net: [-10_000, 10_000]
	} as HandResult;
	const hand = {
		hand_no: 4,
		button: 0,
		small_blind_seat: 0,
		big_blind_seat: 1,
		street: 'river',
		board,
		pot: 20_000,
		current_bet: 0,
		to_act: null,
		posts: [],
		actions: [
			{ seat: 0, street: lastStreet, action: 'raise', to: 10_000, added: 9_950, all_in: true },
			{ seat: 1, street: lastStreet, action: 'call', to: 10_000, added: 9_900, all_in: true }
		],
		result
	} as unknown as HandInfo;
	return {
		seats: [seat(0, 0, 0), seat(1, 20_000, 0), null],
		hand
	} as unknown as TableView;
}

describe('an all-in runout', () => {
	it('shows the board as the last action left it, then each street but the last', () => {
		expect(runoutBoards(ended('pre-flop', BOARD))).toEqual([0, 3, 4]);
		expect(runoutBoards(ended('flop', BOARD))).toEqual([3, 4]);
		expect(runoutBoards(ended('turn', BOARD))).toEqual([4]);
		expect(runoutBoards(ended('river', BOARD))).toEqual([]);
		// Folded out, or not over: nothing to stage.
		expect(runoutBoards(ended('flop', BOARD.slice(0, 3), false))).toEqual([]);
		const open = ended('pre-flop', BOARD);
		expect(runoutBoards({ ...open, hand: { ...open.hand!, result: null } })).toEqual([]);
		expect(runoutBoards({ ...open, hand: null })).toEqual([]);
	});

	it('holds back the board, the result and the chips it paid', () => {
		const view = ended('pre-flop', BOARD);
		const flop = runoutView(view, 3);
		expect(flop.hand?.board).toEqual(BOARD.slice(0, 3));
		expect(flop.hand?.street).toBe('flop');
		expect(flop.hand?.result).toBeNull();
		expect(flop.seats.map((s) => s?.stack ?? null)).toEqual([0, 0, null]);
		expect(flop.seats[1]?.cards).toEqual(QUEENS); // the shown hands stay up
		expect(runoutView(view, 0).hand?.street).toBe('pre-flop');
		expect(runoutView(view, 4).hand?.street).toBe('turn');
		// The whole board is the view as it came.
		expect(runoutView(view, 5)).toBe(view);
		// The view it came from is untouched.
		expect(view.hand?.board).toEqual(BOARD);
		expect(view.seats[1]?.stack).toBe(20_000);
	});

	it('keeps the hand log to the last action until the runout is over', () => {
		const log = ['hand_started', 'action', 'action', 'board', 'hand_ended'].map(
			(kind, seq) => ({ kind, seq }) as TableEvent
		);
		expect(runoutLog(log).map((e) => e.kind)).toEqual(['hand_started', 'action', 'action']);
		expect(runoutLog([])).toEqual([]);
	});
});
