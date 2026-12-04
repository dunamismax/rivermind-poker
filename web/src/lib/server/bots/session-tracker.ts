// Per-table in-memory opponent session tracker (P9.15, P10.3).
//
// Shared read-only session observer for both RiverMind Hard safe session
// adaptation (P9.15) and RiverMind Lifelike human-like table reads (P10.3).
//
// Privacy and fairness invariants (Q-6, D-12, D-2):
// - Strictly in-memory per table (`forTable` lifecycle), cleared on table close
//   and whenever a seat is vacated or taken by a different player.
// - NEVER persisted to PostgreSQL and NEVER shared across tables.
// - Observes ONLY public information (dealt-in seats, public actions, streets,
//   pots, and cards explicitly tabled/shown in `result.shown`). Mucked, folded
//   or unseen hole cards are never inspected.
// - Uses bounded exponential recency decay + Bayesian Beta shrinkage centered
//   on P10.1's PHH human macro profiles, so repeated open-shoves (#45611-#45697)
//   are caught within 2-3 shoves while a "trap-switcher" who later tightens up
//   decays smoothly back toward baseline without lagging forever.

import { evaluate, MAX_PAIR } from '../../engine/evaluator.ts';
import {
	FLOP,
	PREFLOP,
	RIVER,
	type ActionRecord,
	type HandState,
	type HoleCards
} from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import { chenScore } from './policies.ts';

/** Seat-count format aligned with `SeatFormat` in `crates/rivermind-core/src/phh.rs`. */
export type SessionFormat = 'hu' | '6max' | '9max';

export function sessionFormatForSeats(seatCount: number): SessionFormat {
	if (seatCount <= 2) return 'hu';
	if (seatCount <= 6) return '6max';
	return '9max';
}

/** Public format-level human macro priors from P10.1 (`docs/evaluations/phh-human-prior.md`). */
export interface FormatPriors {
	readonly vpip: number;
	readonly pfr: number;
	readonly limp: number;
	readonly threeBet: number;
	readonly foldToThreeBet: number;
	readonly cbet: number;
	readonly foldToCbet: number;
	readonly riverAggression: number;
	readonly openShove: number;
}

export const FORMAT_PRIORS: Readonly<Record<SessionFormat, FormatPriors>> = Object.freeze({
	hu: Object.freeze({
		vpip: 0.522,
		pfr: 0.359,
		limp: 0.048,
		threeBet: 0.148,
		foldToThreeBet: 0.45,
		cbet: 0.638,
		foldToCbet: 0.45,
		riverAggression: 0.34,
		openShove: 0.002
	}),
	'6max': Object.freeze({
		vpip: 0.273,
		pfr: 0.16,
		limp: 0.053,
		threeBet: 0.061,
		foldToThreeBet: 0.55,
		cbet: 0.655,
		foldToCbet: 0.48,
		riverAggression: 0.32,
		openShove: 0.002
	}),
	'9max': Object.freeze({
		vpip: 0.208,
		pfr: 0.089,
		limp: 0.084,
		threeBet: 0.033,
		foldToThreeBet: 0.58,
		cbet: 0.679,
		foldToCbet: 0.5,
		riverAggression: 0.3,
		openShove: 0.002
	})
});

/** Exponential recency decay and Bayesian shrinkage settings. */
export interface SessionTrackerConfig {
	/** Per-opportunity decay for general stats (asymptotic cap 1/(1-gamma) ~ 16.7). */
	readonly generalDecay: number;
	/** Per-opportunity decay for open-shove tracking (faster decay for trap-switchers). */
	readonly shoveDecay: number;
	/** Per-hand decay for recent shown bluffs. */
	readonly bluffDecay: number;
	/** Prior pseudo-count for general frequency stats. */
	readonly generalPriorWeight: number;
	/** Smaller prior pseudo-count for open-shove rate so 2-3 shoves register promptly. */
	readonly shovePriorWeight: number;
	/** Rolling window length for recent open-shove opportunities. */
	readonly rollingShoveWindow: number;
	/** Rolling window length for recent preflop all-ins (any preflop jam). */
	readonly rollingAllInWindow: number;
	/** Maximum public showdowns retained per seat. */
	readonly maxRecentShowdowns: number;
}

export const DEFAULT_TRACKER_CONFIG: SessionTrackerConfig = Object.freeze({
	generalDecay: 0.94,
	shoveDecay: 0.85,
	bluffDecay: 0.88,
	generalPriorWeight: 12,
	shovePriorWeight: 3,
	rollingShoveWindow: 10,
	rollingAllInWindow: 10,
	maxRecentShowdowns: 8
});

/** Bayesian regularized estimate of one binary player frequency. */
export interface RateEstimate {
	/** Posterior mean in [0, 1], shrunk toward `prior` with bounded recency decay. */
	readonly estimate: number;
	/** Format prior mean in [0, 1]. */
	readonly prior: number;
	/** Decayed effective number of observed opportunities. */
	readonly effectiveTrials: number;
	/** Raw integer count of observed hits this seat session. */
	readonly rawHits: number;
	/** Raw integer count of observed opportunities this seat session. */
	readonly rawTrials: number;
	/** Shrinkage weight of data vs prior, in [0, 1). */
	readonly confidence: number;
}

/** One publicly shown showdown for a seat (strictly from `result.shown`). */
export interface ShownShowdown {
	readonly handNo: number;
	readonly cards: HoleCards;
	readonly board: readonly number[];
	readonly handRank: number;
	readonly won: boolean;
	readonly wasRiverAggressor: boolean;
	readonly wasPreflopOpenShove: boolean;
	readonly shownBluff: boolean;
}

/** High-level bounded session flags derived purely from public reads. */
export interface SeatReadFlags {
	/** Repeated preflop open-shover (caught within 2-3 consecutive/rolling shoves). */
	readonly repeatedOpenShover: boolean;
	/** High-VPIP, low-PFR passive opponent. */
	readonly loosePassive: boolean;
	/** Very tight, high-folding opponent. */
	readonly tightNit: boolean;
	/** High-PFR / relentless preflop opener. */
	readonly aggressiveOpener: boolean;
	/** Recently showed down a bluff (weak river aggression or trash preflop shove). */
	readonly recentBluffer: boolean;
}

/** Prior probability a fresh seat is in the wide-shove regime (matches Rust `HMM_SHOVE_PRIOR`). */
export const HMM_SHOVE_PRIOR = 0.01;
const HMM_P_SHOVE_WIDE = 0.85;
const HMM_P_SHOVE_NORMAL = 0.04;
const HMM_SWITCH_TO_NORMAL = 0.1;
const HMM_SWITCH_TO_WIDE = 0.005;

/**
 * Exact 2-state Bayesian Hidden Markov Model filter step for repeated open-shoves
 * (`P9.15`, mirrors `hmm_shove_step` in `crates/rivermind-core/src/pikl.rs`).
 */
export function hmmShoveStep(prevProb: number, shoved: boolean): number {
	const p =
		Number.isFinite(prevProb) && prevProb > 0
			? Math.min(1 - 1e-6, Math.max(1e-6, prevProb))
			: HMM_SHOVE_PRIOR;
	const pred = p * (1 - HMM_SWITCH_TO_NORMAL) + (1 - p) * HMM_SWITCH_TO_WIDE;
	const likeW = shoved ? HMM_P_SHOVE_WIDE : 1 - HMM_P_SHOVE_WIDE;
	const likeN = shoved ? HMM_P_SHOVE_NORMAL : 1 - HMM_P_SHOVE_NORMAL;
	const num = pred * likeW;
	const den = num + (1 - pred) * likeN;
	return den > 0 ? Math.min(1 - 1e-6, Math.max(1e-6, num / den)) : HMM_SHOVE_PRIOR;
}

/** Immutable read-only snapshot of one seat's public session tendencies. */
export interface SeatSessionRead {
	readonly seat: number;
	readonly playerId: string | null;
	readonly format: SessionFormat;
	readonly handsObserved: number;
	readonly effectiveHands: number;
	readonly vpip: RateEstimate;
	readonly pfr: RateEstimate;
	readonly limp: RateEstimate;
	readonly threeBet: RateEstimate;
	readonly foldToThreeBet: RateEstimate;
	readonly cbet: RateEstimate;
	readonly foldToCbet: RateEstimate;
	readonly riverAggression: RateEstimate;
	/** Smoothed postflop river aggression factor `(bets+raises+prior)/(calls+prior)`. */
	readonly riverAggFactor: number;
	readonly openShove: RateEstimate;
	/** Consecutive unopened preflop opportunities in which this seat open-shoved. */
	readonly consecutiveOpenShoves: number;
	/** Consecutive trailing unopened preflop opportunities without an open-shove. */
	readonly consecutiveNonShoves: number;
	/** Online 2-state Bayesian HMM posterior `P(wide_shover | history)` in `[0, 1]`. */
	readonly hmmShoveProb: number;
	/** Open-shoves in the most recent rolling window of unopened opportunities. */
	readonly rollingOpenShoves: number;
	/** Number of unopened opportunities currently in the rolling window. */
	readonly rollingOpenShoveOpps: number;
	/** Preflop all-ins (including over-shoves/jams) in the recent rolling window. */
	readonly recentPreflopAllIns: number;
	/** Decayed count of recently shown bluffs. */
	readonly recentShownBluffs: number;
	/** Most recent publicly shown showdowns (newest last). */
	readonly recentShowdowns: readonly ShownShowdown[];
	readonly flags: SeatReadFlags;
}

/** Minimal seat shape needed to detect seat departures and re-seating. */
export interface TrackedSeatOccupant {
	readonly playerId: string;
}

/** Minimal finished-hand shape matching `Table`'s `Finished` record. */
export interface ObservedFinishedHand {
	readonly handNo: number;
	readonly state: HandState;
	readonly seats: readonly (TrackedSeatOccupant | null)[];
}

/** Read-only view exposed to session-aware bot policies (`P9.15`, `P10.3`). */
export interface ReadonlyTableSession {
	readonly seatCount: number;
	readonly format: SessionFormat;
	readonly handsObserved: number;
	seatRead(seat: number): SeatSessionRead;
	readWithCurrentHand(seat: number, view: SeatView): SeatSessionRead;
	snapshot(): readonly SeatSessionRead[];
}

interface DecayedCounter {
	decayedHits: number;
	decayedTrials: number;
	rawHits: number;
	rawTrials: number;
}

function emptyCounter(): DecayedCounter {
	return { decayedHits: 0, decayedTrials: 0, rawHits: 0, rawTrials: 0 };
}

function cloneCounter(c: DecayedCounter): DecayedCounter {
	return {
		decayedHits: c.decayedHits,
		decayedTrials: c.decayedTrials,
		rawHits: c.rawHits,
		rawTrials: c.rawTrials
	};
}

function recordCounter(c: DecayedCounter, hit: boolean, decay: number): void {
	c.decayedHits = c.decayedHits * decay + (hit ? 1 : 0);
	c.decayedTrials = c.decayedTrials * decay + 1;
	c.rawTrials += 1;
	if (hit) c.rawHits += 1;
}

function estimateRate(c: DecayedCounter, prior: number, priorWeight: number): RateEstimate {
	const alpha = prior * priorWeight;
	const denom = priorWeight + c.decayedTrials;
	const estimate = denom > 0 ? (alpha + c.decayedHits) / denom : prior;
	const confidence = denom > 0 ? c.decayedTrials / denom : 0;
	return Object.freeze({
		estimate,
		prior,
		effectiveTrials: c.decayedTrials,
		rawHits: c.rawHits,
		rawTrials: c.rawTrials,
		confidence
	});
}

interface SeatRecord {
	playerId: string | null;
	handsObserved: number;
	effectiveHands: number;
	vpip: DecayedCounter;
	pfr: DecayedCounter;
	limp: DecayedCounter;
	threeBet: DecayedCounter;
	foldToThreeBet: DecayedCounter;
	cbet: DecayedCounter;
	foldToCbet: DecayedCounter;
	riverAggression: DecayedCounter;
	riverBetsRaises: number;
	riverCalls: number;
	openShove: DecayedCounter;
	consecutiveOpenShoves: number;
	consecutiveNonShoves: number;
	hmmShoveProb: number;
	rollingOpenShoveHistory: boolean[];
	rollingAllInHistory: boolean[];
	recentShownBluffs: number;
	recentShowdowns: ShownShowdown[];
}

function emptySeatRecord(playerId: string | null = null): SeatRecord {
	return {
		playerId,
		handsObserved: 0,
		effectiveHands: 0,
		vpip: emptyCounter(),
		pfr: emptyCounter(),
		limp: emptyCounter(),
		threeBet: emptyCounter(),
		foldToThreeBet: emptyCounter(),
		cbet: emptyCounter(),
		foldToCbet: emptyCounter(),
		riverAggression: emptyCounter(),
		riverBetsRaises: 0,
		riverCalls: 0,
		openShove: emptyCounter(),
		consecutiveOpenShoves: 0,
		consecutiveNonShoves: 0,
		hmmShoveProb: HMM_SHOVE_PRIOR,
		rollingOpenShoveHistory: [],
		rollingAllInHistory: [],
		recentShownBluffs: 0,
		recentShowdowns: []
	};
}

function cloneSeatRecord(r: SeatRecord): SeatRecord {
	return {
		playerId: r.playerId,
		handsObserved: r.handsObserved,
		effectiveHands: r.effectiveHands,
		vpip: cloneCounter(r.vpip),
		pfr: cloneCounter(r.pfr),
		limp: cloneCounter(r.limp),
		threeBet: cloneCounter(r.threeBet),
		foldToThreeBet: cloneCounter(r.foldToThreeBet),
		cbet: cloneCounter(r.cbet),
		foldToCbet: cloneCounter(r.foldToCbet),
		riverAggression: cloneCounter(r.riverAggression),
		riverBetsRaises: r.riverBetsRaises,
		riverCalls: r.riverCalls,
		openShove: cloneCounter(r.openShove),
		consecutiveOpenShoves: r.consecutiveOpenShoves,
		consecutiveNonShoves: r.consecutiveNonShoves,
		hmmShoveProb: r.hmmShoveProb,
		rollingOpenShoveHistory: [...r.rollingOpenShoveHistory],
		rollingAllInHistory: [...r.rollingAllInHistory],
		recentShownBluffs: r.recentShownBluffs,
		recentShowdowns: [...r.recentShowdowns]
	};
}

interface SeatHandMetrics {
	dealtIn: boolean;
	vpip: boolean;
	pfr: boolean;
	limpOpp: boolean;
	limped: boolean;
	openShoveOpp: boolean;
	openShoved: boolean;
	preflopAllIn: boolean;
	threeBetOpp: boolean;
	threeBet: boolean;
	foldToThreeBetOpp: boolean;
	foldToThreeBet: boolean;
	cbetOpp: boolean;
	cbet: boolean;
	foldToCbetOpp: boolean;
	foldToCbet: boolean;
	riverActions: boolean[]; // true = bet/raise, false = check/call/fold
	riverBetsRaises: number;
	riverCalls: number;
	wasRiverAggressor: boolean;
}

function emptyHandMetrics(dealtIn: boolean): SeatHandMetrics {
	return {
		dealtIn,
		vpip: false,
		pfr: false,
		limpOpp: false,
		limped: false,
		openShoveOpp: false,
		openShoved: false,
		preflopAllIn: false,
		threeBetOpp: false,
		threeBet: false,
		foldToThreeBetOpp: false,
		foldToThreeBet: false,
		cbetOpp: false,
		cbet: false,
		foldToCbetOpp: false,
		foldToCbet: false,
		riverActions: [],
		riverBetsRaises: 0,
		riverCalls: 0,
		wasRiverAggressor: false
	};
}

interface PublicHandShape {
	readonly config: { readonly bigBlind: number };
	readonly bigBlindSeat: number;
	readonly startingStacks: readonly (number | null)[];
	readonly dealtIn: readonly boolean[];
	readonly posts: readonly { readonly seat: number; readonly amount: number }[];
	readonly actions: readonly ActionRecord[];
}

/**
 * Extract per-seat public action metrics from a hand's public action stream.
 * Never reads `holeCards` or undealt cards.
 */
function extractPublicMetrics(hand: PublicHandShape): SeatHandMetrics[] {
	const n = hand.dealtIn.length;
	const metrics = Array.from({ length: n }, (_, s) => emptyHandMetrics(hand.dealtIn[s]));
	const remaining = hand.startingStacks.map((s) => s ?? 0);
	const streetBets = new Array<number>(n).fill(0);
	for (const post of hand.posts) {
		remaining[post.seat] = Math.max(0, remaining[post.seat] - post.amount);
	}
	// Track preflop street bets from blinds (antes do not count toward street bet).
	let currentBet = hand.config.bigBlind;
	let currentStreet = PREFLOP;

	let pfRaises = 0;
	let openerSeat: number | null = null;
	let threeBettorSeat: number | null = null;
	let lastPfAggressor: number | null = null;

	let flopBets = 0;
	let cbetBy: number | null = null;

	for (const a of hand.actions) {
		if (a.street !== currentStreet) {
			currentStreet = a.street;
			currentBet = 0;
			streetBets.fill(0);
		}
		const m = metrics[a.seat];
		if (!m || !m.dealtIn) continue;

		const remBefore = remaining[a.seat];
		const isAgg = a.kind === 'bet' || a.kind === 'raise';

		if (a.street === PREFLOP) {
			if (a.kind === 'call' || isAgg) m.vpip = true;
			if (isAgg) m.pfr = true;

			if (pfRaises === 0) {
				// First unopened/limped preflop decision by this seat.
				if (!m.openShoveOpp) {
					m.openShoveOpp = true;
					const nearAllIn =
						isAgg &&
						(a.allIn ||
							(remBefore > 0 && a.added >= remBefore * 0.85 && a.to >= hand.config.bigBlind * 10));
					if (nearAllIn) m.openShoved = true;
				}
				if (!m.limpOpp && !(a.seat === hand.bigBlindSeat && a.kind === 'check')) {
					m.limpOpp = true;
					if (a.kind === 'call') m.limped = true;
				}
			} else if (pfRaises === 1 && a.seat !== openerSeat) {
				// Facing a single open raise with chips to 3-bet.
				const owed = Math.max(0, currentBet - streetBets[a.seat]);
				if (!m.threeBetOpp && (isAgg || remBefore > owed)) {
					m.threeBetOpp = true;
					if (isAgg) {
						m.threeBet = true;
						threeBettorSeat = a.seat;
					}
				}
			} else if (pfRaises >= 2 && a.seat === openerSeat && threeBettorSeat !== null) {
				if (!m.foldToThreeBetOpp) {
					m.foldToThreeBetOpp = true;
					if (a.kind === 'fold') m.foldToThreeBet = true;
				}
			}

			if (isAgg && a.allIn) m.preflopAllIn = true;

			if (isAgg) {
				pfRaises += 1;
				if (pfRaises === 1) openerSeat = a.seat;
				else if (pfRaises === 2 && threeBettorSeat === null) threeBettorSeat = a.seat;
				lastPfAggressor = a.seat;
			}
		} else if (a.street === FLOP) {
			if (lastPfAggressor !== null && a.seat === lastPfAggressor && flopBets === 0 && !m.cbetOpp) {
				m.cbetOpp = true;
				if (a.kind === 'bet') {
					m.cbet = true;
					cbetBy = a.seat;
				}
			} else if (cbetBy !== null && a.seat !== cbetBy && flopBets === 1 && !m.foldToCbetOpp) {
				m.foldToCbetOpp = true;
				if (a.kind === 'fold') m.foldToCbet = true;
			}
			if (isAgg) flopBets += 1;
		} else if (a.street === RIVER) {
			m.riverActions.push(isAgg);
			if (isAgg) {
				m.riverBetsRaises += 1;
				m.wasRiverAggressor = true;
			} else if (a.kind === 'call') {
				m.riverCalls += 1;
			}
		}

		remaining[a.seat] = Math.max(0, remBefore - a.added);
		if (a.kind !== 'fold') streetBets[a.seat] = a.to;
		if (isAgg && a.to > currentBet) currentBet = a.to;
	}

	return metrics;
}

function pushBounded<T>(arr: T[], value: T, limit: number): void {
	arr.push(value);
	if (arr.length > limit) arr.splice(0, arr.length - limit);
}

function applyHandMetrics(rec: SeatRecord, m: SeatHandMetrics, config: SessionTrackerConfig): void {
	if (!m.dealtIn) return;
	rec.handsObserved += 1;
	rec.effectiveHands = rec.effectiveHands * config.generalDecay + 1;
	rec.recentShownBluffs *= config.bluffDecay;

	recordCounter(rec.vpip, m.vpip, config.generalDecay);
	recordCounter(rec.pfr, m.pfr, config.generalDecay);
	if (m.limpOpp) recordCounter(rec.limp, m.limped, config.generalDecay);
	if (m.threeBetOpp) recordCounter(rec.threeBet, m.threeBet, config.generalDecay);
	if (m.foldToThreeBetOpp) {
		recordCounter(rec.foldToThreeBet, m.foldToThreeBet, config.generalDecay);
	}
	if (m.cbetOpp) recordCounter(rec.cbet, m.cbet, config.generalDecay);
	if (m.foldToCbetOpp) recordCounter(rec.foldToCbet, m.foldToCbet, config.generalDecay);

	for (const agg of m.riverActions) {
		recordCounter(rec.riverAggression, agg, config.generalDecay);
	}
	if (m.riverBetsRaises > 0 || m.riverCalls > 0) {
		rec.riverBetsRaises = rec.riverBetsRaises * config.generalDecay + m.riverBetsRaises;
		rec.riverCalls = rec.riverCalls * config.generalDecay + m.riverCalls;
	}

	if (m.openShoveOpp) {
		recordCounter(rec.openShove, m.openShoved, config.shoveDecay);
		rec.hmmShoveProb = hmmShoveStep(rec.hmmShoveProb, m.openShoved);
		if (m.openShoved) {
			rec.consecutiveOpenShoves += 1;
			rec.consecutiveNonShoves = 0;
		} else {
			rec.consecutiveOpenShoves = 0;
			rec.consecutiveNonShoves += 1;
		}
		pushBounded(rec.rollingOpenShoveHistory, m.openShoved, config.rollingShoveWindow);
	}
	pushBounded(rec.rollingAllInHistory, m.preflopAllIn, config.rollingAllInWindow);
}

function buildSeatRead(
	seat: number,
	rec: SeatRecord,
	format: SessionFormat,
	config: SessionTrackerConfig
): SeatSessionRead {
	const priors = FORMAT_PRIORS[format];
	const vpip = estimateRate(rec.vpip, priors.vpip, config.generalPriorWeight);
	const pfr = estimateRate(rec.pfr, priors.pfr, config.generalPriorWeight);
	const limp = estimateRate(rec.limp, priors.limp, config.generalPriorWeight);
	const threeBet = estimateRate(rec.threeBet, priors.threeBet, config.generalPriorWeight);
	const foldToThreeBet = estimateRate(
		rec.foldToThreeBet,
		priors.foldToThreeBet,
		config.generalPriorWeight
	);
	const cbet = estimateRate(rec.cbet, priors.cbet, config.generalPriorWeight);
	const foldToCbet = estimateRate(rec.foldToCbet, priors.foldToCbet, config.generalPriorWeight);
	const riverAggression = estimateRate(
		rec.riverAggression,
		priors.riverAggression,
		config.generalPriorWeight
	);
	const openShove = estimateRate(rec.openShove, priors.openShove, config.shovePriorWeight);

	const riverAggFactor = (rec.riverBetsRaises + 2.0) / (rec.riverCalls + 1.0);
	const rollingOpenShoves = rec.rollingOpenShoveHistory.filter(Boolean).length;
	const rollingOpenShoveOpps = rec.rollingOpenShoveHistory.length;
	const recentPreflopAllIns = rec.rollingAllInHistory.filter(Boolean).length;

	// High-level read flags with clear sample and streak thresholds:
	// - Repeated open-shover: 2+ consecutive open-shoves, or 3+ open-shoves in the
	//   recent rolling window, or Bayesian decayed open-shove estimate >= 0.35.
	const repeatedOpenShover =
		rec.consecutiveOpenShoves >= 2 ||
		rollingOpenShoves >= 3 ||
		(openShove.effectiveTrials >= 2 && openShove.estimate >= 0.35);

	const enoughHands = rec.effectiveHands >= 5;
	const loosePassive =
		enoughHands && vpip.estimate >= priors.vpip + 0.16 && pfr.estimate <= vpip.estimate * 0.35;
	const tightNit =
		enoughHands &&
		vpip.estimate <= Math.max(0.08, priors.vpip - 0.12) &&
		pfr.estimate <= Math.max(0.05, priors.pfr - 0.06);
	const aggressiveOpener = enoughHands && pfr.estimate >= priors.pfr + 0.18;
	const recentBluffer = rec.recentShownBluffs >= 0.75;

	return Object.freeze({
		seat,
		playerId: rec.playerId,
		format,
		handsObserved: rec.handsObserved,
		effectiveHands: rec.effectiveHands,
		vpip,
		pfr,
		limp,
		threeBet,
		foldToThreeBet,
		cbet,
		foldToCbet,
		riverAggression,
		riverAggFactor,
		openShove,
		consecutiveOpenShoves: rec.consecutiveOpenShoves,
		consecutiveNonShoves: rec.consecutiveNonShoves,
		hmmShoveProb: rec.hmmShoveProb,
		rollingOpenShoves,
		rollingOpenShoveOpps,
		recentPreflopAllIns,
		recentShownBluffs: rec.recentShownBluffs,
		recentShowdowns: Object.freeze([...rec.recentShowdowns]),
		flags: Object.freeze({
			repeatedOpenShover,
			loosePassive,
			tightNit,
			aggressiveOpener,
			recentBluffer
		})
	});
}

/**
 * In-memory per-table opponent session tracker (`forTable` lifecycle).
 *
 * Strictly ephemeral: lives only in RAM for one table instance, resets any seat
 * on departure or re-seating, clears completely on table close, and observes
 * only public hand events and explicitly shown showdown cards (`result.shown`).
 */
export class TableSessionTracker implements ReadonlyTableSession {
	readonly seatCount: number;
	readonly format: SessionFormat;
	readonly config: SessionTrackerConfig;
	private readonly records: SeatRecord[];
	private totalHands = 0;
	private lastHandNo = 0;

	private constructor(seatCount: number, config: SessionTrackerConfig) {
		if (!Number.isInteger(seatCount) || seatCount < 2 || seatCount > 9) {
			throw new RangeError('session tracker requires 2 to 9 seats');
		}
		this.seatCount = seatCount;
		this.format = sessionFormatForSeats(seatCount);
		this.config = config;
		this.records = Array.from({ length: seatCount }, () => emptySeatRecord());
	}

	/** Create an isolated in-memory tracker bound to a single table lifecycle. */
	static forTable(
		seatCount: number,
		config: Partial<SessionTrackerConfig> = {}
	): TableSessionTracker {
		return new TableSessionTracker(
			seatCount,
			Object.freeze({ ...DEFAULT_TRACKER_CONFIG, ...config })
		);
	}

	get handsObserved(): number {
		return this.totalHands;
	}

	/**
	 * Synchronize tracked seats with the table's current occupants.
	 * Any vacated seat or seat taken by a different `playerId` is immediately reset.
	 */
	syncSeats(seats: readonly (TrackedSeatOccupant | null)[]): void {
		for (let s = 0; s < this.seatCount; s++) {
			const nextId = seats[s]?.playerId ?? null;
			if (this.records[s].playerId !== nextId) {
				this.records[s] = emptySeatRecord(nextId);
			}
		}
	}

	/** Clear a single seat's session history (e.g. on leave or bot switch). */
	resetSeat(seat: number): void {
		if (seat < 0 || seat >= this.seatCount) return;
		this.records[seat] = emptySeatRecord();
	}

	/** Wipe all in-memory session state (called on table close). */
	reset(): void {
		for (let s = 0; s < this.seatCount; s++) this.records[s] = emptySeatRecord();
		this.totalHands = 0;
		this.lastHandNo = 0;
	}

	/**
	 * Observe a completed hand from its public actions and explicitly shown
	 * showdown hands (`result.shown`). Deduplicated by `handNo`.
	 */
	observeHand(finished: ObservedFinishedHand): void {
		if (finished.handNo <= this.lastHandNo) return;
		this.lastHandNo = finished.handNo;
		this.totalHands += 1;

		const { state, seats } = finished;
		const metrics = extractPublicMetrics(state);
		const limit = Math.min(this.seatCount, state.dealtIn.length, seats.length);

		for (let s = 0; s < limit; s++) {
			const occupant = seats[s];
			if (!state.dealtIn[s] || occupant === null) continue;
			if (this.records[s].playerId !== occupant.playerId) {
				this.records[s] = emptySeatRecord(occupant.playerId);
			}
			applyHandMetrics(this.records[s], metrics[s], this.config);
		}

		// Public showdowns ONLY: strictly iterate `result.shown`, never `result.mucked`
		// or folded seats' hidden `holeCards`.
		const result = state.result;
		if (result !== null && result.showdown) {
			for (const s of result.shown) {
				if (s < 0 || s >= limit) continue;
				const occupant = seats[s];
				const hole = state.holeCards[s];
				if (occupant === null || hole === null) continue;
				const rec = this.records[s];
				if (rec.playerId !== occupant.playerId) continue;

				const handRank = result.handRanks[s] ?? evaluate([...hole, ...state.board]);
				const won = (result.winnings[s] ?? 0) > 0;
				const wasRiverAggressor = metrics[s].wasRiverAggressor;
				const wasPreflopOpenShove = metrics[s].openShoved;
				const shownBluff =
					(wasRiverAggressor && handRank > MAX_PAIR) ||
					(wasPreflopOpenShove && chenScore(hole) < 6);

				if (shownBluff) rec.recentShownBluffs += 1;
				pushBounded(
					rec.recentShowdowns,
					Object.freeze({
						handNo: finished.handNo,
						cards: Object.freeze([hole[0], hole[1]] as const),
						board: Object.freeze([...state.board]),
						handRank,
						won,
						wasRiverAggressor,
						wasPreflopOpenShove,
						shownBluff
					}),
					this.config.maxRecentShowdowns
				);
			}
		}
	}

	/** Read-only Bayesian session summary for `seat` from all completed hands so far. */
	seatRead(seat: number): SeatSessionRead {
		if (seat < 0 || seat >= this.seatCount) {
			throw new RangeError(`seat ${seat} out of range for ${this.seatCount}-seat table`);
		}
		return buildSeatRead(seat, this.records[seat], this.format, this.config);
	}

	/**
	 * Pure projection folding the current in-progress hand's public actions from
	 * `view` on top of completed-hand session state without mutating the tracker.
	 * Allows catching an opponent's 2nd or 3rd consecutive open-shove on the very
	 * turn the bot faces it.
	 */
	readWithCurrentHand(seat: number, view: SeatView): SeatSessionRead {
		if (seat < 0 || seat >= this.seatCount) {
			throw new RangeError(`seat ${seat} out of range for ${this.seatCount}-seat table`);
		}
		if (!view.actions.length || seat >= view.stacks.length || view.stacks[seat] === null) {
			return this.seatRead(seat);
		}
		const seatActed = view.actions.some((a) => a.seat === seat);
		if (!seatActed) return this.seatRead(seat);

		const dealtIn = view.stacks.map((s) => s !== null);
		const startingStacks = view.stacks.map((s, i) =>
			s === null ? null : s + (view.contributions[i] ?? 0)
		);
		const clone = cloneSeatRecord(this.records[seat]);
		const metrics = extractPublicMetrics({
			config: view.config,
			bigBlindSeat: view.bigBlindSeat,
			startingStacks,
			dealtIn,
			posts: view.posts,
			actions: view.actions
		});
		applyHandMetrics(clone, metrics[seat], this.config);
		return buildSeatRead(seat, clone, this.format, this.config);
	}

	/** Immutable snapshot of all seats at this table. */
	snapshot(): readonly SeatSessionRead[] {
		return Object.freeze(
			Array.from({ length: this.seatCount }, (_, s) =>
				buildSeatRead(s, this.records[s], this.format, this.config)
			)
		);
	}
}

/** Compact JSON shape matching `OpponentRead` in `crates/rivermind-core/src/pikl.rs`. */
export interface NativeOpponentRead {
	readonly seat: number;
	readonly hands_observed: number;
	readonly vpip: number;
	readonly vpip_confidence: number;
	readonly pfr: number;
	readonly pfr_confidence: number;
	readonly three_bet: number;
	readonly three_bet_confidence: number;
	readonly fold_to_three_bet: number;
	readonly fold_to_three_bet_confidence: number;
	readonly cbet: number;
	readonly cbet_confidence: number;
	readonly fold_to_cbet: number;
	readonly fold_to_cbet_confidence: number;
	readonly river_aggression: number;
	readonly river_aggression_confidence: number;
	readonly river_agg_factor: number;
	readonly open_shove_rate: number;
	readonly open_shove_confidence: number;
	readonly consecutive_open_shoves: number;
	readonly consecutive_non_shoves: number;
	readonly rolling_open_shoves: number;
	readonly rolling_open_shove_opps: number;
	readonly recent_preflop_all_ins: number;
	readonly recent_shown_bluffs: number;
	readonly hmm_shove_prob: number;
}

/** Compact JSON shape matching `TableSessionSnapshot` in `crates/rivermind-core/src/pikl.rs`. */
export interface NativeSessionSnapshot {
	readonly seat_count: number;
	readonly seats: NativeOpponentRead[];
}

/**
 * Convert a strictly in-memory `TableSessionTracker` into the compact JSON
 * `TableSessionSnapshot` expected by `crates/rivermind-core` (`adapt.rs` and `pikl.rs`).
 * Folds the current hand's public actions via `readWithCurrentHand` without mutating state.
 */
export function serializeSessionSnapshot(
	session: ReadonlyTableSession,
	view: SeatView
): NativeSessionSnapshot {
	const seats: NativeOpponentRead[] = [];
	for (let s = 0; s < session.seatCount; s++) {
		const r = session.readWithCurrentHand(s, view);
		seats.push({
			seat: r.seat,
			hands_observed: r.handsObserved,
			vpip: r.vpip.estimate,
			vpip_confidence: r.vpip.confidence,
			pfr: r.pfr.estimate,
			pfr_confidence: r.pfr.confidence,
			three_bet: r.threeBet.estimate,
			three_bet_confidence: r.threeBet.confidence,
			fold_to_three_bet: r.foldToThreeBet.estimate,
			fold_to_three_bet_confidence: r.foldToThreeBet.confidence,
			cbet: r.cbet.estimate,
			cbet_confidence: r.cbet.confidence,
			fold_to_cbet: r.foldToCbet.estimate,
			fold_to_cbet_confidence: r.foldToCbet.confidence,
			river_aggression: r.riverAggression.estimate,
			river_aggression_confidence: r.riverAggression.confidence,
			river_agg_factor: r.riverAggFactor,
			open_shove_rate: r.openShove.estimate,
			open_shove_confidence: r.openShove.confidence,
			consecutive_open_shoves: r.consecutiveOpenShoves,
			consecutive_non_shoves: r.consecutiveNonShoves,
			rolling_open_shoves: r.rollingOpenShoves,
			rolling_open_shove_opps: r.rollingOpenShoveOpps,
			recent_preflop_all_ins: r.recentPreflopAllIns,
			recent_shown_bluffs: r.recentShownBluffs,
			hmm_shove_prob: r.hmmShoveProb
		});
	}
	return { seat_count: session.seatCount, seats };
}
