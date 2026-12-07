// Acting ahead of the turn (P6.5): a seated guest still in the hand may tick
// “Check/fold” or “Call any” while another seat acts, and the page takes that
// action for them as soon as their turn comes. The choice is used once and is
// gone at the next hand. Nothing here is sent until the turn: the server knows
// nothing of it, so a ticked box costs nothing if the guest changes their mind.
// The iPhone app ports this file (`PreAction.swift`), held to it by display.json.
import type { ActionKind, Legal, TableView } from '../protocol-v2.ts';

export const PRE_ACTIONS = ['check-fold', 'call-any'] as const;
export type PreAction = (typeof PRE_ACTIONS)[number];

export const PRE_ACTION_TEXT: Record<PreAction, string> = {
	'check-fold': 'Check/fold',
	'call-any': 'Call any'
};

export const PRE_ACTION_HINT: Record<PreAction, string> = {
	'check-fold': 'Check if you can, or else fold, when your turn comes',
	'call-any': 'Check if you can, or else call whatever has been bet, when your turn comes'
};

/**
 * Whether the guest may choose an action ahead of their turn: the hand is under
 * way, they hold cards in it with chips behind, and the table waits on someone else.
 */
export function offersPreActions(view: TableView): boolean {
	const seat = view.you.seat;
	if (seat === null || !view.hand || view.hand.result) return false;
	const me = view.seats[seat];
	if (!me || !me.in_hand || me.folded || me.all_in || !me.has_cards) return false;
	return view.turn !== null && view.turn.seat !== seat;
}

/** The action a choice takes once the turn has come, with these legal actions. */
export function preActionMove(choice: PreAction, legal: Legal): ActionKind {
	if (legal.can_check) return 'check';
	return choice === 'check-fold' ? 'fold' : 'call';
}

/**
 * Expanded safer pre-actions for Web (P13.1):
 * - `check-fold`: check if free, otherwise fold
 * - `check`: check only; auto-cancels if someone bets into you
 * - `fold`: fold when facing a bet; auto-cancels if you can check for free
 * - `call-exact`: call the exact price shown when ticked; auto-cancels if a raise increases it
 * - `call-any`: check or call whatever has been bet
 * Kept separate from `PRE_ACTIONS` / `preActionMove` so `ios-display.spec.ts` stays in parity.
 */
export type SafePreAction =
	| { kind: 'check-fold' }
	| { kind: 'check' }
	| { kind: 'fold' }
	| { kind: 'call-exact'; amount: number }
	| { kind: 'call-any' };

export interface PreActionOption {
	id: string;
	choice: SafePreAction;
	label: string;
	hint: string;
}

/** Chips currently needed for the viewer to call, capped by their remaining stack. */
export function currentCallCost(view: TableView): number {
	const seat = view.you.seat;
	if (seat === null || !view.hand || view.hand.result) return 0;
	const me = view.seats[seat];
	if (!me) return 0;
	return Math.min(me.stack, Math.max(0, view.hand.current_bet - me.bet));
}

/** Whether two safe pre-action selections represent the same option. */
export function sameSafePreAction(a: SafePreAction | null, b: SafePreAction | null): boolean {
	if (a === null || b === null) return a === b;
	if (a.kind !== b.kind) return false;
	if (a.kind === 'call-exact' && b.kind === 'call-exact') return a.amount === b.amount;
	return true;
}

/**
 * Available pre-action choices for the current waiting state.
 * Facing no bet (`toCall === 0`): Check/fold, Check, Call any.
 * Facing a bet (`toCall > 0`): Check/fold, Fold, Call <exact>, Call any.
 */
export function safePreActionOptions(
	view: TableView,
	format: (n: number) => string = String
): PreActionOption[] {
	if (!offersPreActions(view)) return [];
	const toCall = currentCallCost(view);
	if (toCall === 0) {
		return [
			{
				id: 'check-fold',
				choice: { kind: 'check-fold' },
				label: 'Check/fold',
				hint: 'Check if you can, or else fold, when your turn comes'
			},
			{
				id: 'check',
				choice: { kind: 'check' },
				label: 'Check',
				hint: 'Check when your turn comes; cancels automatically if someone bets'
			},
			{
				id: 'call-any',
				choice: { kind: 'call-any' },
				label: 'Call any',
				hint: 'Check if you can, or else call whatever has been bet, when your turn comes'
			}
		];
	}
	return [
		{
			id: 'check-fold',
			choice: { kind: 'check-fold' },
			label: 'Check/fold',
			hint: 'Check if you can, or else fold, when your turn comes'
		},
		{
			id: 'fold',
			choice: { kind: 'fold' },
			label: 'Fold',
			hint: 'Fold when your turn comes; cancels if you can check for free'
		},
		{
			id: 'call-exact',
			choice: { kind: 'call-exact', amount: toCall },
			label: `Call ${format(toCall)}`,
			hint: `Call exactly ${format(toCall)}; cancels automatically if a raise increases the price`
		},
		{
			id: 'call-any',
			choice: { kind: 'call-any' },
			label: 'Call any',
			hint: 'Call whatever has been bet when your turn comes'
		}
	];
}

/**
 * Whether a queued pre-action is still valid while waiting for our turn.
 * Immediately cancels `check` if someone bets into us, `call-exact` if the call price changes,
 * and `fold` if the street moves on so checking is free again.
 */
export function preActionStillValid(choice: SafePreAction, view: TableView): boolean {
	const toCall = currentCallCost(view);
	switch (choice.kind) {
		case 'check':
			return toCall === 0;
		case 'call-exact':
			return toCall > 0 && toCall === choice.amount;
		case 'fold':
			return toCall > 0;
		case 'check-fold':
		case 'call-any':
			return true;
	}
}

/**
 * Resolve a queued safe pre-action once the turn arrives, or return `null` to auto-cancel
 * and hand control back to the player (with the normal turn chime and focus).
 */
export function resolveSafePreAction(choice: SafePreAction, legal: Legal): ActionKind | null {
	switch (choice.kind) {
		case 'check-fold':
			return legal.can_check ? 'check' : 'fold';
		case 'check':
			return legal.can_check ? 'check' : null;
		case 'fold':
			return legal.can_fold ? 'fold' : null;
		case 'call-exact':
			return !legal.can_check && legal.call === choice.amount ? 'call' : null;
		case 'call-any':
			return legal.can_check ? 'check' : 'call';
	}
}
