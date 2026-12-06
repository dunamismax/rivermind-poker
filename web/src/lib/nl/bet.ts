// Bet sizing and wording for the no-limit table (P3.6). Amounts are street
// totals, as the protocol's `min_to` and `max_to` are: "raise to 600" means
// the seat's bet on this street becomes 600.

import type { ActionKind, HandInfo, HandResult, Legal, TableEvent } from '../protocol-v2.ts';
import { shortCard } from './replay.ts';

export interface Preset {
	label: string;
	amount: number;
}

/** Keep an amount inside the legal range, as a whole number of chips. */
export function clampAmount(amount: number, legal: Legal): number {
	if (!Number.isFinite(amount)) return legal.min_to;
	return Math.min(legal.max_to, Math.max(legal.min_to, Math.floor(amount)));
}

/**
 * The street total for a bet or raise of `fraction` of the pot. The pot
 * counts the call first, as card rooms do: facing 100 into a pot of 250, a
 * pot-sized raise is to 100 + (250 + 100) = 450.
 */
export function potFraction(fraction: number, legal: Legal, hand: HandInfo): number {
	return hand.current_bet + fraction * (hand.pot + legal.call);
}

/** Minimum, ½ pot, ¾ pot, pot and all-in, clamped to the legal range. */
export function presets(legal: Legal, hand: HandInfo): Preset[] {
	if (legal.raise_kind === null) return [];
	const sized = (label: string, fraction: number): Preset => ({
		label,
		amount: clampAmount(potFraction(fraction, legal, hand), legal)
	});
	return [
		{ label: 'Min', amount: legal.min_to },
		sized('½ pot', 0.5),
		sized('¾ pot', 0.75),
		sized('Pot', 1),
		{ label: 'All-in', amount: legal.max_to }
	];
}

/** The text of the button that bets or raises to `amount`. */
export function raiseLabel(
	legal: Legal,
	amount: number,
	format: (n: number) => string = String
): string {
	const allIn = amount >= legal.max_to ? ' (all-in)' : '';
	const text = format(amount);
	return legal.raise_kind === 'bet' ? `Bet ${text}${allIn}` : `Raise to ${text}${allIn}`;
}

/** The text of the check or call button. */
export function callLabel(legal: Legal, format: (n: number) => string = String): string {
	return legal.can_check ? 'Check' : `Call ${format(legal.call)}`;
}

const VERBS: Record<ActionKind, string> = {
	fold: 'folds',
	check: 'checks',
	call: 'calls',
	bet: 'bets',
	raise: 'raises to'
};

/** One line for the hand log, or null for events that need no line. */
export function describeEvent(
	event: TableEvent,
	nameOf: (seat: number) => string,
	format: (n: number) => string = String
): string | null {
	const who = event.seat === null || event.seat === undefined ? '' : nameOf(event.seat);
	switch (event.kind) {
		case 'hand_started':
			return `Hand #${event.hand_no} · ${who} has the button`;
		case 'action': {
			const action = event.action as ActionKind;
			const amount = action === 'call' ? (event.added ?? 0) : (event.amount ?? 0);
			const tail = action === 'fold' || action === 'check' ? '' : ` ${format(amount)}`;
			return `${who} ${VERBS[action]}${tail}${event.all_in ? ' and is all-in' : ''}`;
		}
		case 'board':
			return `${event.street === 'flop' ? 'Flop' : event.street === 'turn' ? 'Turn' : 'River'} dealt`;
		case 'timed_out':
			return `${who} ran out of time`;
		case 'seated':
			return `${event.name ?? who} sits down with ${event.amount != null ? format(event.amount) : event.amount}`;
		case 'left':
			return `${who} leaves`;
		case 'sat_out':
			return event.reason === 'away' ? `${who} is away and sits out` : `${who} sits out`;
		case 'sat_in':
			return `${who} is back`;
		case 'rebought':
			return `${who} adds ${event.amount != null ? format(event.amount) : event.amount}`;
		case 'rebuy_dropped':
			return `${who}’s rebuy of ${event.amount != null ? format(event.amount) : event.amount} no longer fits and goes back to the wallet`;
		case 'disconnected':
			return `${who} disconnected`;
		case 'connected':
			return `${who} reconnected`;
		case 'reserved':
			return `Seat ${(event.seat ?? 0) + 1} is held for ${event.name ?? 'a player'}`;
		case 'reservation_ended':
			return event.reason === 'expired'
				? `The hold on seat ${(event.seat ?? 0) + 1} ran out`
				: null;
		case 'cards_shown':
			return event.cards?.length
				? `${who} shows ${event.cards.map(shortCard).join(' ')}`
				: `${who} shows their cards`;
		case 'cards_mucked':
			return `${who} mucks`;
		case 'eliminated':
			return event.reason === 'left'
				? `${event.name ?? who} leaves the tournament`
				: `${event.name ?? who} is out of the tournament`;
		case 'level':
			return `Blinds go up to ${format(event.added ?? 0)}/${format(event.amount ?? 0)}${event.count ? ` ante ${format(event.count)}` : ''}`;
		default:
			return null;
	}
}

/**
 * One line for each pot of a settled hand, under the table: "Ann wins 300",
 * "Ann and Bob split 600 (main pot)", "Cy wins 200 (side pot)".
 */
export function potLines(
	result: HandResult,
	nameOf: (seat: number) => string,
	format: (n: number) => string = String
): string[] {
	return result.pots.map(
		(pot, i) =>
			`${pot.winners.map(nameOf).join(' and ')} ${pot.winners.length > 1 ? 'split' : 'wins'} ${format(pot.amount)}${result.pots.length > 1 ? (i === 0 ? ' (main pot)' : ' (side pot)') : ''}`
	);
}
