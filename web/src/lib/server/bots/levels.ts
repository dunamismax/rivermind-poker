// Difficulty levels (P5.7, rebuilt coherent Medium at P10.2):
//
// `CoherentMediumPolicy` replaces the legacy 50/50 per-hand Hard/Easy
// coin-flip (`MixedPolicy`) with a single coherent intermediate cash-game
// regular built on the format's champion blueprint (`v1` or `v2`, 2–9 seats).
// Mirrors `crates/rivermind-core/src/levels.rs` line for line and is held
// seed-for-seed by `scripts/bots-parity.ts`.

import {
	Action,
	FLOP,
	PREFLOP,
	RIVER,
	TURN,
	type ActionKind,
	type ActionRecord,
	type HoleCards,
	type LegalActions
} from '../engine/state.ts';
import { opponents, stackOf, streetActions, type SeatView } from '../engine/view.ts';
import { sameRecord, type Stats } from './blueprint.ts';
import {
	boardScareFactor,
	chenScore,
	cleanRaiseTo,
	countColdCallers,
	countPreflopLimpers,
	facingPreflopShove,
	handStrength,
	HeuristicPolicy,
	isFullHouseOrBetter,
	isInPosition,
	legalOf,
	passive,
	postflopDrawBonus,
	preflopEquityVsRandom,
	seatsBehindPreflop,
	shoveCallThreshold,
	unbeatable,
	type BotRandom,
	type Policy
} from './policies.ts';

export const MEDIUM = 'medium';
/** Legacy share constant preserved for historical registry compatibility. */
export const MEDIUM_SHARE = 0.5;
/** Per-decision blueprint anchor weight for `CoherentMediumPolicy` (P10.2). */
export const MEDIUM_BP_WEIGHT = 0.44;
/** Hands remembered at once; a table has one in progress per seat. */
export const MEMORY = 64;

const isAggressive = (kind: ActionKind) => kind === 'bet' || kind === 'raise';
const rankOf = (card: number) => card >> 2;
const suitOf = (card: number) => card & 3;
const clamp = (value: number, lo: number, hi: number) =>
	value < lo ? lo : value > hi ? hi : value;

interface Choice {
	strong: boolean;
	seen: readonly ActionRecord[];
}

/** A policy with statistics and a memory of hands, such as `BlueprintPolicy`. */
export interface Remembering extends Policy {
	readonly stats?: Stats;
	lastProbabilities?: number[] | null;
	newHand?(): void;
}

function sanitizeBlueprintAction(
	view: SeatView,
	legal: LegalActions,
	action: Action,
	u2: number
): [Action, boolean] {
	if (legal.raiseKind === null) return [action, false];
	if (!isAggressive(action.kind) || action.amount === null) return [action, false];

	const bb = Math.max(1, view.config.bigBlind);
	const myBet = view.streetBets[view.seat];
	const effStackBb = (stackOf(view) + myBet) / bb;
	const isAllIn = action.amount >= legal.maxTo;

	if (view.street === PREFLOP) {
		const raises = streetActions(view).filter((a) => isAggressive(a.kind)).length;
		if (raises === 0) {
			const limpers = countPreflopLimpers(view);
			const behind = seatsBehindPreflop(view);
			if (isAllIn && effStackBb > 18.0) {
				const baseMult = behind <= 2 ? (u2 < 0.6 ? 2.5 : 3.0) : u2 < 0.55 ? 3.0 : 3.5;
				const target = Math.trunc((baseMult + limpers) * bb);
				const safe = target >= legal.maxTo ? Math.max(legal.minTo, legal.maxTo - bb) : target;
				return [cleanRaiseTo(view, legal, safe, 0.8), true];
			}
			if (limpers > 0) {
				const minIso = Math.trunc((2.5 + limpers) * bb);
				if (action.amount < minIso && action.amount < legal.maxTo) {
					const target = Math.trunc((2.75 + limpers) * bb);
					const safe =
						effStackBb > 18.0 && target >= legal.maxTo
							? Math.max(legal.minTo, legal.maxTo - bb)
							: target;
					return [cleanRaiseTo(view, legal, safe, 0.8), true];
				}
			}
			return [action, false];
		}
		if (raises === 1) {
			const inPos = isInPosition(view);
			const cold = countColdCallers(view);
			if (isAllIn && effStackBb > 32.0) {
				const mult = inPos ? (u2 < 0.55 ? 3.0 : 3.25) : u2 < 0.5 ? 3.6 : 4.0;
				const target = Math.trunc(view.currentBet * (mult + cold));
				return [cleanRaiseTo(view, legal, target, 0.75), true];
			}
			if (!inPos && !isAllIn) {
				const wantMin = Math.trunc(view.currentBet * (3.4 + cold));
				if (action.amount < wantMin) {
					const mult = u2 < 0.5 ? 3.6 : 4.0;
					const target = Math.trunc(view.currentBet * (mult + cold));
					return [cleanRaiseTo(view, legal, target, 0.75), true];
				}
			}
			return [action, false];
		}
		if (raises === 2 && isAllIn && effStackBb >= 45.0) {
			const mult = u2 < 0.55 ? 2.35 : 2.55;
			const target = Math.trunc(view.currentBet * mult);
			return [cleanRaiseTo(view, legal, target, 0.72), true];
		}
		return [action, false];
	}

	const calledPot = view.pot + legal.call;
	if (
		!legal.canCheck &&
		isAllIn &&
		effStackBb >= 30.0 &&
		legal.maxTo > view.currentBet + 2 * calledPot
	) {
		const multTarget = Math.trunc(view.currentBet * (u2 < 0.55 ? 2.5 : 2.9));
		const potTarget = view.currentBet + Math.trunc(calledPot * 0.75);
		const target = Math.max(multTarget, potTarget);
		if (target < legal.maxTo) {
			return [cleanRaiseTo(view, legal, target, 0.78), true];
		}
	}
	return [action, false];
}

function regularPreflop(
	view: SeatView,
	legal: LegalActions,
	hole: HoleCards,
	u1: number,
	u2: number
): Action {
	const bb = Math.max(1, view.config.bigBlind);
	const myBet = view.streetBets[view.seat];
	const effStackBb = (stackOf(view) + myBet) / bb;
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

	if (raises === 0) {
		const limpers = countPreflopLimpers(view);
		if (effStackBb <= 12.0 && canRaise) {
			const jamNeed = nDealt === 2 ? 0.515 : behind <= 2 ? 0.555 : 0.595;
			if (eq >= jamNeed) return Action.of(legal.raiseKind!, legal.maxTo);
			return foldOrCheck();
		}
		let openEq: number;
		if (nDealt === 2) openEq = view.seat === view.button ? 0.465 : 0.56;
		else if (view.seat === view.bigBlindSeat) openEq = 0.595;
		else if (view.seat === view.smallBlindSeat) openEq = 0.53;
		else if (behind <= 2) openEq = 0.52;
		else if (behind <= 4) openEq = 0.56;
		else openEq = 0.59;

		const bonus = (suited ? 0.022 : 0.0) + (paired ? 0.025 : 0.0);
		if (eq + bonus * 0.5 >= openEq && canRaise) {
			let baseMult: number;
			if (nDealt === 2 || behind <= 2) baseMult = u2 < 0.7 ? 2.5 : 3.0;
			else if (behind <= 4) baseMult = u2 < 0.45 ? 2.5 : 3.0;
			else baseMult = u2 < 0.65 ? 3.0 : 3.5;
			const target = Math.trunc((baseMult + limpers) * bb);
			const safeTarget =
				effStackBb > 18.0 && target >= legal.maxTo
					? Math.max(legal.minTo, legal.maxTo - bb)
					: target;
			return cleanRaiseTo(view, legal, safeTarget, 0.8);
		}
		if (!legal.canCheck && legal.call <= bb && (paired || (suited && score >= 5))) {
			if (view.seat === view.smallBlindSeat && u1 < 0.4) return Action.call();
			if (limpers > 0 && u1 < 0.25) return Action.call();
		}
		return foldOrCheck();
	}

	const callBb = legal.call / bb;
	const cold = countColdCallers(view);

	if (raises === 1) {
		const val3b = nDealt === 2 ? 0.65 : 0.685;
		const bluff3b = suited && score >= 6 && eq >= 0.51 && u1 < (nDealt === 2 ? 0.14 : 0.08);
		if (((eq >= val3b && u1 < 0.88) || bluff3b) && canRaise && callBb <= 12.0) {
			const mult = inPos ? (u2 < 0.6 ? 3.0 : 3.25) : u2 < 0.55 ? 3.6 : 4.0;
			const target = Math.trunc(view.currentBet * (mult + cold));
			return cleanRaiseTo(view, legal, target, 0.75);
		}
		let callNeed: number;
		if (nDealt === 2) callNeed = 0.495;
		else if (nDealt <= 6) callNeed = inPos || view.seat === view.bigBlindSeat ? 0.56 : 0.595;
		else callNeed = inPos || view.seat === view.bigBlindSeat ? 0.585 : 0.615;
		if (suited) callNeed -= 0.018;
		if (paired) callNeed -= 0.032;
		callNeed += 0.025 * Math.min(3, cold);
		if (callBb > 4.0) callNeed += (callBb - 4.0) * 0.022;
		if (eq >= callNeed && callBb <= 13.0) return Action.call();
		return foldOrCheck();
	}

	if (raises === 2) {
		const should4b =
			eq >= 0.745 || (eq >= 0.665 && u1 < 0.45) || (suited && rankOf(hole[0]) === 12 && u1 < 0.1);
		if (should4b && canRaise) {
			const mult = u2 < 0.55 ? 2.3 : 2.55;
			const target = Math.trunc(view.currentBet * mult);
			const commit = effStackBb <= 42.0 ? 0.45 : 0.72;
			return cleanRaiseTo(view, legal, target, commit);
		}
		let callNeed = nDealt === 2 ? 0.555 : 0.59;
		if (paired) callNeed -= 0.03;
		if (suited) callNeed -= 0.02;
		if (callBb > 10.0) callNeed += (callBb - 10.0) * 0.018;
		if (eq >= callNeed && callBb <= 17.0) return Action.call();
		return foldOrCheck();
	}

	if (eq >= 0.785) {
		return canRaise ? Action.of(legal.raiseKind!, legal.maxTo) : passive(legal);
	}
	if (eq >= 0.68 && callBb <= 24.0) return Action.call();
	return foldOrCheck();
}

function regularPostflop(
	view: SeatView,
	legal: LegalActions,
	hole: HoleCards,
	hs: number,
	u1: number,
	u2: number
): Action {
	const pot = Math.max(1, view.pot);
	const opps = Math.max(1, opponents(view).length);
	const canRaise = legal.raiseKind !== null;
	const noise = (u2 - 0.5) * 0.12;
	const effHs = clamp(hs ** (1.0 + 0.55 * (opps - 1)) + noise, 0.0, 1.0);
	const draw = postflopDrawBonus(hole, view.board);
	const scare = boardScareFactor(view.board);
	const effEq = Math.min(0.99, effHs + draw);
	const streetRaises = streetActions(view).filter((a) => isAggressive(a.kind)).length;

	if (legal.canCheck) {
		if (effHs >= 0.73 && canRaise) {
			if (effHs >= 0.92 && u1 < 0.14) return Action.check();
			const frac = effHs >= 0.86 ? (u2 < 0.45 ? 0.7 : 0.92) : u2 < 0.55 ? 0.52 : 0.7;
			return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
		}
		if (effHs >= 0.56 && canRaise && u1 < 0.52) {
			const frac = u2 < 0.65 ? 0.38 : 0.55;
			return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
		}
		if (draw >= 0.08 && canRaise && opps <= 2 && u1 < 0.5) {
			const frac = u2 < 0.5 ? 0.48 : 0.68;
			return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
		}
		if (effHs < 0.32 && scare >= 0.28 && canRaise && opps === 1) {
			const bluffProb = view.street === RIVER ? 0.18 : 0.14;
			if (u1 < bluffProb) {
				const frac = u2 < 0.5 ? 0.55 : 0.75;
				return cleanRaiseTo(view, legal, Math.trunc(pot * frac), 0.78);
			}
		}
		return Action.check();
	}

	const odds = legal.call / (pot + legal.call);
	const calledPot = pot + legal.call;

	if (effHs >= 0.86 && canRaise && streetRaises <= 2) {
		const raiseProb = streetRaises === 1 ? 0.64 : 0.4;
		if (u1 < raiseProb) {
			const multTarget = Math.trunc(view.currentBet * (u2 < 0.55 ? 2.5 : 3.0));
			const potTarget = view.currentBet + Math.trunc(calledPot * 0.75);
			return cleanRaiseTo(view, legal, Math.max(multTarget, potTarget), 0.78);
		}
		return Action.call();
	}

	if (draw >= 0.12 && canRaise && streetRaises === 1 && opps <= 2 && u1 < 0.2) {
		return cleanRaiseTo(view, legal, Math.trunc(view.currentBet * 2.6), 0.78);
	}

	const overbet = legal.call > 1.35 * pot;
	const margin = overbet
		? 0.07
		: view.street === FLOP
			? -0.015
			: view.street === TURN
				? 0.015
				: 0.045;
	if (effEq >= odds + margin) return Action.call();
	return Action.fold();
}

/**
 * Coherent **RiverMind Medium** (`P10.2`): a single consistent intermediate
 * regular built on the format's champion blueprint (`v1` or `v2`, 2–9 seats).
 * Retires the 50/50 per-hand coin-flip in favor of per-decision blueprint
 * anchoring, cash-game sizing sanitization, stack-aware shove defense, and a
 * river-nuts safeguard.
 */
export class CoherentMediumPolicy implements Policy {
	readonly name: string;
	readonly champion: Remembering;
	readonly bpWeight: number;
	readonly decisions: Stats = {};
	/** Whether the last decision used the blueprint anchor (`true`) or regular baseline (`false`). */
	lastStrong: boolean | null = null;
	lastProbabilities: number[] | null = null;

	constructor(
		champion: Remembering,
		bpWeight: number = MEDIUM_BP_WEIGHT,
		{ name = MEDIUM }: { name?: string } = {}
	) {
		if (!(bpWeight >= 0 && bpWeight <= 1)) {
			throw new RangeError('bpWeight must be between 0 and 1');
		}
		this.name = name;
		this.champion = champion;
		this.bpWeight = bpWeight;
	}

	/** Alias for `champion` kept for tests inspecting the underlying blueprint. */
	get strong(): Remembering {
		return this.champion;
	}

	get stats(): Stats {
		const out: Stats = { ...(this.champion.stats ?? {}) };
		for (const [kind, count] of Object.entries(this.decisions)) out[`decisions_${kind}`] = count;
		return out;
	}

	newHand(): void {
		this.champion.newHand?.();
	}

	private bump(kind: string): void {
		this.decisions[kind] = (this.decisions[kind] ?? 0) + 1;
	}

	act(view: SeatView, rng: BotRandom): Action {
		const legal = legalOf(view);
		const hole = view.holeCards;
		if (hole === null) throw new Error('the seat to act has no cards');

		const bpAction = this.champion.act(view, rng);
		const uMix = rng.random();
		const u1 = rng.random();
		const u2 = rng.random();

		if (facingPreflopShove(view, legal)) {
			const raises = streetActions(view).filter((a) => isAggressive(a.kind)).length;
			const eq = preflopEquityVsRandom(hole);
			const need = shoveCallThreshold(view, legal, raises, -0.005);
			this.lastStrong = false;
			this.lastProbabilities = null;
			this.bump('shove_defense');
			if (eq >= need) return passive(legal);
			return legal.canCheck ? Action.check() : Action.fold();
		}

		let chosen: Action;
		if (uMix < this.bpWeight) {
			this.lastStrong = true;
			this.lastProbabilities = this.champion.lastProbabilities ?? null;
			this.bump('blueprint');
			const [sanitized, changed] = sanitizeBlueprintAction(view, legal, bpAction, u2);
			if (changed) this.bump('sanitized');
			chosen = sanitized;
		} else {
			this.lastStrong = false;
			this.lastProbabilities = null;
			this.bump('regular');
			chosen =
				view.street === PREFLOP
					? regularPreflop(view, legal, hole, u1, u2)
					: regularPostflop(view, legal, hole, handStrength(hole, view.board), u1, u2);
		}

		if (
			chosen.kind === 'fold' &&
			view.street !== PREFLOP &&
			(isFullHouseOrBetter(hole, view.board) ||
				(view.street === RIVER && unbeatable(hole, view.board)))
		) {
			return Action.call();
		}
		return chosen;
	}
}

/** Legacy per-hand coin-flip wrapper (`P5.7`, retired at `P10.2`), kept only for explicit unit tests. */
export class MixedPolicy implements Policy {
	readonly name: string;
	readonly strong: Remembering;
	readonly weak: Remembering;
	readonly share: number;
	readonly hands: Stats = {};
	lastStrong: boolean | null = null;
	private readonly memory = new Map<string, Choice>();

	constructor(
		strong: Remembering,
		weak: Remembering = new HeuristicPolicy(),
		share: number = MEDIUM_SHARE,
		{ name = MEDIUM }: { name?: string } = {}
	) {
		if (!(share >= 0 && share <= 1)) throw new RangeError('share must be between 0 and 1');
		this.name = name;
		this.strong = strong;
		this.weak = weak;
		this.share = share;
	}

	get stats(): Stats {
		const out: Stats = { ...(this.strong.stats ?? {}) };
		for (const [kind, count] of Object.entries(this.hands)) out[`hands_${kind}`] = count;
		return out;
	}

	newHand(): void {
		this.memory.clear();
		this.strong.newHand?.();
		this.weak.newHand?.();
	}

	private choice(view: SeatView, rng: BotRandom): Choice {
		const key = JSON.stringify([
			view.seat,
			view.holeCards,
			view.posts,
			view.stacks.map((stack, s) => (stack ?? 0) + view.contributions[s]),
			view.button
		]);
		let choice = this.memory.get(key);
		const matches =
			choice !== undefined &&
			choice.seen.length <= view.actions.length &&
			choice.seen.every((r, i) => sameRecord(r, view.actions[i]));
		if (choice === undefined || !matches) {
			choice = { strong: rng.random() < this.share, seen: [] };
			const kind = choice.strong ? 'strong' : 'weak';
			this.hands[kind] = (this.hands[kind] ?? 0) + 1;
			this.memory.set(key, choice);
			while (this.memory.size > MEMORY) this.memory.delete(this.memory.keys().next().value!);
		} else {
			this.memory.delete(key);
			this.memory.set(key, choice);
		}
		choice.seen = view.actions;
		return choice;
	}

	act(view: SeatView, rng: BotRandom): Action {
		if (view.legal === null) throw new Error(`S${view.seat} is not the seat to act`);
		const choice = this.choice(view, rng);
		this.lastStrong = choice.strong;
		return (choice.strong ? this.strong : this.weak).act(view, rng);
	}
}

/** Coherent RiverMind Medium for a champion (`P10.2`). */
export function medium(champion: Remembering): CoherentMediumPolicy {
	return new CoherentMediumPolicy(champion, MEDIUM_BP_WEIGHT, { name: MEDIUM });
}

/** Legacy 50/50 per-hand coin-flip Medium (`P5.7`, retained for historical tests). */
export function mediumV1(champion: Remembering): MixedPolicy {
	return new MixedPolicy(champion, new HeuristicPolicy(), MEDIUM_SHARE, { name: MEDIUM });
}
