// Interactive poker strategy coach (P8.6, P10.6, P15.3, P17.1):
//
// Thin typed wrapper over Rust `ServedCoach` (`crates/rivermind-core/src/coach.rs`
// via `rivermind-node`) and `rivermind-solver` postflop solving / hand-history
// parsing. Analyzes a single decision from a player's `SeatView` alone (their
// own hole cards, the visible board and public actions — NEVER another seat's
// hidden cards or the undealt deck, D-2).

import { createHash } from 'node:crypto';
import { cardStr, rank, suit } from '../../engine/cards.ts';
import type * as p from '../../protocol-v2.ts';
import { historyFromDict, historyOf } from '../engine/history.ts';
import {
	FLOP,
	PREFLOP,
	RIVER,
	STREET_LABELS,
	TURN,
	apply,
	isOver,
	startHand,
	type ActionKind,
	type ActionRecord,
	type HandState,
	type HoleCards,
	type LegalActions,
	type Street
} from '../engine/state.ts';
import { opponents, seatView, type SeatView } from '../engine/view.ts';
import type { ChampionPolicy } from './champions.ts';
import {
	nativeCoach,
	nativeCoachSolver,
	parseHandHistoryNative,
	requireNativeCoach,
	solvePostflopNative,
	type ChosenActionEval,
	type CoachActionSummary,
	type CoachHandle,
	type HeroComboCoach,
	type ImportedSpotSummary,
	type NativeCoach,
	type NativeCoachConfig,
	type NativeCoachSolver,
	type ParsedHandSummary,
	type PostflopCoachRequest,
	type PostflopCoachResponse,
	type RangeMatrixCell
} from './native.ts';
import { PythonRandom } from './rng.ts';

const RANK_CHARS = '23456789TJQKA';
/** Maximum viewer decisions coached in a single replay request. */
export const MAX_HAND_DECISIONS = 24;

function commas(n: number): string {
	return n.toLocaleString('en-US');
}

function round1(value: number): number {
	return Math.round(value * 10) / 10;
}

/** Canonical preflop shorthand such as "AA", "AKs", "T9o". */
export function preflopHandCode(hole: HoleCards): string {
	const r0 = rank(hole[0]);
	const r1 = rank(hole[1]);
	const high = Math.max(r0, r1);
	const low = Math.min(r0, r1);
	const a = RANK_CHARS[high];
	const b = RANK_CHARS[low];
	if (high === low) return `${a}${b}`;
	return suit(hole[0]) === suit(hole[1]) ? `${a}${b}s` : `${a}${b}o`;
}

/** Human-readable seat position name from the seat order and button. */
export function positionName(view: SeatView): string {
	const order = view.seatOrder;
	const k = order.length;
	const seat = view.seat;
	if (k === 2) return seat === view.button ? 'Button (SB)' : 'Big Blind';
	if (seat === view.smallBlindSeat) return 'Small Blind';
	if (seat === view.bigBlindSeat) return 'Big Blind';
	if (seat === view.button) return 'Button';
	const idx = order.indexOf(seat);
	const fromButton = k - 1 - idx;
	if (fromButton === 1) return 'Cutoff';
	if (fromButton === 2) return k <= 4 ? 'Under the Gun' : 'Hijack';
	if (fromButton === 3) return k <= 5 ? 'Under the Gun' : 'Lojack';
	if (idx === 2) return 'Under the Gun';
	return `UTG+${idx - 2}`;
}

/** Whether `view.seat` acts after all remaining opponents post-flop (or late preflop). */
function isInPosition(view: SeatView): boolean {
	const order = view.seatOrder;
	if (order.length === 2) return view.seat === view.button;
	const myIdx = order.indexOf(view.seat);
	for (const opp of opponents(view)) {
		if (order.indexOf(opp) > myIdx) return false;
	}
	return true;
}

/** Effective stack in big blinds at the start of the hand (matching blueprint depth selection). */
export function effectiveDepthBb(view: SeatView): number {
	const big = Math.max(1, view.config.bigBlind);
	const startOf = (s: number) => (view.stacks[s] ?? 0) + view.contributions[s];
	const mine = startOf(view.seat);
	let maxOther = 0;
	for (const s of view.seatOrder) {
		if (s !== view.seat && !view.folded[s]) maxOther = Math.max(maxOther, startOf(s));
	}
	const eff = maxOther > 0 ? Math.min(mine, maxOther) : mine;
	return round1(eff / big);
}

/** Format an action cleanly for coaching UI. */
export function formatCoachAction(
	kind: ActionKind,
	amount: number | null,
	legal: LegalActions | null
): string {
	if (kind === 'fold') return 'Fold';
	if (kind === 'check') return 'Check';
	if (kind === 'call') {
		if (legal && legal.call > 0) return `Call ${commas(legal.call)}`;
		return 'Call';
	}
	if (amount !== null) {
		if (legal && amount >= legal.maxTo) return `All-in (${commas(amount)})`;
		return kind === 'bet' ? `Bet ${commas(amount)}` : `Raise to ${commas(amount)}`;
	}
	return kind === 'bet' ? 'Bet' : 'Raise';
}

/** Deterministic PRNG seeded ONLY from public action history (never hole cards or deck). */
function publicRng(view: SeatView): PythonRandom {
	const hash = createHash('sha256')
		.update(
			JSON.stringify({
				seat: view.seat,
				button: view.button,
				order: view.seatOrder,
				posts: view.posts,
				actions: view.actions,
				stacks: view.stacks.map((s, i) => (s ?? 0) + view.contributions[i])
			})
		)
		.digest();
	return new PythonRandom(hash.readBigUInt64LE(0));
}

export interface AnalyzeOptions {
	actionIndex?: number | null;
	chosen?: { action: ActionKind; amount: number | null } | null;
	nativeCoach?: NativeCoach | null;
}

/**
 * Replay a hand (finished or in-progress) up to `actionIndex` and return the viewer's
 * `SeatView` right before that action, plus the chosen action record.
 */
export function decisionBeforeAction(
	state: HandState,
	viewerSeat: number,
	actionIndex: number
): { view: SeatView; chosen: ActionRecord } | null {
	if (actionIndex < 0 || actionIndex >= state.actions.length) return null;
	const record = state.actions[actionIndex];
	if (record.seat !== viewerSeat) return null;
	const history = historyOf(state);
	let current = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	for (let i = 0; i < actionIndex; i++) {
		current = apply(current, history.actions[i]);
	}
	if (isOver(current) || current.toAct !== viewerSeat) return null;
	return { view: seatView(current, viewerSeat), chosen: record };
}

// ---- P15.3 & P17.1: Rust ServedCoach + rivermind-solver postflop coaching ----

/** Honest D-7 solver framing & caveats attached to every exact postflop breakdown. */
export const SOLVER_CAVEATS: readonly string[] = [
	'Computed by rivermind-solver (MIT) as a bounded heads-up subgame equilibrium over assumed preflop ranges and a compact postflop bet tree.',
	'Uses only your own hole cards, the visible board and public betting history — never opponent hole cards or undealt cards (D-2).',
	'EV and EV-loss are in big blinds relative to the solved subgame; real opponents and full-game ranges can differ (D-7).'
];

/** Honest Q-18 privacy notice for ephemeral external hand imports. */
export const EPHEMERAL_IMPORT_NOTICE =
	'Imported hand is parsed in memory for private Replay & Coach study only — never saved to hand history, stats, or bot training data (Q-18).';

export interface CoachSolverBreakdown {
	engine: 'rivermind-solver';
	street: string;
	board: string[];
	line: string;
	line_matched: boolean;
	acting_position: string;
	pot: number;
	effective_stack: number;
	big_blind: number;
	oop_range: string;
	ip_range: string;
	iterations: number;
	exploitability_pct_of_pot: number;
	reached_target: boolean;
	timed_out: boolean;
	elapsed_ms: number;
	range_equity: number | null;
	opponent_range_equity: number | null;
	range_ev_chips: number | null;
	range_ev_bb: number | null;
	range_eqr: number | null;
	actions: CoachActionSummary[];
	hero: HeroComboCoach | null;
	range_matrix: RangeMatrixCell[];
	caveats: readonly string[];
}

export interface DeepCoachVerdict extends p.CoachVerdict {
	ev_loss_bb?: number | null;
	ev_loss_pct_of_pot?: number | null;
	solver_grade?: string | null;
}

export interface DeepCoachBotMix extends p.CoachBotMix {
	searched?: boolean;
	search_action?: string | null;
	search_seconds?: number | null;
}

export interface DeepCoachAdvice extends Omit<p.CoachAdvice, 'bot' | 'verdict'> {
	bot: DeepCoachBotMix | null;
	verdict?: DeepCoachVerdict | null;
	solver?: CoachSolverBreakdown | null;
	solver_note?: string | null;
}

export interface AnalyzeDeepOptions extends AnalyzeOptions {
	/** Run exact postflop rivermind-solver solve when the spot is HU postflop (default true). */
	solve?: boolean;
	/** Run live HU river search when Hard has search enabled (Practice Coach only). */
	liveSearch?: boolean;
	/** Override native solver addon (for deterministic unit tests). */
	solver?: NativeCoachSolver | null;
	/** Wall-clock budget for postflop solve in ms (default 1500, capped at 5000). */
	timeLimitMs?: number;
}

type RawNativeCoachAdvice = Omit<p.CoachAdvice, 'street'> & { street: string };

function normalizeNativeAdvice(advice: RawNativeCoachAdvice): p.CoachAdvice {
	const street = (advice.street === 'preflop' ? STREET_LABELS[PREFLOP] : advice.street) as p.Street;
	return { ...advice, street };
}

/**
 * Unified Rust `ServedCoach` wrapper (`P17.1`, `coachOpen` / `coachAnalyzeDecision` /
 * `coachAnalyzeHand`), sharing the process-wide `Arc<ServingBundle>` memory-mapped pool.
 */
export class NativeBlueprintCoach {
	readonly config: NativeCoachConfig;
	private readonly addon: NativeCoach;
	private readonly handle: CoachHandle;

	constructor(config: NativeCoachConfig, addon: NativeCoach = requireNativeCoach()) {
		this.config = config;
		this.addon = addon;
		this.handle = addon.coachOpen(JSON.stringify(config));
	}

	describe(): Record<string, unknown> {
		return JSON.parse(this.addon.coachDescribe(this.handle)) as Record<string, unknown>;
	}

	async analyzeDecision(
		view: SeatView,
		options: {
			actionIndex?: number | null;
			chosen?: { action: ActionKind; amount: number | null } | null;
			postflopSolve?: PostflopCoachRequest | null;
		} = {}
	): Promise<p.CoachAdvice> {
		const payload: Record<string, unknown> = {
			view,
			actionIndex: options.actionIndex ?? null,
			chosen: options.chosen ?? null
		};
		if (options.postflopSolve) payload.postflopSolve = options.postflopSolve;
		const raw = await this.addon.coachAnalyzeDecision(this.handle, JSON.stringify(payload));
		return normalizeNativeAdvice(JSON.parse(raw) as RawNativeCoachAdvice);
	}

	async analyzeHand(
		record: Record<string, unknown>,
		viewerSeat: number,
		onlyAction: number | null = null
	): Promise<{ canReplayFromHere: boolean; decisions: p.CoachAdvice[] }> {
		const raw = await this.addon.coachAnalyzeHand(
			this.handle,
			JSON.stringify({ record, viewerSeat, onlyAction })
		);
		const parsed = JSON.parse(raw) as {
			can_replay_from_here: boolean;
			decisions: RawNativeCoachAdvice[];
		};
		return {
			canReplayFromHere: parsed.can_replay_from_here,
			decisions: parsed.decisions.map(normalizeNativeAdvice)
		};
	}
}

let cachedEmptyNativeCoach: { addon: NativeCoach; handle: CoachHandle } | null = null;

function resolveNativeCoachHandle(
	hard: ChampionPolicy | null,
	override: NativeCoach | null | undefined
): { addon: NativeCoach; handle: CoachHandle } {
	if (override !== undefined && override !== null) {
		const cfg = hard ? hard.coachConfig() : {};
		return { addon: override, handle: override.coachOpen(JSON.stringify(cfg)) };
	}
	if (hard !== null) {
		const handle = hard.nativeCoachHandle();
		if (handle !== null) return handle;
	}
	const addon = nativeCoach() ?? requireNativeCoach();
	if (cachedEmptyNativeCoach?.addon === addon) return cachedEmptyNativeCoach;
	cachedEmptyNativeCoach = { addon, handle: addon.coachOpen('{}') };
	return cachedEmptyNativeCoach;
}

/**
 * Analyze one decision from `view` alone via unified Rust `ServedCoach` (strictly
 * viewer hole cards + public state; never opponent hole cards or undealt deck, D-2).
 */
export async function analyzeDecision(
	view: SeatView,
	hard: ChampionPolicy | null,
	options: AnalyzeOptions = {}
): Promise<p.CoachAdvice> {
	if (view.legal === null || view.holeCards === null) {
		throw new Error('cannot coach a view where the seat has no legal decision');
	}
	const native = resolveNativeCoachHandle(hard, options.nativeCoach);
	const raw = await native.addon.coachAnalyzeDecision(
		native.handle,
		JSON.stringify({
			view,
			actionIndex: options.actionIndex ?? null,
			chosen: options.chosen ?? null
		})
	);
	return normalizeNativeAdvice(JSON.parse(raw) as RawNativeCoachAdvice);
}

/**
 * Analyze all of `viewerSeat`'s decisions in a finished hand record via unified
 * Rust `ServedCoach` (strictly post-hand and viewer-only, D-2).
 */
export async function analyzeHandRecord(
	record: Record<string, unknown>,
	viewerSeat: number,
	hard: ChampionPolicy | null,
	onlyAction: number | null = null,
	options: { nativeCoach?: NativeCoach | null } = {}
): Promise<{ canReplayFromHere: boolean; decisions: p.CoachAdvice[] }> {
	const history = historyFromDict(record);
	const dealtCount = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	}).dealtIn.filter(Boolean).length;
	const native = resolveNativeCoachHandle(hard, options.nativeCoach);
	const raw = await native.addon.coachAnalyzeHand(
		native.handle,
		JSON.stringify({ record, viewerSeat, onlyAction })
	);
	const parsed = JSON.parse(raw) as {
		can_replay_from_here: boolean;
		decisions: RawNativeCoachAdvice[];
	};
	return {
		canReplayFromHere: dealtCount >= 2 && dealtCount <= 9,
		decisions: parsed.decisions.map(normalizeNativeAdvice)
	};
}

// Compact transparent preflop range priors (PioSOLVER/Equilab syntax) by pot type and aggressor.
const RANGE_PRIORS: Readonly<
	Record<'limped' | 'single_raised' | 'three_bet' | 'four_bet_plus', { oop: string; ip: string }>
> = {
	limped: {
		oop: '22+,A2s+,K2s+,Q4s+,J6s+,T6s+,96s+,86s+,75s+,65s,54s,A5o+,K8o+,Q9o+,J9o+,T9o',
		ip: '22+,A2s+,K2s+,Q4s+,J6s+,T6s+,96s+,86s+,75s+,65s,54s,A5o+,K8o+,Q9o+,J9o+,T9o'
	},
	single_raised: {
		oop: '22+,A2s+,K5s+,Q7s+,J8s+,T8s+,97s+,87s,76s,65s,54s,A9o+,KTo+,QTo+,JTo',
		ip: '22+,A2s+,K2s+,Q5s+,J7s+,T7s+,97s+,86s+,76s,65s,54s,A7o+,K9o+,QTo+,JTo'
	},
	three_bet: {
		oop: '77+,A9s+,KTs+,QTs+,JTs,T9s,AJo+,KQo',
		ip: '66+,A8s+,K9s+,QTs+,JTs,T9s,98s,ATo+,KJo+'
	},
	four_bet_plus: {
		oop: 'TT+,AQs+,AKo,A5s,A4s',
		ip: '99+,AJs+,KQs,AQo+'
	}
};

function ensureRangeIncludes(range: string, handClass: string): string {
	return `${range},${handClass}`;
}

function classifyPreflopPot(
	view: SeatView,
	oopSeat: number,
	ipSeat: number
): {
	potType: 'limped' | 'single_raised' | 'three_bet' | 'four_bet_plus';
	aggressor: 'oop' | 'ip' | 'none';
} {
	let raises = 0;
	let lastRaiser: number | null = null;
	for (const act of view.actions) {
		if (act.street !== PREFLOP) break;
		if (act.kind === 'bet' || act.kind === 'raise') {
			raises += 1;
			lastRaiser = act.seat;
		}
	}
	const potType =
		raises === 0
			? 'limped'
			: raises === 1
				? 'single_raised'
				: raises === 2
					? 'three_bet'
					: 'four_bet_plus';
	const aggressor = lastRaiser === oopSeat ? 'oop' : lastRaiser === ipSeat ? 'ip' : 'none';
	return { potType, aggressor };
}

function defaultStreetBetSizes(street: Street): number[] {
	return street === FLOP ? [33, 75] : [50, 100];
}

function pctToken(amountAdded: number, potBefore: number): number {
	if (potBefore <= 0) return 50;
	return Math.max(10, Math.min(300, Math.round((amountAdded / potBefore) * 100)));
}

/**
 * Build a bounded `PostflopCoachRequest` strictly from `view` (hero hole cards + public
 * board & actions). Returns null if the decision is preflop, multiway (>2 active seats),
 * or has no remaining effective stack at the street root.
 */
export function buildPostflopSolverRequest(
	view: SeatView,
	chosen: { action: ActionKind; amount: number | null } | null = null,
	timeLimitMs = 1500
): { request: PostflopCoachRequest; oopRange: string; ipRange: string } | null {
	if (view.street === PREFLOP || view.board.length < 3 || view.holeCards === null) return null;
	const active = view.seatOrder.filter((s) => !view.folded[s]);
	if (active.length !== 2) return null;

	const heroIp = isInPosition(view);
	const oppSeat = active.find((s) => s !== view.seat);
	if (oppSeat === undefined) return null;
	const oopSeat = heroIp ? oppSeat : view.seat;
	const ipSeat = heroIp ? view.seat : oppSeat;

	const n = view.stacks.length;
	const startStacks = Array.from(
		{ length: n },
		(_, s) => (view.stacks[s] ?? 0) + view.contributions[s]
	);
	const priorContrib = new Array<number>(n).fill(0);
	for (const post of view.posts) {
		priorContrib[post.seat] += post.amount;
	}
	for (const act of view.actions) {
		if (act.street < view.street) {
			priorContrib[act.seat] += act.added;
		}
	}
	const startingPot = priorContrib.reduce((sum, x) => sum + x, 0);
	const oopBehind = Math.max(0, startStacks[oopSeat] - priorContrib[oopSeat]);
	const ipBehind = Math.max(0, startStacks[ipSeat] - priorContrib[ipSeat]);
	const effectiveStack = Math.min(oopBehind, ipBehind);
	if (startingPot <= 0 || effectiveStack <= 0) return null;

	const { potType, aggressor } = classifyPreflopPot(view, oopSeat, ipSeat);
	const base = RANGE_PRIORS[potType];
	let oopRange = aggressor === 'oop' ? base.ip : base.oop;
	let ipRange = aggressor === 'oop' ? base.oop : base.ip;
	const heroClass = preflopHandCode(view.holeCards);
	if (heroIp) ipRange = ensureRangeIncludes(ipRange, heroClass);
	else oopRange = ensureRangeIncludes(oopRange, heroClass);

	const betSizes = new Set<number>(defaultStreetBetSizes(view.street));
	const raiseSizes = new Set<number>([60]);
	const lineTokens: string[] = [];
	let runningPot = startingPot;
	let streetCurrentBet = 0;
	const streetContrib = new Map<number, number>([
		[oopSeat, 0],
		[ipSeat, 0]
	]);
	const streetBehind = new Map<number, number>([
		[oopSeat, oopBehind],
		[ipSeat, ipBehind]
	]);

	for (const act of view.actions) {
		if (act.street !== view.street) continue;
		const rem = streetBehind.get(act.seat) ?? 0;
		const isAllIn = act.allIn || act.added >= rem;
		if (act.kind === 'check') {
			lineTokens.push('check');
		} else if (act.kind === 'call') {
			lineTokens.push('call');
		} else if (act.kind === 'fold') {
			lineTokens.push('fold');
		} else if (isAllIn) {
			lineTokens.push('allin');
		} else if (act.kind === 'bet') {
			const pct = pctToken(act.added, runningPot);
			betSizes.add(pct);
			lineTokens.push(`bet:${pct}`);
		} else if (act.kind === 'raise') {
			const toCall = Math.max(0, streetCurrentBet - (streetContrib.get(act.seat) ?? 0));
			const raiseOver = Math.max(1, act.added - toCall);
			const pct = pctToken(raiseOver, runningPot + toCall);
			raiseSizes.add(pct);
			lineTokens.push(`raise:${pct}`);
		}
		runningPot += act.added;
		streetContrib.set(act.seat, (streetContrib.get(act.seat) ?? 0) + act.added);
		streetBehind.set(act.seat, Math.max(0, rem - act.added));
		if (act.kind === 'bet' || act.kind === 'raise') {
			streetCurrentBet = Math.max(streetCurrentBet, streetContrib.get(act.seat) ?? 0);
		}
	}

	let heroAction: string | null = null;
	if (chosen && view.legal) {
		const legal = view.legal;
		if (chosen.action === 'fold' || chosen.action === 'check' || chosen.action === 'call') {
			heroAction = chosen.action;
		} else if (chosen.action === 'bet' || chosen.action === 'raise') {
			const amt = chosen.amount ?? legal.minTo;
			if (amt >= legal.maxTo) {
				heroAction = 'allin';
			} else if (chosen.action === 'bet') {
				const added = Math.max(1, amt - view.streetBets[view.seat]);
				const pct = pctToken(added, runningPot);
				betSizes.add(pct);
				heroAction = `bet:${pct}`;
			} else {
				const added = Math.max(1, amt - view.streetBets[view.seat]);
				const raiseOver = Math.max(1, added - legal.call);
				const pct = pctToken(raiseOver, runningPot + legal.call);
				raiseSizes.add(pct);
				heroAction = `raise:${pct}`;
			}
		}
	}

	const compactBets = [...betSizes].sort((a, b) => a - b).slice(0, 3);
	const compactRaises = [...raiseSizes].sort((a, b) => a - b).slice(0, 2);
	const clampedTime = Math.max(100, Math.min(5000, Math.round(timeLimitMs)));
	const maxIterations = view.street === FLOP ? 80 : view.street === TURN ? 120 : 180;

	const request: PostflopCoachRequest = {
		board: view.board.map(cardStr).join(' '),
		oop_range: oopRange,
		ip_range: ipRange,
		starting_pot: startingPot,
		effective_stack: effectiveStack,
		big_blind: Math.max(1, view.config.bigBlind),
		line: lineTokens.length ? lineTokens.join(',') : null,
		hero_cards: `${cardStr(view.holeCards[0])}${cardStr(view.holeCards[1])}`,
		hero_action: heroAction,
		bet_sizes: compactBets,
		raise_sizes: compactRaises,
		raise_cap: 1,
		max_iterations: maxIterations,
		target_exploitability: 0.75,
		time_limit_ms: clampedTime
	};
	return { request, oopRange, ipRange };
}

function toSolverBreakdown(
	resp: PostflopCoachResponse,
	oopRange: string,
	ipRange: string
): CoachSolverBreakdown {
	return {
		engine: 'rivermind-solver',
		street: resp.street,
		board: resp.board,
		line: resp.line,
		line_matched: resp.line_matched,
		acting_position: resp.acting_position,
		pot: resp.pot,
		effective_stack: resp.effective_stack,
		big_blind: resp.big_blind,
		oop_range: oopRange,
		ip_range: ipRange,
		iterations: resp.iterations,
		exploitability_pct_of_pot: round1(resp.exploitability_pct_of_pot),
		reached_target: resp.reached_target,
		timed_out: resp.timed_out,
		elapsed_ms: resp.elapsed_ms,
		range_equity: resp.range_equity === null ? null : round1(resp.range_equity * 100),
		opponent_range_equity:
			resp.opponent_range_equity === null ? null : round1(resp.opponent_range_equity * 100),
		range_ev_chips: resp.range_ev_chips === null ? null : round1(resp.range_ev_chips),
		range_ev_bb: resp.range_ev_bb === null ? null : round1(resp.range_ev_bb),
		range_eqr: resp.range_eqr === null ? null : round1(resp.range_eqr * 100) / 100,
		actions: resp.actions,
		hero: resp.hero,
		range_matrix: resp.range_matrix,
		caveats: SOLVER_CAVEATS
	};
}

function ratingFromSolverGrade(grade: string): p.CoachRating {
	if (grade === 'best' || grade === 'good') return 'solid';
	if (grade === 'inaccuracy') return 'mixed';
	return 'unusual';
}

function enrichVerdictWithSolver(base: p.CoachVerdict, chosen: ChosenActionEval): DeepCoachVerdict {
	const lossBb = Math.round(chosen.ev_loss_bb * 100) / 100;
	const lossPct = round1(chosen.ev_loss_pct_of_pot);
	const rating = ratingFromSolverGrade(chosen.grade);
	const freqPct = Math.round(chosen.frequency * 100);
	const summary =
		lossBb <= 0.05
			? `Solver top line (${freqPct}% frequency, ${lossBb.toFixed(2)} BB EV loss).`
			: `Solver grades ${base.label} as ${chosen.grade}: -${lossBb.toFixed(2)} BB EV loss (${lossPct}% of pot, ${freqPct}% solver freq).`;
	return {
		...base,
		rating,
		summary,
		ev_loss_bb: lossBb,
		ev_loss_pct_of_pot: lossPct,
		solver_grade: chosen.grade
	};
}

async function enrichWithPostflopSolver(
	advice: DeepCoachAdvice,
	view: SeatView,
	chosen: { action: ActionKind; amount: number | null } | null,
	options: { solver?: NativeCoachSolver | null; timeLimitMs?: number }
): Promise<void> {
	const built = buildPostflopSolverRequest(view, chosen, options.timeLimitMs);
	if (built === null) {
		advice.solver = null;
		advice.solver_note =
			'Exact postflop solver covers heads-up postflop spots with chips behind; showing blueprint and fundamentals.';
		return;
	}
	const addon = options.solver !== undefined ? options.solver : nativeCoachSolver();
	if (addon === null) {
		advice.solver = null;
		advice.solver_note =
			'Exact postflop solver addon is not loaded on this server; showing blueprint and fundamentals.';
		return;
	}
	try {
		const solved = await solvePostflopNative(built.request, addon);
		if (solved) {
			advice.solver = toSolverBreakdown(solved, built.oopRange, built.ipRange);
			advice.solver_note = null;
			if (advice.verdict && solved.hero?.chosen_action) {
				advice.verdict = enrichVerdictWithSolver(advice.verdict, solved.hero.chosen_action);
			}
		} else {
			advice.solver = null;
			advice.solver_note =
				'Exact postflop solver addon is not loaded on this server; showing blueprint and fundamentals.';
		}
	} catch {
		advice.solver = null;
		advice.solver_note =
			'Postflop subgame exceeded solver budget for this line; showing blueprint and fundamentals.';
	}
}

/**
 * Enriched async coaching for Practice Coach and post-hand Replay (P15.3, P17.1).
 * Strictly NEVER called on live competitive wallet/tournament tables.
 * Routes blueprint & fundamentals analysis through unified Rust `ServedCoach`,
 * with optional live HU river search (Practice Coach) and bounded exact postflop
 * `rivermind-solver` solving.
 */
export async function analyzeDecisionDeep(
	view: SeatView,
	hard: ChampionPolicy | null,
	options: AnalyzeDeepOptions = {}
): Promise<DeepCoachAdvice> {
	const base = await analyzeDecision(view, hard, options);
	const advice: DeepCoachAdvice = {
		...base,
		bot: base.bot ? { ...base.bot, notes: [...base.bot.notes] } : null,
		...(base.verdict ? { verdict: { ...base.verdict } } : {})
	};

	// 1. Live HU river search in Practice Coach when Hard has search loaded.
	if (
		options.liveSearch &&
		hard?.search &&
		view.seatOrder.length === 2 &&
		(view.street === RIVER || (view.street === TURN && hard.search.settings.turn))
	) {
		try {
			const searcher = hard.search.forTable();
			const rng = publicRng(view);
			const searchedAction = await searcher.act(view, rng);
			if (searcher.lastSearched && advice.bot && view.legal) {
				const label = formatCoachAction(
					searchedAction.kind,
					searchedAction.amount ?? null,
					view.legal
				);
				advice.bot.searched = true;
				advice.bot.search_action = label;
				advice.bot.search_seconds = Math.round(searcher.lastSeconds * 1000) / 1000;
				const searchCaveat = `Live heads-up ${STREET_LABELS[view.street]} search ran for this practice spot (chose ${label}).`;
				advice.bot.notes.push(searchCaveat);
			}
		} catch {
			// Graceful fallback to blueprint mix if search times out.
		}
	}

	// 2. Bounded exact postflop solve via rivermind-solver when available.
	if (options.solve !== false && view.street >= FLOP) {
		await enrichWithPostflopSolver(advice, view, options.chosen ?? null, {
			solver: options.solver,
			timeLimitMs: options.timeLimitMs
		});
	}

	return advice;
}

export interface AnalyzeHandDeepOptions {
	onlyAction?: number | null;
	/** When true, run exact postflop rivermind-solver solving on targeted postflop HU decision(s). */
	solve?: boolean;
	solver?: NativeCoachSolver | null;
	nativeCoach?: NativeCoach | null;
	timeLimitMs?: number;
}

/**
 * Analyze a finished hand record for Replay Coach with unified Rust `ServedCoach` (P17.1)
 * and optional `rivermind-solver` postflop solver enrichment (P15.3). Strictly post-hand
 * and viewer-only (D-2).
 */
export async function analyzeHandRecordDeep(
	record: Record<string, unknown>,
	viewerSeat: number,
	hard: ChampionPolicy | null,
	options: AnalyzeHandDeepOptions = {}
): Promise<{ canReplayFromHere: boolean; decisions: DeepCoachAdvice[] }> {
	const onlyAction = options.onlyAction ?? null;
	const history = historyFromDict(record);
	let current = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	const dealtCount = current.dealtIn.filter(Boolean).length;
	const spots: {
		view: SeatView;
		actionIndex: number;
		chosen: { action: ActionKind; amount: number | null };
	}[] = [];

	for (let i = 0; i < history.actions.length; i++) {
		const act = history.actions[i];
		const actingSeat = current.toAct;
		if (actingSeat === viewerSeat && (onlyAction === null || onlyAction === i)) {
			spots.push({
				view: seatView(current, viewerSeat),
				actionIndex: i,
				chosen: { action: act.kind, amount: act.amount ?? null }
			});
			if (spots.length >= MAX_HAND_DECISIONS) break;
		}
		current = apply(current, act);
		if (isOver(current)) break;
	}

	const wantSolve = options.solve === true || (onlyAction !== null && options.solve !== false);
	let solvedBudget = onlyAction !== null ? 1 : wantSolve ? 2 : 0;

	const parsed = await analyzeHandRecord(record, viewerSeat, hard, onlyAction, {
		nativeCoach: options.nativeCoach
	});
	const spotByAction = new Map(spots.map((s) => [s.actionIndex, s]));
	const decisions: DeepCoachAdvice[] = [];
	for (const base of parsed.decisions) {
		const advice: DeepCoachAdvice = {
			...base,
			bot: base.bot ? { ...base.bot, notes: [...base.bot.notes] } : null,
			...(base.verdict ? { verdict: { ...base.verdict } } : {})
		};
		const spot = base.action_index !== null ? spotByAction.get(base.action_index) : undefined;
		const solveThis =
			wantSolve && solvedBudget > 0 && spot !== undefined && spot.view.street >= FLOP;
		if (solveThis) {
			solvedBudget -= 1;
			await enrichWithPostflopSolver(advice, spot.view, spot.chosen, {
				solver: options.solver,
				timeLimitMs: options.timeLimitMs
			});
		}
		decisions.push(advice);
	}
	return {
		canReplayFromHere: dealtCount >= 2 && dealtCount <= 9,
		decisions
	};
}

export interface EphemeralImportedHand {
	ephemeral: true;
	notice: string;
	parsed: ParsedHandSummary;
	spots: ImportedSpotSummary[];
	solved_spot_index: number | null;
	solved_spot: CoachSolverBreakdown | null;
	caveats: readonly string[];
}

/**
 * Parse an external PokerStars or PHH hand history strictly in memory (Q-18: never persisted
 * to `hands`, stats, or training data), returning replayable hand data, extracted postflop
 * study spots, and an optional immediate `rivermind-solver` solve of `solveSpotIndex`.
 */
export async function importExternalHand(
	text: string,
	options: {
		solveSpotIndex?: number | null;
		solver?: NativeCoachSolver | null;
		timeLimitMs?: number;
	} = {}
): Promise<EphemeralImportedHand> {
	const addon = options.solver !== undefined ? options.solver : nativeCoachSolver();
	if (addon === null) {
		throw new Error(
			'External hand history import requires the native solver addon (rivermind.node), which is not loaded on this server.'
		);
	}
	const parsed = await parseHandHistoryNative(text, addon);
	if (parsed === null) {
		throw new Error('External hand history parser is unavailable.');
	}

	let solvedSpotIndex: number | null = null;
	let solvedSpot: CoachSolverBreakdown | null = null;
	const targetIdx = options.solveSpotIndex ?? null;
	if (targetIdx !== null) {
		if (!Number.isInteger(targetIdx) || targetIdx < 0 || targetIdx >= parsed.spots.length) {
			throw new RangeError('Requested study spot index is out of range for this hand.');
		}
		const spot = parsed.spots[targetIdx];
		if (!spot.solvable_heads_up || !spot.suggested_ranges) {
			throw new RangeError(
				spot.unsolvable_reason ?? 'That study spot is not a solvable heads-up postflop spot.'
			);
		}
		const bb = parsed.big_blind && parsed.big_blind > 0 ? parsed.big_blind : 1;
		const heroCards = parsed.hero_cards ? parsed.hero_cards.replace(/\s+/g, '') : null;
		const req: PostflopCoachRequest = {
			board: spot.board,
			oop_range: spot.suggested_ranges.oop_range,
			ip_range: spot.suggested_ranges.ip_range,
			starting_pot: spot.starting_pot_raw,
			effective_stack: spot.effective_stack_raw,
			big_blind: bb,
			hero_cards: heroCards,
			raise_cap: 1,
			time_limit_ms: Math.max(100, Math.min(5000, Math.round(options.timeLimitMs ?? 1500)))
		};
		const solved = await solvePostflopNative(req, addon);
		if (solved) {
			solvedSpotIndex = targetIdx;
			solvedSpot = toSolverBreakdown(
				solved,
				spot.suggested_ranges.oop_range,
				spot.suggested_ranges.ip_range
			);
		}
	}

	return {
		ephemeral: true,
		notice: EPHEMERAL_IMPORT_NOTICE,
		parsed,
		spots: parsed.spots,
		solved_spot_index: solvedSpotIndex,
		solved_spot: solvedSpot,
		caveats: SOLVER_CAVEATS
	};
}
