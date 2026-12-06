import { describe, expect, it } from 'vitest';
import type { HandInfo, SeatInfo, TableView, TournamentInfo } from '../protocol-v2.ts';
import {
	actionBadge,
	chips,
	leaveWarning,
	logLines,
	pendingRebuyText,
	richLogLines,
	seatPotContribution,
	timeBankText
} from './table.ts';

function seat(seatNo: number, over: Partial<SeatInfo> = {}): SeatInfo {
	return {
		seat: seatNo,
		name: `Player ${seatNo}`,
		kind: 'human',
		ref: `r_${seatNo}`,
		bot: null,
		stack: 4000,
		bet: 0,
		in_hand: true,
		folded: false,
		all_in: false,
		sitting_out: false,
		leaving: false,
		connected: true,
		has_cards: true,
		cards: null,
		...over
	};
}

function hand(over: Partial<HandInfo> = {}): HandInfo {
	return {
		hand_no: 1,
		button: 0,
		small_blind_seat: 0,
		big_blind_seat: 1,
		street: 'pre-flop',
		board: [],
		pot: 150,
		current_bet: 100,
		to_act: 0,
		posts: [
			{ seat: 0, kind: 'small_blind', amount: 50, all_in: false },
			{ seat: 1, kind: 'big_blind', amount: 100, all_in: false }
		],
		actions: [],
		result: null,
		...over
	};
}

function view(over: Partial<TableView> = {}): TableView {
	return {
		table_id: 't1',
		name: 'Table',
		seq: 1,
		server_time: 1000,
		settings: {
			seat_count: 2,
			small_blind: 50,
			big_blind: 100,
			ante: 0,
			min_buy_in: 4000,
			max_buy_in: 10000,
			action_seconds: 20,
			time_bank_seconds: 30
		},
		seats: [seat(0, { bet: 50 }), seat(1, { bet: 100 })],
		hand: hand(),
		turn: null,
		you: {
			player_id: 'p_0',
			seat: 0,
			legal: null,
			time_bank: 30,
			pending_rebuy: 0,
			sitting_out: false,
			sitting_out_next: false,
			hold: null,
			waitlist_position: null
		},
		private: false,
		invite: null,
		holds: [],
		waitlist: 0,
		...over
	};
}

const tournament = (status: TournamentInfo['status']): TournamentInfo => ({
	status,
	buy_in: 1000,
	start_stack: 1500,
	level_seconds: 180,
	level: 1,
	small_blind: 10,
	big_blind: 20,
	ante: 0,
	next: null,
	next_level_at: null,
	started_at: 500,
	finished_at: null,
	seats: 6,
	entrants: 6,
	left: 6,
	pool: 6000,
	payouts: [3900, 2100],
	places: [],
	host: true,
	fill: 'heuristic'
});

describe('leaveWarning and seatPotContribution', () => {
	it('warns when seated in a running tournament, even between hands', () => {
		const betweenHands = view({ hand: null, tournament: tournament('running') });
		expect(leaveWarning(betweenHands)).toBe('tournament');
		// Registering or finished tournaments do not warn.
		expect(leaveWarning(view({ hand: null, tournament: tournament('registering') }))).toBeNull();
		expect(leaveWarning(view({ hand: null, tournament: tournament('finished') }))).toBeNull();
		// Eliminated spectators do not warn.
		expect(
			leaveWarning(
				view({
					hand: null,
					tournament: tournament('running'),
					you: { ...view().you, seat: null }
				})
			)
		).toBeNull();
	});

	it('warns mid-hand only while still in the hand with chips in the pot', () => {
		// Posted small blind of 50.
		expect(seatPotContribution(view(), 0)).toBe(50);
		expect(leaveWarning(view())).toBe('in_hand');

		// Added a call on top of the small blind.
		const called = view({
			hand: hand({
				actions: [
					{ seat: 0, street: 'pre-flop', action: 'call', to: 100, added: 50, all_in: false }
				]
			})
		});
		expect(seatPotContribution(called, 0)).toBe(100);
		expect(leaveWarning(called)).toBe('in_hand');

		// Already folded: safe to leave.
		expect(leaveWarning(view({ seats: [seat(0, { folded: true, bet: 50 }), seat(1)] }))).toBeNull();

		// No chips committed yet (e.g., button in 3-handed before acting).
		const noChips = view({
			seats: [seat(0, { bet: 0 }), seat(1)],
			hand: hand({ posts: [{ seat: 1, kind: 'big_blind', amount: 100, all_in: false }] })
		});
		expect(seatPotContribution(noChips, 0)).toBe(0);
		expect(leaveWarning(noChips)).toBeNull();

		// Settled hand: safe to leave.
		const settled = view({
			hand: hand({
				result: {
					pots: [],
					uncalled: null,
					showdown: false,
					shown: [],
					mucked: [],
					winnings: [150, 0],
					net: [100, -100]
				}
			})
		});
		expect(leaveWarning(settled)).toBeNull();
	});
});

describe('table formatting', () => {
	it('formats pending rebuys and hand log lines with commas when asked', () => {
		expect(pendingRebuyText(view({ you: { ...view().you, pending_rebuy: 1500 } }))).toBe(
			'+1,500 after this hand'
		);
		const lines = logLines(
			[
				{ seq: 1, kind: 'seated', seat: 0, name: 'Ann', amount: 10000, who: 'Ann' },
				{ seq: 2, kind: 'action', seat: 0, action: 'raise', amount: 1200, added: 1150, who: 'Ann' }
			],
			view(),
			chips
		);
		expect(lines.map((l) => l.text)).toEqual(['Ann raises to 1,200', 'Ann sits down with 10,000']);
	});

	it('enriches hand log lines with dealt board cards and pot winners (P13.2)', () => {
		const lines = richLogLines(
			[
				{ seq: 1, kind: 'hand_started', seat: 0, hand_no: 4, who: 'Ann' },
				{
					seq: 2,
					kind: 'board',
					street: 'flop',
					cards: [
						{ rank: 14, suit: 'spades' },
						{ rank: 13, suit: 'diamonds' },
						{ rank: 7, suit: 'clubs' }
					],
					who: null
				},
				{
					seq: 3,
					kind: 'board',
					street: 'turn',
					cards: [{ rank: 4, suit: 'hearts' }],
					who: null
				},
				{
					seq: 4,
					kind: 'hand_ended',
					hand_no: 4,
					who: null,
					pots: ['Ann wins 1,200']
				}
			],
			view(),
			chips
		);
		expect(lines.map((l) => l.text)).toEqual([
			'Ann wins 1,200',
			'Turn: 4♥',
			'Flop: A♠ K♦ 7♣',
			'Hand #4 · Ann has the button'
		]);
	});

	it('produces transient seat action badges and time-bank reserve labels (P13.2)', () => {
		expect(actionBadge({ seq: 1, kind: 'action', seat: 0, action: 'check' })).toEqual({
			label: 'Check',
			kind: 'check'
		});
		expect(actionBadge({ seq: 2, kind: 'action', seat: 0, action: 'call', added: 100 })).toEqual({
			label: 'Call',
			kind: 'call'
		});
		expect(actionBadge({ seq: 3, kind: 'action', seat: 0, action: 'bet', amount: 200 })).toEqual({
			label: 'Bet',
			kind: 'bet'
		});
		expect(actionBadge({ seq: 4, kind: 'action', seat: 0, action: 'raise', amount: 600 })).toEqual({
			label: 'Raise',
			kind: 'raise'
		});
		expect(actionBadge({ seq: 5, kind: 'action', seat: 0, action: 'fold' })).toEqual({
			label: 'Fold',
			kind: 'fold'
		});
		expect(
			actionBadge({ seq: 6, kind: 'action', seat: 0, action: 'raise', amount: 4000, all_in: true })
		).toEqual({
			label: 'All-in',
			kind: 'all_in'
		});
		expect(actionBadge({ seq: 7, kind: 'board', street: 'flop' })).toBeNull();

		expect(timeBankText(view())).toBe('Bank 30s');
		expect(timeBankText(view({ you: { ...view().you, time_bank: 12.2 } }))).toBe('Bank 13s');
		expect(timeBankText(view({ you: { ...view().you, time_bank: 0 } }))).toBe('Bank 0s');
		expect(
			timeBankText(view({ settings: { ...view().settings, time_bank_seconds: 0 } }))
		).toBeNull();
		expect(timeBankText(view({ you: { ...view().you, seat: null } }))).toBeNull();
	});
});
