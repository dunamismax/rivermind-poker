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
