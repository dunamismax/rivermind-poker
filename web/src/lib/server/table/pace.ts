// How long a table waits (P6A.16): after a hand, before the next deal, and while a
// bot "thinks". Every timing the live tables use is named here. A runner's options
// take either these natural paces or a flat number of seconds, which the test
// servers use to keep their suites quick (`RIVERMIND_HAND_PAUSE`, `RIVERMIND_BOT_DELAY`).
//
// A bot's wait comes from a generator of its own (`Math.random` by default), never
// the bot's: the bots draw in the Python order (`pnpm bots:parity`), and a seeded
// table deals and plays exactly as it did before the waits were varied.

import { legalActions, potTotal, type Action, type HandState } from '../engine/state.ts';
import { RUNOUT_BEAT, runoutSteps } from '../../engine/runout.ts';

/** Seconds between hands, by how the last one ended. */
export interface HandPause {
	/** After a hand won with everyone else folded. */
	fold: number;
	/** After a showdown that showed two hands. */
	showdown: number;
	/** More for each hand shown beyond two. */
	perShown: number;
	/** The longest a showdown waits, before a runout's beats. */
	most: number;
	/** Seconds per street of an all-in runout, which the page and the app show a beat apart. */
	runoutBeat: number;
}

/** Shortest and longest seconds of a wait. */
export type Span = readonly [number, number];

/** How long a bot takes, by what it does. */
export interface BotPace {
	/** A check or a fold. */
	quick: Span;
	/** A call of less than half the pot. */
	call: Span;
	/** A call of half the pot or more, or of a third of its stack or more. */
	bigCall: Span;
	/** A bet or a raise. */
	bet: Span;
	/** Any action that puts it all in. */
	allIn: Span;
}

/**
 * The live tables' pause between hands. A showdown stays up for 6.5 s with two hands
 * shown, 0.75 s more for each other hand, at most 9 s, plus a beat per street of a
 * runout; a hand everyone else folded, 3 s.
 */
export const NATURAL_HAND_PAUSE: HandPause = {
	fold: 3,
	showdown: 6.5,
	perShown: 0.75,
	most: 9,
	runoutBeat: RUNOUT_BEAT
};

/**
 * The live bots' thinking. Each wait is drawn between the two ends, nearer the middle
 * than the ends (the mean of two uniform draws), so an orbit of folds at nine seats
 * takes about 9 s and a big decision up to 3 s.
 */
export const NATURAL_BOT_PACE: BotPace = {
	quick: [0.7, 1.4],
	call: [1, 1.9],
	bigCall: [1.6, 2.7],
	bet: [1.4, 2.7],
	allIn: [2, 3]
};

/** Seconds to wait after `state`, a finished hand, before the next deal. */
export function handPauseFor(pause: number | HandPause, state: HandState): number {
	if (typeof pause === 'number') return pause;
	const result = state.result;
	if (result === null || !result.showdown) return pause.fold;
	const shown = result.shown.length;
	const base = Math.min(pause.most, pause.showdown + pause.perShown * Math.max(0, shown - 2));
	const last = state.actions.length ? state.actions[state.actions.length - 1].street : null;
	return base + pause.runoutBeat * runoutSteps(last, state.board.length).length;
}

/** Which of a pace's spans an action takes. */
export function botSpan(pace: BotPace, state: HandState, action: Action): Span {
	if (action.kind === 'fold' || action.kind === 'check') return pace.quick;
	const legal = legalActions(state);
	const seat = legal.seat;
	const stack = state.stacks[seat];
	const added =
		action.kind === 'call' ? legal.call : (action.amount as number) - state.streetBets[seat];
	if (added >= stack) return pace.allIn;
	if (action.kind !== 'call') return pace.bet;
	const pot = potTotal(state);
	return added * 2 >= pot || added * 3 >= stack ? pace.bigCall : pace.call;
}

/** Seconds a bot waits for `action` in `state`: fixed, or drawn from its span with `random`. */
export function botWaitFor(
	pace: number | BotPace,
	state: HandState,
	action: Action | null,
	random: () => number
): number {
	if (typeof pace === 'number') return pace;
	const [low, high] = action === null ? pace.quick : botSpan(pace, state, action);
	return low + ((random() + random()) / 2) * (high - low);
}
