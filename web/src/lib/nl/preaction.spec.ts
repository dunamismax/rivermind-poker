import { describe, expect, test } from 'vitest';
import type { Legal, SeatInfo, TableView } from '../protocol-v2.ts';
import {
	currentCallCost,
	offersPreActions,
	preActionMove,
	preActionStillValid,
	resolveSafePreAction,
	safePreActionOptions
} from './preaction.ts';

const seat = (n: number, change: Partial<SeatInfo> = {}): SeatInfo => ({
	seat: n,
	name: `P${n}`,
	kind: 'human',
	ref: `r${n}`,
	bot: null,
	stack: 1000,
	bet: 0,
	in_hand: true,
	folded: false,
	all_in: false,
	sitting_out: false,
	leaving: false,
	connected: true,
	has_cards: true,
	cards: null,
	...change
});

function view(
	change: { me?: Partial<SeatInfo>; turn?: number | null; result?: boolean; hand?: boolean } = {}
): TableView {
	return {
		table_id: 't1',
		name: 'Table',
		seq: 1,
		server_time: 1000,
		settings: {
			seat_count: 3,
			small_blind: 50,
			big_blind: 100,
			ante: 0,
			min_buy_in: 4000,
			max_buy_in: 10000,
			action_seconds: 20,
			time_bank_seconds: 30
		},
		seats: [seat(0, change.me), seat(1), seat(2)],
		hand:
			change.hand === false
				? null
				: ({
						hand_no: 3,
						button: 0,
						small_blind_seat: 1,
						big_blind_seat: 2,
						street: 'pre-flop',
						board: [],
						pot: 150,
						current_bet: 100,
						to_act: change.turn ?? 1,
						posts: [],
						actions: [],
						result: change.result ? ({ winnings: [0, 150, 0] } as never) : null
					} as TableView['hand']),
		turn: change.turn === null ? null : ({ seat: change.turn ?? 1, seq: 7 } as TableView['turn']),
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
		waitlist: 0
	} as TableView;
}

const legal = (change: Partial<Legal> = {}): Legal => ({
	can_fold: true,
	can_check: false,
	call: 100,
	raise_kind: 'raise',
	min_to: 200,
	max_to: 1000,
	...change
});

describe('acting ahead of the turn (P6.5)', () => {
	test('is offered while another seat acts and the guest holds cards with chips behind', () => {
		expect(offersPreActions(view())).toBe(true);
		expect(offersPreActions(view({ turn: 0 }))).toBe(false);
		expect(offersPreActions(view({ turn: null }))).toBe(false);
		expect(offersPreActions(view({ me: { folded: true, in_hand: false } }))).toBe(false);
		expect(offersPreActions(view({ me: { all_in: true } }))).toBe(false);
		expect(offersPreActions(view({ me: { has_cards: false, in_hand: false } }))).toBe(false);
		expect(offersPreActions(view({ result: true }))).toBe(false);
		expect(offersPreActions(view({ hand: false }))).toBe(false);
		const watching = view();
		watching.you.seat = null;
		expect(offersPreActions(watching)).toBe(false);
	});

	test('checks when it can, and otherwise folds or calls', () => {
		expect(preActionMove('check-fold', legal({ can_check: true, can_fold: false, call: 0 }))).toBe(
			'check'
		);
		expect(preActionMove('call-any', legal({ can_check: true, can_fold: false, call: 0 }))).toBe(
			'check'
		);
		expect(preActionMove('check-fold', legal())).toBe('fold');
		expect(preActionMove('call-any', legal())).toBe('call');
		// A call that puts the guest all-in is still a call.
		expect(preActionMove('call-any', legal({ call: 1000, raise_kind: null }))).toBe('call');
	});
});

describe('safer pre-actions (P13.1)', () => {
	test('offers Check/fold, Check, Call any when facing no bet, and Fold + Call <exact> when facing a bet', () => {
		const noBet = view({ me: { bet: 100 } });
		expect(currentCallCost(noBet)).toBe(0);
		expect(safePreActionOptions(noBet).map((o) => o.label)).toEqual([
			'Check/fold',
			'Check',
			'Call any'
		]);

		const facingBet = view({ me: { bet: 0, stack: 1000 } });
		expect(currentCallCost(facingBet)).toBe(100);
		expect(safePreActionOptions(facingBet, (n) => `${n / 100} BB`).map((o) => o.label)).toEqual([
			'Check/fold',
			'Fold',
			'Call 1 BB',
			'Call any'
		]);
	});

	test('auto-cancels Check if bet into and Call <exact> if raised', () => {
		const noBet = view({ me: { bet: 100 } });
		const raised = view({ me: { bet: 100 } });
		raised.hand!.current_bet = 300;

		expect(preActionStillValid({ kind: 'check' }, noBet)).toBe(true);
		expect(preActionStillValid({ kind: 'check' }, raised)).toBe(false);

		expect(preActionStillValid({ kind: 'call-exact', amount: 200 }, raised)).toBe(true);
		const reraised = view({ me: { bet: 100 } });
		reraised.hand!.current_bet = 600;
		expect(preActionStillValid({ kind: 'call-exact', amount: 200 }, reraised)).toBe(false);

		// Resolution at turn arrival enforces the exact same safety guards.
		expect(resolveSafePreAction({ kind: 'check' }, legal({ can_check: true, call: 0 }))).toBe(
			'check'
		);
		expect(resolveSafePreAction({ kind: 'check' }, legal({ can_check: false, call: 100 }))).toBe(
			null
		);
		expect(
			resolveSafePreAction(
				{ kind: 'call-exact', amount: 100 },
				legal({ can_check: false, call: 100 })
			)
		).toBe('call');
		expect(
			resolveSafePreAction(
				{ kind: 'call-exact', amount: 100 },
				legal({ can_check: false, call: 300 })
			)
		).toBe(null);
		expect(
			resolveSafePreAction({ kind: 'fold' }, legal({ can_check: true, can_fold: false, call: 0 }))
		).toBe(null);
		expect(resolveSafePreAction({ kind: 'fold' }, legal({ can_fold: true }))).toBe('fold');
		expect(resolveSafePreAction({ kind: 'call-any' }, legal({ call: 900 }))).toBe('call');
		expect(resolveSafePreAction({ kind: 'check-fold' }, legal({ can_check: false }))).toBe('fold');
	});
});
