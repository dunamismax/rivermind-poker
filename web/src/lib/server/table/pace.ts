// How long a table waits (P6A.16): after a hand, before the next deal, and while a
// bot "thinks". Every timing the live tables use is named here. A runner's options
// take either these natural paces or a flat number of seconds, which the test
// servers use to keep their suites quick (`RIVERMIND_HAND_PAUSE`, `RIVERMIND_BOT_DELAY`).
//
// A bot's wait comes from a generator of its own (`Math.random` by default), never
// the bot's: the bots draw in the Python order (`pnpm bots:parity`), and a seeded
// table deals and plays exactly as it did before the waits were varied.

import {
	FLOP,
	PREFLOP,
	RIVER,
	TURN,
	legalActions,
	potTotal,
	type Action,
	type HandState
} from '../engine/state.ts';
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
	const steps = runoutSteps(last, state.board.length).length;
	return base + pause.runoutBeat * (state.secondBoard ? steps * 2 : steps);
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

/** Hard floor/ceiling (seconds) for entropy-calibrated natural waits (P10.3). */
export const MIN_NATURAL_WAIT = 0.45;
export const MAX_NATURAL_WAIT = 3.8;
const MIN_ENTROPY_SPAN_WIDTH = 0.65;
const ANTI_TELL_JITTER_SECONDS = 0.35;

/** Optional decision distribution metadata used to calibrate natural thinking cadence (P10.3). */
export interface BotThinkContext {
	/** Pre-normalized Shannon entropy in [0, 1]. */
	readonly normalizedEntropy?: number;
	/** Raw Shannon entropy in nats (>= 0); normalized by `ln(actionCount)` when provided. */
	readonly entropy?: number;
	/** Number of legal action buckets corresponding to `entropy`. */
	readonly actionCount?: number;
	/** Policy action probability distribution for the current decision. */
	readonly probabilities?: readonly number[];
}

function clamp(value: number, low: number, high: number): number {
	return Math.min(high, Math.max(low, value));
}

/** Shannon entropy in nats of a non-negative action probability/weight vector. */
export function decisionEntropy(probabilities: readonly number[]): number {
	let sum = 0;
	for (const p of probabilities) {
		if (Number.isFinite(p) && p > 0) sum += p;
	}
	if (sum <= 0) return 0;
	let entropy = 0;
	for (const p of probabilities) {
		if (Number.isFinite(p) && p > 0) {
			const q = p / sum;
			entropy -= q * Math.log(q);
		}
	}
	return Math.max(0, entropy);
}

/** Shannon entropy normalized to [0, 1] by `ln(probabilities.length)`. */
export function normalizedEntropy(probabilities: readonly number[]): number {
	if (probabilities.length <= 1) return 0;
	return clamp(decisionEntropy(probabilities) / Math.log(probabilities.length), 0, 1);
}

/** Resolve a normalized entropy value in [0, 1] from `context`, or null if absent. */
export function resolveNormalizedEntropy(context?: BotThinkContext | null): number | null {
	if (!context) return null;
	if (typeof context.normalizedEntropy === 'number' && Number.isFinite(context.normalizedEntropy)) {
		return clamp(context.normalizedEntropy, 0, 1);
	}
	if (typeof context.entropy === 'number' && Number.isFinite(context.entropy)) {
		const k =
			typeof context.actionCount === 'number' && context.actionCount >= 2 ? context.actionCount : 3;
		return clamp(context.entropy / Math.log(k), 0, 1);
	}
	if (context.probabilities && context.probabilities.length > 0) {
		return normalizedEntropy(context.probabilities);
	}
	return null;
}

/**
 * Public street + pot complexity factor in [0, 1] (never inspects hidden hole cards).
 * Blends with decision entropy so timing reflects the public spot as well as closeness.
 */
export function streetComplexity(state: HandState): number {
	let base = 0.15;
	if (state.street === FLOP) base = 0.45;
	else if (state.street === TURN) base = 0.72;
	else if (state.street === RIVER) base = 0.9;
	else if (state.street === PREFLOP) base = 0.15;
	const bb = Math.max(1, state.config.bigBlind);
	const potBb = potTotal(state) / bb;
	const potBoost = Math.min(0.2, Math.log2(1 + Math.max(0, potBb)) / 30);
	return clamp(base + potBoost, 0, 1);
}

/**
 * Natural wait span calibrated by decision entropy and public street/pot complexity (P10.3).
 * Blends entropy with public complexity and enforces a minimum span width so timing
 * stays human-like (quick folds on obvious trash, thoughtful pauses on close turn/river
 * spots) without leaking exact hole-card strength.
 */
export function entropyBotSpan(
	pace: BotPace,
	state: HandState,
	action: Action | null,
	context?: BotThinkContext | null
): Span {
	const base = action === null ? pace.quick : botSpan(pace, state, action);
	const h = resolveNormalizedEntropy(context);
	if (h === null) return base;

	const complexity = streetComplexity(state);
	const difficulty = 0.62 * h + 0.38 * complexity;
	const scale = 0.7 + 0.58 * difficulty;

	const floor = Math.min(MIN_NATURAL_WAIT, pace.quick[0]);
	const ceiling = Math.max(MAX_NATURAL_WAIT, pace.allIn[1] * 1.3);

	const mid = ((base[0] + base[1]) / 2) * scale;
	const halfWidth = Math.max(((base[1] - base[0]) / 2) * scale, MIN_ENTROPY_SPAN_WIDTH / 2);
	const low = clamp(mid - halfWidth, floor, ceiling - 0.45);
	const high = clamp(mid + halfWidth, low + 0.45, ceiling);
	return [low, high];
}

/**
 * Seconds a bot waits for `action` in `state`: fixed when `pace` is numeric,
 * standard span draw when no entropy context is supplied, or entropy-calibrated
 * natural cadence with anti-tell jitter drawn strictly from `random` (`thinkRandom`).
 */
export function botWaitFor(
	pace: number | BotPace,
	state: HandState,
	action: Action | null,
	random: () => number,
	context?: BotThinkContext | null
): number {
	if (typeof pace === 'number') return pace;
	const h = resolveNormalizedEntropy(context);
	if (h === null) {
		const [low, high] = action === null ? pace.quick : botSpan(pace, state, action);
		return low + ((random() + random()) / 2) * (high - low);
	}
	const [low, high] = entropyBotSpan(pace, state, action, context);
	const floor = Math.min(MIN_NATURAL_WAIT, pace.quick[0]);
	const ceiling = Math.max(MAX_NATURAL_WAIT, pace.allIn[1] * 1.3);
	const baseWait = low + ((random() + random()) / 2) * (high - low);
	const jitter = (random() - 0.5) * ANTI_TELL_JITTER_SECONDS;
	return clamp(baseWait + jitter, floor, ceiling);
}
