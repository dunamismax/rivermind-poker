// Bet sizing and wording for the no-limit table (P3.6). Amounts are street
// totals, as the protocol's `min_to` and `max_to` are: "raise to 600" means
// the seat's bet on this street becomes 600.

import type { ActionKind, HandInfo, HandResult, Legal, TableEvent } from '../protocol-v2.ts';
import { shortCard } from './replay.ts';

export interface Preset {
	label: string;
	amount: number;
}

export interface StreetPreset extends Preset {
	/** Compact face text shown on the button; `label` is used for accessibility. */
	shortLabel: string;
}

export interface StreetPresetOptions {
	bigBlind: number;
	preflopBb?: readonly number[];
	postflopPct?: readonly number[];
}

/** Format a big-blind count cleanly without trailing zeros (e.g. `42.5`, `100`, `0.5`). */
export function formatBbNumber(bb: number): string {
	if (!Number.isFinite(bb) || bb === 0) return '0';
	if (Math.abs(bb - Math.round(bb)) < 1e-6) return Math.round(bb).toLocaleString('en-US');
	const digits = Math.abs(bb) < 1 ? 2 : 1;
	return bb.toLocaleString('en-US', { maximumFractionDigits: digits });
}

/** Format a chip amount as either raw comma-grouped chips or big blinds (P13.1). */
export function formatAmount(amount: number, bigBlind: number, displayInBb: boolean): string {
	if (!displayInBb || !Number.isFinite(bigBlind) || bigBlind <= 0) {
		return amount.toLocaleString('en-US');
	}
	return `${formatBbNumber(amount / bigBlind)} BB`;
}

/** Format blinds and optional ante in raw chips or big blinds (P13.1). */
export function formatBlinds(
	smallBlind: number,
	bigBlind: number,
	ante: number,
	displayInBb: boolean
): string {
	if (!displayInBb || !Number.isFinite(bigBlind) || bigBlind <= 0) {
		const base = `${smallBlind.toLocaleString('en-US')}/${bigBlind.toLocaleString('en-US')}`;
		return ante > 0 ? `${base} ante ${ante.toLocaleString('en-US')}` : base;
	}
	const base = `${formatBbNumber(smallBlind / bigBlind)}/${formatBbNumber(bigBlind / bigBlind)} BB`;
	return ante > 0 ? `${base} ante ${formatBbNumber(ante / bigBlind)} BB` : base;
}

/** Step a chip amount by `delta` (for example ±1 BB), clamped to the legal range (P13.1). */
export function stepAmount(current: number, delta: number, legal: Legal): number {
	return clampAmount(current + delta, legal);
}

const DEFAULT_PREFLOP_BB = [2, 2.5, 3, 4];
const DEFAULT_POSTFLOP_PCT = [33, 50, 75, 100, 125];

function multText(mult: number): string {
	const rounded = Math.round(mult * 100) / 100;
	return Number.isInteger(rounded) ? String(rounded) : String(rounded);
}

function postflopLabels(pct: number): { label: string; shortLabel: string; fraction: number } {
	if (pct === 33) return { label: '⅓ pot', shortLabel: '1/3', fraction: 1 / 3 };
	if (pct === 50) return { label: '½ pot', shortLabel: '1/2', fraction: 0.5 };
	if (pct === 67) return { label: '⅔ pot', shortLabel: '2/3', fraction: 2 / 3 };
	if (pct === 75) return { label: '¾ pot', shortLabel: '3/4', fraction: 0.75 };
	if (pct === 100) return { label: 'Pot', shortLabel: 'Pot', fraction: 1 };
	if (pct > 100) {
		const m = multText(pct / 100);
		return { label: `${m}× pot`, shortLabel: `${m}×`, fraction: pct / 100 };
	}
	return { label: `${pct}% pot`, shortLabel: `${pct}%`, fraction: pct / 100 };
}

/**
 * Street-aware, customizable bet presets without duplicate clamped buttons (P13.1):
 * - Preflop unopened: BB multiples (default 2×, 2.5×, 3×, 4× BB) + All-in
 * - Preflop facing a raise: Min, 2.5×, 3× (3-bet), Pot + All-in
 * - Postflop: pot fractions (default ⅓, ½, ¾, Pot, 1.25× pot) + All-in
 * Kept separate from `presets()` so `ios-display.spec.ts` / `display.json` stays unchanged.
 */
export function streetPresets(
	legal: Legal,
	hand: HandInfo,
	options: StreetPresetOptions
): StreetPreset[] {
	if (legal.raise_kind === null || legal.max_to < legal.min_to) return [];
	if (legal.max_to === legal.min_to) {
		return [{ label: 'All-in', shortLabel: 'All-in', amount: legal.max_to }];
	}

	const bb = options.bigBlind > 0 ? options.bigBlind : Math.max(1, hand.current_bet);
	const candidates: StreetPreset[] = [];

	if (hand.street === 'pre-flop') {
		if (hand.current_bet <= bb) {
			const mults = options.preflopBb?.length ? options.preflopBb : DEFAULT_PREFLOP_BB;
			for (const mult of mults) {
				const text = multText(mult);
				candidates.push({
					label: `${text}× BB`,
					shortLabel: `${text}×`,
					amount: clampAmount(Math.round(mult * bb), legal)
				});
			}
		} else {
			candidates.push(
				{ label: 'Min', shortLabel: 'Min', amount: legal.min_to },
				{
					label: '2.5×',
					shortLabel: '2.5×',
					amount: clampAmount(Math.round(2.5 * hand.current_bet), legal)
				},
				{
					label: '3×',
					shortLabel: '3×',
					amount: clampAmount(Math.round(3 * hand.current_bet), legal)
				},
				{
					label: 'Pot',
					shortLabel: 'Pot',
					amount: clampAmount(Math.round(potFraction(1, legal, hand)), legal)
				}
			);
		}
	} else {
		const pcts = options.postflopPct?.length ? options.postflopPct : DEFAULT_POSTFLOP_PCT;
		for (const pct of pcts) {
			const info = postflopLabels(pct);
			candidates.push({
				label: info.label,
				shortLabel: info.shortLabel,
				amount: clampAmount(Math.round(potFraction(info.fraction, legal, hand)), legal)
			});
		}
	}

	// Deduplicate clamped amounts and reserve `legal.max_to` exclusively for All-in.
	const seen = new Set<number>();
	const out: StreetPreset[] = [];
	for (const candidate of candidates) {
		if (candidate.amount >= legal.max_to) continue;
		if (seen.has(candidate.amount)) continue;
		seen.add(candidate.amount);
		out.push(candidate);
	}
	if (out.length === 0 && legal.min_to < legal.max_to) {
		out.push({ label: 'Min', shortLabel: 'Min', amount: legal.min_to });
	}
	out.push({ label: 'All-in', shortLabel: 'All-in', amount: legal.max_to });
	return out;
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
