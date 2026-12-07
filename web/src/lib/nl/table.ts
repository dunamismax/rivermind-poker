// What the no-limit table works out from a view only to show it (P5D.7): who is
// named where, the lines under the action dock and in the join panel, what each
// empty seat offers, and when the rebuy, the refill and the review are offered.
// NlTable.svelte reads it, and the iPhone app ports it (TableWords.swift), held
// to it by the display fixture (ios-display.spec.ts), so the two cannot drift.

import { boardBeforeRunout, runoutSteps } from '../engine/runout.ts';
import type { ActionKind, Street, TableEvent, TableView } from '../protocol-v2.ts';
import { cardName } from '../wording.ts';
import { describeEvent, potLines } from './bet.ts';
import { shortCard } from './replay.ts';

/** A seat's name, or its number when nobody sits there. */
export function nameOf(view: TableView, seat: number): string {
	return view.seats[seat]?.name ?? `Seat ${seat + 1}`;
}

/** A chip count grouped by commas. */
export function chips(amount: number): string {
	return amount.toLocaleString('en-US');
}

/** Whether a hand is being played: dealt and not yet settled. */
export function inHand(view: TableView): boolean {
	return view.hand !== null && (view.hand.result ?? null) === null;
}

/** It is the viewer's turn, with their legal actions. */
export function myTurn(view: TableView): boolean {
	return Boolean(view.you.legal && view.hand && view.turn);
}

/** The name of the player the table waits for, when it is not the viewer. */
export function waitingFor(view: TableView): string | null {
	return view.turn && view.turn.seat !== view.you.seat ? nameOf(view, view.turn.seat) : null;
}

/** How many chips the viewer may still add to their stack. */
export function rebuyRoom(view: TableView): number {
	const me = view.you.seat === null ? null : view.seats[view.you.seat];
	return me ? view.settings.max_buy_in - me.stack - view.you.pending_rebuy : 0;
}

/** The viewer has a seat with no chips and no hand under way. */
export function busted(view: TableView): boolean {
	const me = view.you.seat === null ? null : view.seats[view.you.seat];
	return me !== null && me !== undefined && me.stack === 0 && !inHand(view);
}

/** Whether the viewer was dealt into the hand on the felt, so it is among their hands. */
export function dealtIn(view: TableView): boolean {
	const hand = view.hand;
	const mine = view.you.seat;
	if (hand === null || mine === null) return false;
	return (
		hand.posts.some((post) => post.seat === mine) ||
		hand.actions.some((action) => action.seat === mine) ||
		(hand.result?.net[mine] ?? 0) !== 0
	);
}

/** A hand has finished at this table, so there may be one of the viewer's to review. */
export function reviewable(view: TableView): boolean {
	return view.hand !== null && ((view.hand.result ?? null) !== null || view.hand.hand_no > 1);
}

/** Whether the viewer may voluntarily reveal their hidden cards after the last hand ended (P8.1). */
export function canShowCards(view: TableView): boolean {
	return Boolean(view.you.can_show && view.hand?.result);
}

/**
 * Whether to show an explicit Muck button beside Show cards (P8.1): always shown on
 * an uncontested pot win, and shown on a losing non-all-in showdown when auto-muck is off.
 */
export function canMuckCards(view: TableView, autoMuckLosing: boolean): boolean {
	const result = view.hand?.result;
	if (!view.you.can_muck || !result) return false;
	return !result.showdown || !autoMuckLosing;
}

/** A seat the viewer could take: empty or a bot's, and not held for someone. */
export function hasSeatRoom(view: TableView): boolean {
	const held = new Set(view.holds.map((h) => h.seat));
	return view.seats.some((info, seat) => !held.has(seat) && (info === null || info.kind === 'bot'));
}

/** What a place with nobody in it shows: held for the viewer or someone else, open to take, or empty. */
export type EmptySeat = 'mine' | 'held' | 'open' | 'empty';

export function emptySeat(view: TableView, seat: number): EmptySeat {
	if (view.holds.some((h) => h.seat === seat))
		return view.you.hold?.seat === seat ? 'mine' : 'held';
	if (view.you.seat === null && !view.you.hold && view.you.waitlist_position === null)
		return 'open';
	return 'empty';
}

export const EMPTY_SEAT_TEXT: Record<EmptySeat, string> = {
	mine: 'Your seat',
	held: 'Held',
	open: 'Sit here',
	empty: 'Empty'
};

/** The bar's middle: the hand's number and street, or that the table waits. */
export function handLine(view: TableView): string {
	return view.hand ? `#${view.hand.hand_no} · ${view.hand.street}` : 'Waiting for players';
}

/** The line in the dock while it is not the viewer's turn; empty when there is nothing to say. */
export function dockLine(view: TableView): string {
	if (busted(view)) return 'You are out of chips. Rebuy to keep playing.';
	if (view.you.sitting_out) return 'You are sitting out.';
	const waiting = waitingFor(view);
	if (waiting) return `Waiting for ${waiting}…`;
	if (view.hand?.result) return 'Next hand soon…';
	return '';
}

/**
 * The join panel's line for someone without a seat: a held seat (with `holdLeft`
 * seconds when it runs out), a place in line, or watching (`short` when the
 * wallet cannot cover the minimum buy-in).
 */
export function joinLine(view: TableView, holdLeft: number | null, short: boolean): string {
	const hold = view.you.hold;
	if (hold?.ready) {
		return `Seat ${hold.seat + 1} is held for you${holdLeft !== null ? ` for ${holdLeft}s` : ''}. Buy in to sit down.`;
	}
	if (hold) return `Seat ${hold.seat + 1} is yours when the bot there finishes this hand.`;
	if (view.you.waitlist_position !== null) {
		return `You are number ${view.you.waitlist_position} in line. A seat is held for you when one opens.`;
	}
	return `You are watching.${short ? ' You need more play chips to sit at this table.' : ''}`;
}

/** Under the buy-in field. */
export function buyInHint(view: TableView): string {
	return `Buy in for ${chips(view.settings.min_buy_in)} to ${chips(view.settings.max_buy_in)} play chips.`;
}

/** The refill button at a practice table. */
export function refillText(view: TableView): string {
	return `Play again with ${chips(view.settings.max_buy_in)} chips`;
}

/** Chips a seat has already committed to the current active hand (blinds, antes and actions). */
export function seatPotContribution(view: TableView, seat: number): number {
	const hand = view.hand;
	if (!hand || hand.result !== null) return 0;
	let total = 0;
	for (const post of hand.posts) {
		if (post.seat === seat) total += post.amount;
	}
	for (const action of hand.actions) {
		if (action.seat === seat) total += action.added;
	}
	return Math.max(total, view.seats[seat]?.bet ?? 0);
}

/** Why leaving the table right now needs an explicit confirmation, or null when safe (P12.2). */
export type LeaveWarning = 'tournament' | 'in_hand' | null;

export function leaveWarning(view: TableView): LeaveWarning {
	const mine = view.you.seat;
	if (mine === null) return null;
	const me = view.seats[mine];
	if (!me) return null;
	if (view.tournament?.status === 'running') return 'tournament';
	if (inHand(view) && me.in_hand && !me.folded && seatPotContribution(view, mine) > 0) {
		return 'in_hand';
	}
	return null;
}

/** The note beside the seat tools while a rebuy waits for the hand to end. */
export function pendingRebuyText(view: TableView): string | null {
	return view.you.pending_rebuy ? `+${chips(view.you.pending_rebuy)} after this hand` : null;
}

/** The hand log, newest first: at most 30 lines, each naming the player seated when it happened. */
export function logLines(
	log: readonly (TableEvent & { who?: string | null })[],
	view: TableView,
	format: (n: number) => string = String
): { seq: number; text: string }[] {
	return log
		.map((event) => ({
			seq: event.seq,
			text: describeEvent(event, (seat) => event.who ?? nameOf(view, seat), format)
		}))
		.filter((line): line is { seq: number; text: string } => line.text !== null)
		.slice(-30)
		.reverse();
}

/**
 * Enriched Web hand log (P13.2): shows dealt board cards (`Flop: A♠ K♦ 7♣`) and
 * pot winner/amount lines beside every action, newest first, up to 30 lines.
 * Kept separate from `logLines` so `ios-display.spec.ts` stays in parity with iOS.
 */
export function richLogLines(
	log: readonly (TableEvent & { who?: string | null; pots?: string[] })[],
	view: TableView,
	format: (n: number) => string = chips
): { key: string; seq: number; text: string }[] {
	const out: { key: string; seq: number; text: string }[] = [];
	for (const event of log) {
		if (event.kind === 'board' && event.cards && event.cards.length > 0) {
			const street = event.street === 'flop' ? 'Flop' : event.street === 'turn' ? 'Turn' : 'River';
			out.push({
				key: `${event.seq}`,
				seq: event.seq,
				text: `${street}: ${event.cards.map(shortCard).join(' ')}`
			});
			continue;
		}
		if (event.kind === 'hand_ended') {
			const pots =
				event.pots && event.pots.length > 0
					? event.pots
					: view.hand?.result?.pots.length &&
						  (event.hand_no === undefined || event.hand_no === view.hand.hand_no)
						? potLines(view.hand.result, (seat) => nameOf(view, seat), format)
						: [];
			pots.forEach((text, i) => {
				out.push({ key: `${event.seq}-pot-${i}`, seq: event.seq, text });
			});
			continue;
		}
		if (event.kind === 'table_paused') {
			out.push({
				key: `${event.seq}`,
				seq: event.seq,
				text:
					event.reason === 'paused' ? 'Host paused dealing between hands' : 'Host resumed dealing'
			});
			continue;
		}
		if (event.kind === 'host_changed' && event.name) {
			out.push({
				key: `${event.seq}`,
				seq: event.seq,
				text: `${event.name} is now the table host`
			});
			continue;
		}
		if (event.kind === 'run_it_twice_resolved') {
			out.push({
				key: `${event.seq}`,
				seq: event.seq,
				text:
					event.reason === 'accepted'
						? 'Running it twice (two boards dealt)'
						: 'Running it once (single board)'
			});
			continue;
		}
		if (event.kind === 'rabbit_hunt' && event.cards && event.cards.length > 0) {
			const street = event.street === 'flop' ? 'Flop' : event.street === 'turn' ? 'Turn' : 'River';
			out.push({
				key: `${event.seq}`,
				seq: event.seq,
				text: `Rabbit hunt (${street}): ${event.cards.map(shortCard).join(' ')}`
			});
			continue;
		}
		const text = describeEvent(event, (seat) => event.who ?? nameOf(view, seat), format);
		if (text !== null) out.push({ key: `${event.seq}`, seq: event.seq, text });
	}
	return out.slice(-30).reverse();
}

export interface ActionBadge {
	label: string;
	kind: ActionKind | 'all_in';
}

const BADGE_LABELS: Record<ActionKind, string> = {
	check: 'Check',
	call: 'Call',
	bet: 'Bet',
	raise: 'Raise',
	fold: 'Fold'
};

/** Brief action pill for a seat plate when a player acts (P13.2). */
export function actionBadge(event: TableEvent): ActionBadge | null {
	if (event.kind !== 'action' || !event.action) return null;
	if (event.all_in) return { label: 'All-in', kind: 'all_in' };
	const label = BADGE_LABELS[event.action];
	return label ? { label, kind: event.action } : null;
}

/** Remaining time-bank reserve label for the seated viewer, or null when not applicable (P13.2). */
export function timeBankText(view: TableView): string | null {
	if (
		view.you.seat === null ||
		view.settings.time_bank_seconds <= 0 ||
		view.you.time_bank === null
	) {
		return null;
	}
	return `Bank ${Math.max(0, Math.ceil(view.you.time_bank))}s`;
}

/** What “Review last hand” and the review open when the viewer asks for a hand they were not in. */
export function noHandText(handNo: number | null): string {
	return handNo === null
		? 'You have not finished a hand at this table yet.'
		: `You were not dealt into hand #${handNo}, so it is not among your hands.`;
}

/**
 * What a screen reader hears of one event at the table (P5D.13, for P6.6): the hand
 * log's line, but the board's new cards on a flop, turn or river, and each pot once the
 * hand it ends is settled in the view. Null for an event it need not hear.
 */
export function spokenEvent(
	event: TableEvent & { who?: string | null },
	view: TableView
): string | null {
	const name = (seat: number) => event.who ?? nameOf(view, seat);
	if (event.kind === 'board' && event.cards && event.cards.length > 0) {
		const street = event.street === 'flop' ? 'Flop' : event.street === 'turn' ? 'Turn' : 'River';
		return `${street}: ${event.cards.map(cardName).join(', ')}`;
	}
	if (event.kind === 'cards_shown' && event.cards && event.cards.length > 0) {
		const seat = event.seat ?? 0;
		return `${name(seat)} shows ${event.cards.map(cardName).join(', ')}`;
	}
	if (event.kind === 'hand_ended') {
		const result = view.hand?.hand_no === event.hand_no ? (view.hand?.result ?? null) : null;
		return result && result.pots.length > 0
			? potLines(result, (seat) => nameOf(view, seat)).join('. ')
			: null;
	}
	return describeEvent(event, name);
}

/** What a screen reader hears when the viewer's turn comes: what it costs to stay in, and their stack. */
export function turnText(view: TableView): string | null {
	const legal = view.you.legal;
	if (!myTurn(view) || !legal) return null;
	const mine = view.you.seat === null ? null : (view.seats[view.you.seat] ?? null);
	const stack = mine ? `, ${chips(mine.stack)} in your stack` : '';
	return legal.call > 0
		? `Your turn: ${chips(legal.call)} to call${stack}.`
		: `Your turn: you can check${stack}.`;
}

/**
 * The boards an all-in runout shows, a beat apart, for a hand that has just ended
 * (P6A.16): the board as the last action left it, then each street the engine dealt
 * after it. Empty when the hand had no runout, or is not over.
 */
export function runoutBoards(view: TableView): number[] {
	const hand = view.hand;
	if (!hand?.result?.showdown) return [];
	const last = hand.actions.at(-1)?.street ?? null;
	const steps = runoutSteps(last, hand.board.length);
	return steps.length ? [boardBeforeRunout(last, hand.board.length), ...steps.slice(0, -1)] : [];
}

const STREET_AT: readonly Street[] = ['pre-flop', 'pre-flop', 'pre-flop', 'flop', 'turn', 'river'];

/**
 * A finished hand's view as it stood partway through its runout, with `board` cards
 * dealt: the shown hands up, the bets in the pot, and the result and the chips it
 * paid still to come.
 */
export function runoutView(view: TableView, board: number): TableView {
	const hand = view.hand;
	const result = hand?.result;
	if (!hand || !result || board >= hand.board.length) return view;
	return {
		...view,
		seats: view.seats.map((seat) =>
			seat === null
				? null
				: { ...seat, stack: seat.stack - (result.winnings[seat.seat] ?? 0), bet: 0 }
		),
		hand: { ...hand, board: hand.board.slice(0, board), street: STREET_AT[board], result: null }
	};
}

/** The hand log while a runout is shown: up to the hand's last action, so it tells nothing the table has not. */
export function runoutLog<T extends TableEvent>(log: readonly T[]): T[] {
	let last = log.length - 1;
	while (last >= 0 && log[last].kind !== 'action') last--;
	return log.slice(0, last + 1);
}
