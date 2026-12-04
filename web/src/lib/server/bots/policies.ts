// Simple bots: random, calling station, the min-bet and shove probes, the
// frozen legacy Chen-score probe (`heuristic_v1` for historical report
// reproducibility), and the rebuilt coherent recreational RiverMind Easy
// (`heuristic`, P10.2). Held byte-for-byte to the Rust core's `simple.rs` by
// `scripts/bots-parity.ts`.

import { evaluate, MAX_FULL_HOUSE } from '../../engine/evaluator.ts';
import {
	Action,
	FLOP,
	PREFLOP,
	RIVER,
	TURN,
	type ActionKind,
	type HoleCards,
	type LegalActions
} from '../engine/state.ts';
import { opponents, stackOf, streetActions, type SeatView } from '../engine/view.ts';
import { PythonRandom } from './mt.ts';

/** What a bot draws its random choices from: Python's generator, ported. */
export type BotRandom = Pick<PythonRandom, 'random' | 'below' | 'randint' | 'choice'>;

export interface Policy {
	readonly name: string;
	/** Choose a legal action for `view.seat`, which must be the seat to act. */
	act(view: SeatView, rng: BotRandom): Action;
}

export function legalOf(view: SeatView): LegalActions {
	if (view.legal === null) throw new Error(`S${view.seat} is not the seat to act`);
	return view.legal;
}

export function passive(legal: LegalActions): Action {
	return legal.canCheck ? Action.check() : Action.call();
}

const isAggressive = (kind: ActionKind) => kind === 'bet' || kind === 'raise';

/** Picks uniformly among fold, check or call, and bet or raise, then a uniform size. It never folds when it could check. */
export class RandomPolicy implements Policy {
	readonly name = 'random';

	act(view: SeatView, rng: BotRandom): Action {
		const legal = legalOf(view);
		const kinds = ['passive'];
		if (legal.canFold) kinds.push('fold');
		if (legal.raiseKind !== null) kinds.push('raise');
		const kind = rng.choice(kinds);
		if (kind === 'fold') return Action.fold();
		if (kind === 'raise' && legal.raiseKind !== null) {
			return Action.of(legal.raiseKind, rng.randint(legal.minTo, legal.maxTo));
		}
		return passive(legal);
	}
}

/** Checks when it can and calls otherwise. It never folds or raises. */
export class CallingStationPolicy implements Policy {
	readonly name = 'calling_station';

	act(view: SeatView): Action {
		return passive(legalOf(view));
	}
}

/** An evaluation probe: on every street it opens with the minimum bet or raise, then checks or calls. */
export class MinBetPolicy implements Policy {
	readonly name = 'min_bettor';

	act(view: SeatView): Action {
		const legal = legalOf(view);
		const opened = streetActions(view).some((a) => isAggressive(a.kind));
		if (!opened && legal.raiseKind !== null) return Action.of(legal.raiseKind, legal.minTo);
		return passive(legal);
	}
}

/** An evaluation probe: it goes all-in whenever it may bet or raise, and otherwise checks or calls (P6A.2). */
export class ShovePolicy implements Policy {
	readonly name = 'shover';

	act(view: SeatView): Action {
		const legal = legalOf(view);
		if (legal.raiseKind !== null) return Action.of(legal.raiseKind, legal.maxTo);
		return passive(legal);
	}
}

// Hand strength

const rankOf = (card: number) => card >> 2;
const suitOf = (card: number) => card & 3;
const clamp = (value: number, lo: number, hi: number) =>
	value < lo ? lo : value > hi ? hi : value;

/** Bill Chen's pre-flop score, from -1 (7-2 offsuit) to 20 (aces). */
export function chenScore(hole: HoleCards): number {
	const [high, low] = [rankOf(hole[0]), rankOf(hole[1])].sort((a, b) => b - a);
	let value = ({ 12: 10, 11: 8, 10: 7, 9: 6 } as Record<number, number>)[high] ?? (high + 2) / 2;
	if (high === low) return Math.max(5, Math.ceil(value * 2));
	if (suitOf(hole[0]) === suitOf(hole[1])) value += 2;
	const gap = high - low - 1;
	value -= gap < 4 ? [0, 1, 2, 4][gap] : 5;
	if (gap <= 1 && high < 10) value += 1;
	return Math.ceil(value);
}

const strengthCache = new Map<string, number>();
const STRENGTH_CACHE = 4096;

/** Share of possible opponent hands that this hand beats now, ties counting half. */
export function handStrength(hole: HoleCards, board: readonly number[]): number {
	const h = [...hole].sort((a, b) => a - b);
	const b = [...board].sort((x, y) => x - y);
	const key = `${h.join(',')}|${b.join(',')}`;
	const cached = strengthCache.get(key);
	if (cached !== undefined) return cached;
	const mine = evaluate([...h, ...b]);
	const seen = new Set([...h, ...b]);
	const rest: number[] = [];
	for (let c = 0; c < 52; c++) if (!seen.has(c)) rest.push(c);
	let wins = 0;
	let ties = 0;
	let total = 0;
	const cards = [0, 0, ...b];
	for (let i = 0; i < rest.length; i++) {
		cards[0] = rest[i];
		for (let j = i + 1; j < rest.length; j++) {
			cards[1] = rest[j];
			const theirs = evaluate(cards);
			total++;
			if (mine < theirs) wins++;
			else if (mine === theirs) ties++;
		}
	}
	const value = (wins + ties / 2) / total;
	if (strengthCache.size >= STRENGTH_CACHE) strengthCache.clear();
	strengthCache.set(key, value);
	return value;
}

const unbeatableCache = new Map<string, boolean>();

/** Whether no two cards an opponent could hold beat this hand on this board. */
export function unbeatable(hole: HoleCards, board: readonly number[]): boolean {
	const h = [...hole].sort((a, b) => a - b);
	const b = [...board].sort((x, y) => x - y);
	const key = `${h.join(',')}|${b.join(',')}`;
	const cached = unbeatableCache.get(key);
	if (cached !== undefined) return cached;
	const mine = evaluate([...h, ...b]);
	const seen = new Set([...h, ...b]);
	const rest: number[] = [];
	for (let c = 0; c < 52; c++) if (!seen.has(c)) rest.push(c);
	const cards = [0, 0, ...b];
	let value = true;
	outer: for (let i = 0; i < rest.length; i++) {
		cards[0] = rest[i];
		for (let j = i + 1; j < rest.length; j++) {
			cards[1] = rest[j];
			if (evaluate(cards) < mine) {
				value = false;
				break outer;
			}
		}
	}
	if (unbeatableCache.size >= STRENGTH_CACHE) unbeatableCache.clear();
	unbeatableCache.set(key, value);
	return value;
}

/**
 * Legacy frozen Chen-score tight-aggressive bot (`heuristic_v1`, P10.2).
 * Preserved byte for byte for historical reproducibility (`9max-o1` fallback
 * and historical contract recordings).
 */
export class HeuristicV1Policy implements Policy {
	readonly name = 'heuristic_v1';

	act(view: SeatView): Action {
		const legal = legalOf(view);
		const hole = view.holeCards;
		if (hole === null) throw new Error('the seat to act has no cards');
		if (view.street === PREFLOP) return this.preflop(view, legal, chenScore(hole));
		const strength = handStrength(hole, view.board) ** Math.max(1, opponents(view).length);
		const action = this.postflop(view, legal, strength);
		if (action.kind === 'fold' && view.street === RIVER && unbeatable(hole, view.board)) {
			return Action.call(); // nothing can beat it, though a tie may split the pot (P6A.2)
		}
		return action;
	}

	private static raiseTo(legal: LegalActions, target: number): Action {
		if (legal.raiseKind === null) throw new Error('no raise is legal');
		return Action.of(legal.raiseKind, Math.min(Math.max(legal.minTo, target), legal.maxTo));
	}

	private preflop(view: SeatView, legal: LegalActions, score: number): Action {
		const big = view.config.bigBlind;
		const street = streetActions(view);
		const raises = street.filter((a) => isAggressive(a.kind)).length;
		const canRaise = legal.raiseKind !== null;
		const fallback = () => (legal.canCheck ? passive(legal) : Action.fold());
		if (raises === 0) {
			const limpers = street.filter((a) => a.kind === 'call').length;
			const order = view.seatOrder;
			const at = order.indexOf(view.seat);
			const behind = at >= 0 ? order.length - 1 - at : 0;
			let need: number;
			if (view.seat === view.bigBlindSeat) need = 9;
			else if (behind <= 2 || view.seat === view.smallBlindSeat) need = 8;
			else if (behind <= 4) need = 9;
			else need = 10;
			if (score >= need) {
				return canRaise
					? HeuristicV1Policy.raiseTo(legal, Math.trunc(2.5 * big) + limpers * big)
					: passive(legal);
			}
			return fallback();
		}
		const callShare = legal.call / Math.max(1, stackOf(view));
		if (raises === 1) {
			if (score >= 12) {
				return canRaise ? HeuristicV1Policy.raiseTo(legal, 3 * view.currentBet) : passive(legal);
			}
			if (score >= 10 && callShare <= 0.15) return Action.call();
		} else {
			if (score >= 14)
				return canRaise ? HeuristicV1Policy.raiseTo(legal, legal.maxTo) : passive(legal);
			if (score >= 12 && callShare <= 0.3) return Action.call();
		}
		return fallback();
	}

	private postflop(view: SeatView, legal: LegalActions, strength: number): Action {
		const pot = view.pot;
		const canRaise = legal.raiseKind !== null;
		if (legal.canCheck) {
			if (strength >= 0.6 && canRaise) {
				return HeuristicV1Policy.raiseTo(legal, strength < 0.85 ? Math.floor((2 * pot) / 3) : pot);
			}
			return Action.check();
		}
		const odds = legal.call / (pot + legal.call);
		if (strength >= 0.9 && canRaise) {
			return HeuristicV1Policy.raiseTo(legal, view.currentBet + pot + legal.call);
		}
		if (strength >= odds + 0.15) return Action.call();
		return Action.fold();
	}
}

// ---------------------------------------------------------------------------
// Coherent recreational & intermediate cash-game primitives (P10.2)
// Mirrors `crates/rivermind-core/src/simple.rs` line for line.
// ---------------------------------------------------------------------------

/** Calibrated preflop equity `[0.31, 0.855]` of `hole` vs a random opponent hand. */
export function preflopEquityVsRandom(hole: HoleCards): number {
	const r0 = rankOf(hole[0]);
	const r1 = rankOf(hole[1]);
	const hi = r0 >= r1 ? r0 : r1;
	const lo = r0 >= r1 ? r1 : r0;
	const suited = suitOf(hole[0]) === suitOf(hole[1]);
	if (Math.abs(hi - lo) < 0.5) {
		return clamp(0.503 + 0.029 * hi, 0.5, 0.855);
	}
	const gap = hi - lo;
	const suitBonus = suited ? 0.032 : 0.0;
	const connBonus = gap <= 1.0 ? 0.022 : gap <= 2.0 ? 0.012 : gap <= 3.0 ? 0.005 : 0.0;
	return clamp(0.315 + 0.0195 * hi + 0.0095 * lo + suitBonus + connBonus, 0.31, 0.68);
}

/** Draw potential bonus on flop or turn (0 on preflop/river). Mirrors `simple.rs`. */
export function postflopDrawBonus(hole: HoleCards, board: readonly number[]): number {
	if (board.length !== 3 && board.length !== 4) return 0.0;
	const isFlop = board.length === 3;
	let bonus = 0.0;

	const suitTotal = [0, 0, 0, 0];
	const suitHole = [0, 0, 0, 0];
	const holeHasAce = [false, false, false, false];
	for (const c of hole) {
		const s = suitOf(c);
		suitTotal[s] += 1;
		suitHole[s] += 1;
		if (rankOf(c) === 12) holeHasAce[s] = true;
	}
	for (const c of board) suitTotal[suitOf(c)] += 1;
	for (let s = 0; s < 4; s++) {
		if (suitTotal[s] === 4 && suitHole[s] >= 1) {
			const b = holeHasAce[s] ? (isFlop ? 0.17 : 0.095) : isFlop ? 0.145 : 0.08;
			if (b > bonus) bonus = b;
		}
	}

	const present = new Array<boolean>(14).fill(false);
	const holeRankMask = new Array<boolean>(14).fill(false);
	for (const c of hole) {
		const r = rankOf(c);
		present[r + 1] = true;
		holeRankMask[r + 1] = true;
		if (r === 12) {
			present[0] = true;
			holeRankMask[0] = true;
		}
	}
	for (const c of board) {
		const r = rankOf(c);
		present[r + 1] = true;
		if (r === 12) present[0] = true;
	}
	let alreadyStraight = false;
	for (let start = 0; start <= 9; start++) {
		let all = true;
		for (let i = start; i < start + 5; i++) {
			if (!present[i]) {
				all = false;
				break;
			}
		}
		if (all) {
			alreadyStraight = true;
			break;
		}
	}
	if (!alreadyStraight) {
		const completing = new Array<boolean>(13).fill(false);
		for (let start = 0; start <= 9; start++) {
			let count = 0;
			let missing = 0;
			let usesHole = false;
			for (let idx = start; idx < start + 5; idx++) {
				if (present[idx]) {
					count += 1;
					if (holeRankMask[idx]) usesHole = true;
				} else {
					missing = idx;
				}
			}
			if (count === 4 && usesHole) {
				completing[missing === 0 ? 12 : missing - 1] = true;
			}
		}
		let outsRanks = 0;
		for (let i = 0; i < 13; i++) if (completing[i]) outsRanks += 1;
		if (outsRanks >= 2) bonus += isFlop ? 0.12 : 0.06;
		else if (outsRanks === 1) bonus += isFlop ? 0.05 : 0.025;
	}

	let maxBoard = 0;
	for (const c of board) {
		const r = rankOf(c);
		if (r > maxBoard) maxBoard = r;
	}
	if (rankOf(hole[0]) > maxBoard && rankOf(hole[1]) > maxBoard) {
		bonus += isFlop ? 0.04 : 0.02;
	}

	const cap = isFlop ? 0.25 : 0.13;
	return bonus > cap ? cap : bonus;
}

/** Board scare / wetness score in `[0.0, 1.0]`. Mirrors `simple.rs`. */
export function boardScareFactor(board: readonly number[]): number {
	if (board.length < 3) return 0.0;
	const suitCounts = [0, 0, 0, 0];
	const rankCounts = new Array<number>(13).fill(0);
	const present = new Array<boolean>(14).fill(false);
	let highBroadway = false;
	for (const c of board) {
		const s = suitOf(c);
		const r = rankOf(c);
		suitCounts[s] += 1;
		rankCounts[r] += 1;
		present[r + 1] = true;
		if (r === 12) present[0] = true;
		if (r >= 11) highBroadway = true;
	}
	let scare = 0.0;
	const maxSuit = Math.max(...suitCounts);
	if (maxSuit >= 4) scare += 0.45;
	else if (maxSuit === 3) scare += 0.3;
	if (rankCounts.some((c) => c >= 2)) scare += 0.25;
	let maxWindow = 0;
	for (let start = 0; start <= 9; start++) {
		let cnt = 0;
		for (let i = start; i < start + 5; i++) if (present[i]) cnt += 1;
		if (cnt > maxWindow) maxWindow = cnt;
	}
	if (maxWindow >= 4) scare += 0.3;
	else if (maxWindow === 3) scare += 0.18;
	if (highBroadway) scare += 0.15;
	return scare > 1.0 ? 1.0 : scare;
}

/** Round a chip target to clean cash-game increments using exact integer math. */
export function roundCleanChips(target: number, view: SeatView, legal: LegalActions): number {
	const bb = Math.max(1, view.config.bigBlind);
	const sb = Math.max(1, view.config.smallBlind);
	const step =
		bb >= 100
			? Math.max(1, Math.trunc(bb / 4))
			: bb >= 10
				? Math.max(1, Math.trunc(bb / 2))
				: Math.max(1, sb);
	const clampedIn = target < 0 ? 0 : Math.trunc(target);
	const rounded = Math.trunc((clampedIn + Math.trunc(step / 2)) / step) * step;
	return clamp(rounded, legal.minTo, legal.maxTo);
}

/** Clean non-all-in raise helper with stack-commitment snap to all-in. */
export function cleanRaiseTo(
	view: SeatView,
	legal: LegalActions,
	target: number,
	commitFrac: number
): Action {
	if (legal.raiseKind === null) throw new Error('no raise is legal');
	const rounded = roundCleanChips(target, view, legal);
	const myBet = view.streetBets[view.seat];
	const myStack = Math.max(1, stackOf(view));
	const added = Math.max(0, rounded - myBet);
	if (added >= commitFrac * myStack) {
		return Action.of(legal.raiseKind, legal.maxTo);
	}
	return Action.of(legal.raiseKind, rounded);
}

/** Number of preflop calls before the first preflop bet/raise. */
export function countPreflopLimpers(view: SeatView): number {
	let limpers = 0;
	for (const a of view.actions) {
		if (a.street !== PREFLOP) break;
		if (isAggressive(a.kind)) break;
		if (a.kind === 'call') limpers += 1;
	}
	return limpers;
}

/** Number of preflop cold-callers after the most recent preflop raise. */
export function countColdCallers(view: SeatView): number {
	let lastRaise = -1;
	for (let i = 0; i < view.actions.length; i++) {
		const a = view.actions[i];
		if (a.street === PREFLOP && isAggressive(a.kind)) lastRaise = i;
	}
	if (lastRaise < 0) return 0;
	let count = 0;
	for (let i = lastRaise + 1; i < view.actions.length; i++) {
		const a = view.actions[i];
		if (a.street === PREFLOP && a.kind === 'call') count += 1;
	}
	return count;
}

/** Whether `view.seat` acts last postflop among non-folded players. */
export function isInPosition(view: SeatView): boolean {
	for (let i = view.seatOrder.length - 1; i >= 0; i--) {
		const s = view.seatOrder[i];
		if (!view.folded[s]) return s === view.seat;
	}
	return false;
}

/** Number of players still left to act behind `view.seat` preflop. */
export function seatsBehindPreflop(view: SeatView): number {
	const n = view.seatOrder.length;
	if (n === 2) return view.seat === view.button ? 1 : 0;
	const idx = view.seatOrder.indexOf(view.seat);
	if (idx === 1) return 0;
	if (idx === 0) return 1;
	return n - 1 - Math.max(0, idx) + 2;
}

/** Whether `hole` + `board` is a full house or better. */
export function isFullHouseOrBetter(hole: HoleCards, board: readonly number[]): boolean {
	if (board.length < 3) return false;
	return evaluate([...hole, ...board]) <= MAX_FULL_HOUSE;
}

/** Whether `view` is facing a large preflop shove / all-in. */
export function facingPreflopShove(view: SeatView, legal: LegalActions): boolean {
	if (view.street !== PREFLOP || legal.canCheck) return false;
	const bb = Math.max(1, view.config.bigBlind);
	const callBb = legal.call / bb;
	const myStack = Math.max(1, stackOf(view));
	let lastAllIn = false;
	for (let i = view.actions.length - 1; i >= 0; i--) {
		const a = view.actions[i];
		if (a.street === PREFLOP && isAggressive(a.kind)) {
			lastAllIn = a.allIn && a.to >= 12.0 * bb;
			break;
		}
	}
	return callBb >= 15.0 || legal.call >= 0.45 * myStack || lastAllIn;
}

/** Stack-aware preflop equity-vs-random threshold for calling a preflop shove. */
export function shoveCallThreshold(
	view: SeatView,
	legal: LegalActions,
	raises: number,
	tighterShift: number
): number {
	const bb = Math.max(1, view.config.bigBlind);
	const myBet = view.streetBets[view.seat];
	const totalRiskBb = (legal.call + myBet) / bb;
	const multiway = view.seatOrder.length > 2;
	let need: number;
	if (totalRiskBb <= 25.0) need = multiway ? 0.575 : 0.555;
	else if (totalRiskBb <= 55.0) need = multiway ? 0.615 : 0.595;
	else if (totalRiskBb <= 125.0) need = multiway ? 0.65 : 0.635;
	else need = multiway ? 0.675 : 0.662;

	if (multiway) {
		const behindActive = Math.min(2, seatsBehindPreflop(view));
		need += 0.01 * behindActive;
	}
	if (raises === 2 && myBet > view.config.bigBlind) need -= 0.012;
	else if (raises >= 3) need += 0.015;
	return clamp(need + tighterShift, 0.5, 0.78);
}

/**
 * Coherent, stochastic, stack-aware, position- and draw-aware recreational
 * opponent: the rebuilt **RiverMind Easy** (`P10.2`), matching Rust's
 * `simple::Heuristic` draw for draw.
 */
export class HeuristicPolicy implements Policy {
	readonly name = 'heuristic';

	act(view: SeatView, rng: BotRandom = new PythonRandom(0)): Action {
		const legal = legalOf(view);
		const hole = view.holeCards;
		if (hole === null) throw new Error('the seat to act has no cards');
		if (view.street === PREFLOP) return this.preflop(view, legal, hole, rng);
		const hs = handStrength(hole, view.board);
		const action = this.postflop(view, legal, hole, hs, rng);
		if (
			action.kind === 'fold' &&
			(isFullHouseOrBetter(hole, view.board) ||
				(view.street === RIVER && unbeatable(hole, view.board)))
		) {
			return Action.call();
		}
		return action;
	}

	private preflop(view: SeatView, legal: LegalActions, hole: HoleCards, rng: BotRandom): Action {
		const bb = Math.max(1, view.config.bigBlind);
		const myBet = view.streetBets[view.seat];
		const myStack = stackOf(view);
		const effStackBb = (myStack + myBet) / bb;
		const canRaise = legal.raiseKind !== null;
		const foldOrCheck = () => (legal.canCheck ? passive(legal) : Action.fold());

		const eq = preflopEquityVsRandom(hole);
		const score = chenScore(hole);
		const suited = suitOf(hole[0]) === suitOf(hole[1]);
		const paired = rankOf(hole[0]) === rankOf(hole[1]);
		const raises = streetActions(view).filter((a) => isAggressive(a.kind)).length;
		const nDealt = view.seatOrder.length;
		const behind = seatsBehindPreflop(view);
		const inPos = isInPosition(view);

		const u1 = rng.random();
		const u2 = rng.random();

		if (raises === 0) {
			const limpers = countPreflopLimpers(view);
			if (effStackBb <= 12.0 && canRaise) {
				const jamNeed = nDealt === 2 ? 0.53 : behind <= 2 ? 0.56 : 0.6;
				if (eq >= jamNeed) return Action.of(legal.raiseKind!, legal.maxTo);
				return foldOrCheck();
			}

			let openEq: number;
			let limpEq: number;
			let limpProb: number;
			if (nDealt === 2) {
				if (view.seat === view.button) {
					openEq = 0.505;
					limpEq = 0.39;
					limpProb = 0.34;
				} else {
					openEq = 0.585;
					limpEq = 0.0;
					limpProb = 0.0;
				}
			} else if (view.seat === view.bigBlindSeat) {
				openEq = 0.62;
				limpEq = 0.0;
				limpProb = 0.0;
			} else if (view.seat === view.smallBlindSeat) {
				openEq = 0.565;
				limpEq = 0.43;
				limpProb = 0.48;
			} else if (behind <= 2) {
				openEq = 0.55;
				limpEq = 0.44;
				limpProb = 0.36;
			} else if (behind <= 4) {
				openEq = 0.585;
				limpEq = 0.485;
				limpProb = 0.3;
			} else {
				openEq = 0.615;
				limpEq = 0.52;
				limpProb = 0.25;
			}

			const playabilityBonus = (suited ? 0.018 : 0.0) + (paired ? 0.025 : 0.0);
			const effOpen = eq + playabilityBonus * 0.5;
			if (effOpen >= openEq && canRaise) {
				const speculative =
					(paired && rankOf(hole[0]) <= 5) || (suited && eq < openEq + 0.05 && score >= 4);
				if (!legal.canCheck && speculative && u1 < limpProb && effStackBb >= 25.0) {
					return Action.call();
				}
				let baseMult: number;
				if (nDealt === 2 || behind <= 2) {
					baseMult = u2 < 0.6 ? 2.5 : 3.0;
				} else if (behind <= 4) {
					baseMult = u2 < 0.25 ? 2.5 : u2 < 0.8 ? 3.0 : 3.5;
				} else {
					baseMult = u2 < 0.45 ? 3.0 : u2 < 0.8 ? 3.5 : 4.0;
				}
				const target = Math.trunc((baseMult + limpers) * bb);
				const safeTarget =
					effStackBb > 18.0 && target >= legal.maxTo
						? Math.max(legal.minTo, legal.maxTo - bb)
						: target;
				return cleanRaiseTo(view, legal, safeTarget, 0.8);
			}

			if (!legal.canCheck && eq + playabilityBonus >= limpEq && legal.call <= bb) {
				const limperBoost = limpers > 0 ? 0.2 : 0.0;
				if (u1 < Math.min(0.7, limpProb + limperBoost)) return Action.call();
			}
			return foldOrCheck();
		}

		if (facingPreflopShove(view, legal)) {
			const need = shoveCallThreshold(view, legal, raises, 0.015);
			return eq >= need ? passive(legal) : foldOrCheck();
		}

		const callBb = legal.call / bb;
		const cold = countColdCallers(view);

		if (raises === 1) {
			const val3b = nDealt === 2 ? 0.645 : 0.705;
			const bluff3b = suited && score >= 6 && eq >= 0.5 && u1 < (nDealt === 2 ? 0.14 : 0.06);
			const should3b = (eq >= val3b && u1 < 0.82) || bluff3b;
			if (should3b && canRaise && callBb <= 12.0) {
				const mult = inPos ? (u2 < 0.55 ? 3.0 : 3.25) : u2 < 0.5 ? 3.6 : 4.0;
				const target = Math.trunc(view.currentBet * (mult + cold));
				return cleanRaiseTo(view, legal, target, 0.75);
			}

			let callNeed: number;
			if (nDealt === 2) callNeed = 0.48;
			else if (nDealt <= 6) callNeed = inPos || view.seat === view.bigBlindSeat ? 0.56 : 0.595;
			else callNeed = inPos || view.seat === view.bigBlindSeat ? 0.58 : 0.61;
			if (suited) callNeed -= 0.022;
			if (paired) callNeed -= 0.035;
			callNeed += 0.02 * Math.min(3, cold);
			if (callBb > 4.0) callNeed += (callBb - 4.0) * 0.018;
			if (eq >= callNeed && callBb <= 13.0) return Action.call();
			return foldOrCheck();
		}

		if (raises === 2) {
			const should4b = eq >= 0.77 || (eq >= 0.69 && u1 < 0.35);
			if (should4b && canRaise) {
				const mult = u2 < 0.55 ? 2.35 : 2.6;
				const target = Math.trunc(view.currentBet * mult);
				const commit = effStackBb <= 42.0 ? 0.45 : 0.72;
				return cleanRaiseTo(view, legal, target, commit);
			}
			let callNeed = nDealt === 2 ? 0.555 : 0.59;
			if (paired) callNeed -= 0.03;
			if (suited) callNeed -= 0.018;
			if (callBb > 10.0) callNeed += (callBb - 10.0) * 0.015;
			if (eq >= callNeed && callBb <= 17.0) return Action.call();
			return foldOrCheck();
		}

		if (eq >= 0.79) {
			return canRaise ? Action.of(legal.raiseKind!, legal.maxTo) : passive(legal);
		}
		if (eq >= 0.675 && callBb <= 24.0) return Action.call();
		return foldOrCheck();
	}

	private postflop(
		view: SeatView,
		legal: LegalActions,
		hole: HoleCards,
		hs: number,
		rng: BotRandom
	): Action {
		const pot = Math.max(1, view.pot);
		const opps = Math.max(1, opponents(view).length);
		const canRaise = legal.raiseKind !== null;
		const u1 = rng.random();
		const u2 = rng.random();
		const u3 = rng.random();

		const perceptionNoise = (u3 - 0.5) * 0.22;
		const effHs = clamp(hs ** (1.0 + 0.72 * (opps - 1)) + perceptionNoise, 0.0, 1.0);
		const callHs = clamp(hs ** (1.0 + 0.25 * (opps - 1)) + perceptionNoise * 0.75, 0.0, 1.0);
		const draw = postflopDrawBonus(hole, view.board);
		const scare = boardScareFactor(view.board);
		const effEq = Math.min(0.99, callHs + draw * 1.15);
		const streetRaises = streetActions(view).filter((a) => isAggressive(a.kind)).length;

		if (legal.canCheck) {
			if (effHs >= 0.84 && canRaise) {
				if (effHs >= 0.94 && u1 < 0.14) return Action.check();
				const frac = effHs >= 0.91 ? (u2 < 0.45 ? 0.8 : 1.05) : u2 < 0.55 ? 0.55 : 0.75;
				return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
			}
			if (effHs >= 0.68 && canRaise && u1 < 0.28) {
				const frac = u2 < 0.65 ? 0.4 : 0.58;
				return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
			}
			if (draw >= 0.08 && canRaise && u1 < 0.4) {
				const frac = u2 < 0.5 ? 0.5 : 0.7;
				return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
			}
			if (effHs < 0.34 && scare >= 0.25 && canRaise) {
				const bluffProb = view.street === RIVER ? 0.26 : 0.18;
				if (u1 < bluffProb) {
					const frac = u2 < 0.5 ? 0.6 : 0.8;
					return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
				}
			}
			return Action.check();
		}

		const odds = legal.call / (pot + legal.call);
		const calledPot = pot + legal.call;

		if (effHs >= 0.92 && canRaise && streetRaises <= 2) {
			const raiseProb = streetRaises === 1 ? 0.42 : 0.22;
			if (u1 < raiseProb) {
				const multTarget = Math.trunc(view.currentBet * (u2 < 0.55 ? 2.5 : 3.0));
				const potTarget = view.currentBet + Math.trunc(calledPot * 0.75);
				return cleanRaiseTo(view, legal, Math.max(multTarget, potTarget), 0.76);
			}
			return Action.call();
		}

		if (draw >= 0.13 && canRaise && streetRaises === 1 && u1 < 0.14) {
			return cleanRaiseTo(view, legal, Math.trunc(view.currentBet * 2.5), 0.76);
		}

		const overbet = legal.call > 1.35 * pot;
		const margin = overbet
			? -0.04
			: view.street === FLOP
				? -0.14
				: view.street === TURN
					? -0.11
					: -0.08;
		if (effEq >= odds + margin) return Action.call();
		return Action.fold();
	}
}

/** The bots a table can seat, by the names the protocol uses. */
export function defaultBots(): Record<string, Policy> {
	return {
		random: new RandomPolicy(),
		calling_station: new CallingStationPolicy(),
		heuristic: new HeuristicPolicy()
	};
}
