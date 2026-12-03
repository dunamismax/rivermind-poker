// The action abstractions, hu-m1, 6max-s1 (v1) and hu-m2, 6max-s2, native
// 9max-s2 (v2, P9.13): a port of crates/rivermind-core/src/abstraction.rs.
// Sizes are exact fractions so raise-to amounts round identically to Rust.

import {
	Action,
	PREFLOP,
	type ActionRecord,
	type LegalActions,
	type Street
} from '../engine/state.ts';

export const NAME = 'hu-m1';

/** A fraction as [numerator, denominator]. */
type Fraction = readonly [number, number];

const PREFLOP_MULTIPLES: readonly (readonly Fraction[])[] = [
	[
		[5, 2],
		[4, 1]
	],
	[
		[3, 1],
		[9, 2]
	],
	[[9, 4]]
];

const POSTFLOP_FRACTIONS: Record<1 | 2 | 3, readonly (readonly Fraction[])[]> = {
	1: [
		[
			[1, 3],
			[3, 4],
			[5, 4]
		],
		[[3, 4]],
		[[3, 4]]
	],
	2: [
		[
			[1, 2],
			[1, 1],
			[3, 2]
		],
		[[1, 1]]
	],
	3: [
		[
			[1, 2],
			[1, 1],
			[3, 2]
		],
		[[1, 1]]
	]
};

/** A size leaving less than 1/5 of the called pot behind becomes all-in. */
const ALL_IN_BEHIND: Fraction = [1, 5];

export interface AbstractAction {
	/** `f`, `k`, `c`, `b<i>` or `r<i>` (a size by its index in the row), or `a` (all-in). */
	readonly token: string;
	readonly action: Action;
}

/** One format's betting abstraction: who plays, its size table and how its tree is compiled. */
export interface Abstraction {
	readonly name: string;
	readonly seats: number;
	/** Pre-flop raise-to multiples of the current bet, by level. */
	readonly preflop: readonly (readonly Fraction[])[];
	/** Post-flop fractions of the called pot, by street and level. */
	readonly postflop: Record<1 | 2 | 3, readonly (readonly Fraction[])[]>;
	readonly depths: readonly number[];
	/** Whether betting states with the same chips, players and rights are one node. */
	readonly merged: boolean;
}

export const HU_M1: Abstraction = {
	name: NAME,
	seats: 2,
	preflop: PREFLOP_MULTIPLES,
	postflop: POSTFLOP_FRACTIONS,
	depths: [50, 100],
	merged: false
};

const BET_THEN_POT: readonly (readonly Fraction[])[] = [[[3, 4]], [[1, 1]]];
const BET_POT_RERAISE: readonly (readonly Fraction[])[] = [[[3, 4]], [[1, 1]], [[3, 4]]];

/** Six seats, one size a level, betting states merged (P5.6). */
export const SIX_MAX_S1: Abstraction = {
	name: '6max-s1',
	seats: 6,
	preflop: [[[5, 2]], [[3, 1]], [[9, 4]]],
	postflop: { 1: BET_THEN_POT, 2: BET_THEN_POT, 3: BET_THEN_POT },
	depths: [50, 100],
	merged: true
};

/**
 * Heads-up, medium action abstraction, version 2 (P9.13).
 * Adds 200 bb depth, +1 BB per pre-flop limper iso-raising, 3x/4x 3-bets,
 * 2.5x/4.5x opens (0% ghost all-in on 4-4.5 bb raises), 2.25x 4-bet and 5-bet,
 * and non-all-in flop, turn and river re-raises.
 */
export const HU_M2: Abstraction = {
	name: 'hu-m2',
	seats: 2,
	preflop: [
		[
			[5, 2],
			[9, 2]
		],
		[
			[3, 1],
			[4, 1]
		],
		[[9, 4]],
		[[9, 4]]
	],
	postflop: {
		1: [
			[
				[1, 3],
				[3, 4],
				[5, 4]
			],
			[[3, 4]],
			[[3, 4]]
		],
		2: [
			[
				[1, 2],
				[1, 1],
				[3, 2]
			],
			[[1, 1]],
			[[3, 4]]
		],
		3: [
			[
				[1, 2],
				[1, 1],
				[3, 2]
			],
			[[1, 1]],
			[[3, 4]]
		]
	},
	depths: [50, 100, 200],
	merged: false
};

/**
 * Six seats, playtest-hardened action abstraction, version 2 (P9.13).
 * Adds 200 bb depth, 2.5x/4.5x opens + 1 BB/limper iso-raising, position-aware
 * 3-bets (3x IP, 4x OOP) + 2.25x 4-bet, and non-all-in post-flop re-raises.
 */
export const SIX_MAX_S2: Abstraction = {
	name: '6max-s2',
	seats: 6,
	preflop: [
		[
			[5, 2],
			[9, 2]
		],
		[[3, 1]],
		[[9, 4]]
	],
	postflop: { 1: BET_POT_RERAISE, 2: BET_POT_RERAISE, 3: BET_POT_RERAISE },
	depths: [50, 100, 200],
	merged: true
};

/**
 * Nine seats, native merged action abstraction, version 2 (P9.13).
 * Retires 9max-o1's bolted-on early table: all 9 seats play from one merged
 * graph across 50, 100 and 200 bb.
 */
export const NINE_MAX_S2: Abstraction = {
	name: '9max-s2',
	seats: 9,
	preflop: [
		[
			[5, 2],
			[9, 2]
		],
		[[3, 1]],
		[[9, 4]]
	],
	postflop: { 1: BET_POT_RERAISE, 2: BET_POT_RERAISE, 3: BET_POT_RERAISE },
	depths: [50, 100, 200],
	merged: true
};

/** Extra context-dependent sizing rules for v2+ abstractions (P9.13). */
export interface SizingRules {
	/** Extra big blinds added per pre-flop limper at level 0 (`1` for +1 BB/limper). */
	readonly limperBb: number;
	/** When non-empty and acting OOP against the pre-flop opener (level 1), replaces `preflop[1]`. */
	readonly oopThreeBet: readonly Fraction[];
	/** When non-null and `livePlayers >= cap` post-flop, uses `multiwayPostflop` instead of `postflop`. */
	readonly multiwayPostflopCap: number | null;
	/** Post-flop size rows by level when `livePlayers >= multiwayPostflopCap`. */
	readonly multiwayPostflop: readonly (readonly Fraction[])[];
	/** When non-null and `limpers >= n` at pre-flop level 0, keeps only the first iso-raise size. */
	readonly singleIsoFromLimpers: number | null;
	/** When non-null and `livePlayers >= n` post-flop, drops non-all-in bets/raises. */
	readonly postflopAllInOnlyFrom: number | null;
	/** When non-null and `preflopActive >= n`, drops non-all-in pre-flop raises. */
	readonly preflopRaiseCapActive: number | null;
	/** When non-null and `preflopActive > n`, drops pre-flop all-ins except level 0 if `preflopLimpAllIn`. */
	readonly preflopAllInMaxActive: number | null;
	/** Keep pre-flop all-in legal at level 0 regardless of `preflopActive`. */
	readonly preflopLimpAllIn: boolean;
	/** When non-null and `livePlayers > n` post-flop, omits post-flop all-in as well. */
	readonly postflopAllInMaxLive: number | null;
}

export const LEGACY_RULES: SizingRules = {
	limperBb: 0,
	oopThreeBet: [],
	multiwayPostflopCap: null,
	multiwayPostflop: [],
	singleIsoFromLimpers: null,
	postflopAllInOnlyFrom: null,
	preflopRaiseCapActive: null,
	preflopAllInMaxActive: null,
	preflopLimpAllIn: false,
	postflopAllInMaxLive: null
};

export function isLegacyRules(rules: SizingRules): boolean {
	return (
		rules.limperBb === 0 &&
		rules.oopThreeBet.length === 0 &&
		rules.multiwayPostflopCap === null &&
		rules.singleIsoFromLimpers === null &&
		rules.postflopAllInOnlyFrom === null &&
		rules.preflopRaiseCapActive === null &&
		rules.preflopAllInMaxActive === null &&
		!rules.preflopLimpAllIn &&
		rules.postflopAllInMaxLive === null
	);
}

const OOP_THREE_BET_4X: readonly Fraction[] = [[4, 1]];
const MULTIWAY_BET_RAISE: readonly (readonly Fraction[])[] = [[[3, 4]], [[1, 1]]];

/** Context-dependent sizing rules for `abstraction` (`LEGACY_RULES` for v1). */
export function sizingRules(abstraction: Abstraction): SizingRules {
	switch (abstraction.name) {
		case 'hu-m2':
			return { ...LEGACY_RULES, limperBb: 1 };
		case '6max-s2':
			return {
				...LEGACY_RULES,
				limperBb: 1,
				oopThreeBet: OOP_THREE_BET_4X,
				multiwayPostflopCap: 3,
				multiwayPostflop: MULTIWAY_BET_RAISE,
				singleIsoFromLimpers: 2,
				postflopAllInOnlyFrom: 4
			};
		case '9max-s2':
			return {
				limperBb: 1,
				oopThreeBet: OOP_THREE_BET_4X,
				multiwayPostflopCap: 3,
				multiwayPostflop: MULTIWAY_BET_RAISE,
				singleIsoFromLimpers: 1,
				postflopAllInOnlyFrom: 4,
				preflopRaiseCapActive: 3,
				preflopAllInMaxActive: 2,
				preflopLimpAllIn: true,
				postflopAllInMaxLive: 4
			};
		default:
			return LEGACY_RULES;
	}
}

/** Public hand context that v2+ abstractions read when choosing bet sizes. */
export interface ActionContext {
	/** Number of pre-flop limpers (`call` actions at pre-flop level 0). */
	readonly limpers: number;
	/** True at pre-flop level 1 when the acting seat acts before the opener post-flop. */
	readonly oopThreeBet: boolean;
	/** Number of non-folded players currently in the hand (`0` when unknown/legacy). */
	readonly livePlayers: number;
	/** Number of non-folded seats that have already taken a pre-flop action. */
	readonly preflopActive: number;
}

export const DEFAULT_ACTION_CONTEXT: ActionContext = {
	limpers: 0,
	oopThreeBet: false,
	livePlayers: 0,
	preflopActive: 0
};

/** Derive `ActionContext` from public hand fields shared by `HandState` and `SeatView`. */
export function actionContext(
	actions: readonly ActionRecord[],
	seatOrder: readonly number[],
	folded: readonly boolean[],
	seat: number,
	street: Street
): ActionContext {
	let livePlayers = 0;
	for (const s of seatOrder) if (!folded[s]) livePlayers++;
	if (street !== PREFLOP) {
		return { limpers: 0, oopThreeBet: false, livePlayers, preflopActive: 0 };
	}
	let preflopActive = 0;
	for (const s of seatOrder) {
		if (!folded[s] && actions.some((a) => a.street === PREFLOP && a.seat === s)) {
			preflopActive++;
		}
	}
	const level = streetLevel(actions, PREFLOP);
	let limpers = 0;
	if (level === 0) {
		for (const a of actions) {
			if (a.street === PREFLOP && a.kind === 'call') limpers++;
		}
	}
	let oopThreeBet = false;
	if (level === 1) {
		let opener: number | null = null;
		for (let i = actions.length - 1; i >= 0; i--) {
			const a = actions[i];
			if (a.street === PREFLOP && (a.kind === 'bet' || a.kind === 'raise')) {
				opener = a.seat;
				break;
			}
		}
		if (opener !== null) {
			const mePos = seatOrder.indexOf(seat);
			const rPos = seatOrder.indexOf(opener);
			if (mePos >= 0 && rPos >= 0 && mePos < rPos) oopThreeBet = true;
		}
	}
	return { limpers, oopThreeBet, livePlayers, preflopActive };
}

export const ABSTRACTIONS: Record<string, Abstraction> = {
	[HU_M1.name]: HU_M1,
	[SIX_MAX_S1.name]: SIX_MAX_S1,
	[HU_M2.name]: HU_M2,
	[SIX_MAX_S2.name]: SIX_MAX_S2,
	[NINE_MAX_S2.name]: NINE_MAX_S2
};

export function abstractionNamed(name: string): Abstraction {
	const found = ABSTRACTIONS[name];
	if (found === undefined) throw new RangeError(`unknown abstraction ${name}`);
	return found;
}

export function sizes(
	street: Street,
	level: number,
	abstraction: Abstraction = HU_M1
): readonly Fraction[] {
	const rows = street === PREFLOP ? abstraction.preflop : abstraction.postflop[street];
	return level < rows.length ? rows[level] : [];
}

/** Bets and raises made so far on `street`; the blinds are posts, not actions. */
export function streetLevel(actions: readonly ActionRecord[], street: Street): number {
	let n = 0;
	for (const a of actions) if (a.street === street && (a.kind === 'bet' || a.kind === 'raise')) n++;
	return n;
}

/** The raise-to total a size asks for, rounded to whole chips with halves up: floor(x + 1/2). */
function sizeToWithExtraBb(
	street: Street,
	[n, d]: Fraction,
	pot: number,
	currentBet: number,
	owed: number,
	extraBb: number
): number {
	// x = num / d; floor(x + 1/2) = floor((2·num + d) / (2·d)).
	const num =
		street === PREFLOP ? (n + d * extraBb) * currentBet : currentBet * d + n * (pot + owed);
	return Math.floor((2 * num + d) / (2 * d));
}

/**
 * The node's actions in their fixed order: fold, check or call, sizes ascending, all-in.
 * A raise is judged against one caller, the seat with the most in on the street.
 */
export function abstractActions(
	legal: LegalActions,
	street: Street,
	level: number,
	pot: number,
	currentBet: number,
	streetBets: readonly number[],
	abstraction: Abstraction = HU_M1
): AbstractAction[] {
	return abstractActionsIn(
		legal,
		street,
		level,
		pot,
		currentBet,
		streetBets,
		abstraction,
		DEFAULT_ACTION_CONTEXT
	);
}

/**
 * Like {@link abstractActions}, applying `sizingRules(abstraction)` to `ctx`
 * (limper-adjusted iso-raises, IP/OOP 3-bets, and multiway post-flop caps).
 * Identical to {@link abstractActions} for legacy abstractions (`hu-m1`, `6max-s1`).
 */
export function abstractActionsIn(
	legal: LegalActions,
	street: Street,
	level: number,
	pot: number,
	currentBet: number,
	streetBets: readonly number[],
	abstraction: Abstraction,
	ctx: ActionContext
): AbstractAction[] {
	const seat = legal.seat;
	const found: AbstractAction[] = [];
	if (legal.canFold) found.push({ token: 'f', action: Action.fold() });
	if (legal.canCheck) found.push({ token: 'k', action: Action.check() });
	else if (legal.call > 0) found.push({ token: 'c', action: Action.call() });
	const kind = legal.raiseKind;
	if (kind === null) return found;
	const letter = kind === 'bet' ? 'b' : 'r';
	const owed = currentBet - streetBets[seat];
	// The opponent is the other seat with the most in; empty seats bet nothing.
	const other = Math.max(0, ...streetBets.filter((_, s) => s !== seat));
	const rules = sizingRules(abstraction);
	let row: readonly Fraction[];
	if (street === PREFLOP) {
		if (rules.preflopRaiseCapActive !== null && ctx.preflopActive >= rules.preflopRaiseCapActive) {
			row = [];
		} else if (level === 1 && ctx.oopThreeBet && rules.oopThreeBet.length > 0) {
			row = rules.oopThreeBet;
		} else {
			const base = sizes(street, level, abstraction);
			if (
				level === 0 &&
				rules.singleIsoFromLimpers !== null &&
				ctx.limpers >= rules.singleIsoFromLimpers &&
				base.length > 0
			) {
				row = base.slice(0, 1);
			} else {
				row = base;
			}
		}
	} else if (
		rules.postflopAllInOnlyFrom !== null &&
		ctx.livePlayers >= rules.postflopAllInOnlyFrom
	) {
		row = [];
	} else if (rules.multiwayPostflopCap !== null && ctx.livePlayers >= rules.multiwayPostflopCap) {
		row = level < rules.multiwayPostflop.length ? rules.multiwayPostflop[level] : [];
	} else {
		row = sizes(street, level, abstraction);
	}
	const extraBb = street === PREFLOP && level === 0 ? rules.limperBb * ctx.limpers : 0;
	const seen = new Set<number>();
	row.forEach((size, i) => {
		const to = Math.max(
			sizeToWithExtraBb(street, size, pot, currentBet, owed, extraBb),
			legal.minTo
		);
		if (to >= legal.maxTo || seen.has(to)) return;
		const calledPot = pot - streetBets[seat] - other + 2 * to;
		// (max_to − to) < 1/5 × called pot, in whole numbers.
		if ((legal.maxTo - to) * ALL_IN_BEHIND[1] < ALL_IN_BEHIND[0] * calledPot) return;
		seen.add(to);
		found.push({ token: `${letter}${i}`, action: Action.of(kind, to) });
	});
	const allowAllIn =
		street === PREFLOP
			? rules.preflopAllInMaxActive === null ||
				ctx.preflopActive <= rules.preflopAllInMaxActive ||
				(rules.preflopLimpAllIn && level === 0)
			: rules.postflopAllInMaxLive === null || ctx.livePlayers <= rules.postflopAllInMaxLive;
	if (allowAllIn) found.push({ token: 'a', action: Action.of(kind, legal.maxTo) });
	return found;
}
