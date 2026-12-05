// Interactive poker strategy coach (P8.6, P10.6): analyzes a single decision from
// a player's `SeatView` alone (their own hole cards, the visible board and public
// actions — NEVER another seat's hidden cards or the undealt deck).
//
// Combines:
// 1. Plain-English basic-strategy principles (position-aware preflop hand selection
//    & sizing including +1 BB/limper and ~3x IP / 3.5x-4x OOP 3-bets, pot odds,
//    draw outs, postflop hand strength and river nuts).
// 2. The format's promoted RiverMind Hard blueprint mix (heads-up, 6-max or 9-max),
//    automatically picking up rebuilt champions (P9.12/P9.13) whenever `ChampionPolicy`
//    updates, and honestly flagging approximate / off-tree / outside-depth spots
//    with a link to the champion's published evaluation (D-7).
// 3. Optional comparison ("Solid line" / "Mixed spot" / "Unusual line") against a
//    decision the player already took.

import { createHash } from 'node:crypto';
import { rank, suit } from '../../engine/cards.ts';
import { nameHand } from '../../nl/hand-name.ts';
import type * as p from '../../protocol-v2.ts';
import { historyFromDict, historyOf } from '../engine/history.ts';
import {
	Action,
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
import { opponents, seatView, streetActions, type SeatView } from '../engine/view.ts';
import {
	DEFAULT_ACTION_CONTEXT,
	HU_M1,
	abstractActionsIn,
	abstractionNamed,
	actionContext,
	isLegacyRules,
	sizingRules,
	streetLevel,
	type Abstraction
} from './abstraction.ts';
import { depthClass, pseudoHarmonic } from './blueprint.ts';
import type { Bundle, Graph, Tree } from './bundle.ts';
import { HARD, isNineEarlyBundle, type Champion, type ChampionPolicy } from './champions.ts';
import { PythonRandom } from './mt.ts';
import {
	ACTIONS as NINE_ACTIONS,
	SEATS as NINE_SEATS,
	earlyOptions,
	earlyRow,
	earlySeats,
	isEarlyFirst,
	type NineBundle
} from './nine.ts';
import { chenScore, handStrength, unbeatable } from './policies.ts';

const SUITS: readonly p.Suit[] = ['clubs', 'diamonds', 'hearts', 'spades'];
const RANK_CHARS = '23456789TJQKA';
/** Maximum viewer decisions coached in a single replay request. */
export const MAX_HAND_DECISIONS = 24;

function toProtoCard(c: number): p.Card {
	return { rank: rank(c) + 2, suit: SUITS[suit(c)] };
}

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
	const fromButton = k - 1 - idx; // 1 = Cutoff, 2 = Hijack, 3 = Lojack, ...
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
	// Postflop order is clockwise from SB (`order[0]`, `order[1]`, ..., button `order[k-1]`).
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

interface DrawInfo {
	flushDraw: boolean;
	oesd: boolean;
	gutshot: boolean;
}

/** Detect simple post-flop draws from ONLY the viewer's hole cards and the public board. */
function detectDraws(hole: HoleCards, board: readonly number[]): DrawInfo {
	if (board.length < 3 || board.length >= 5) {
		return { flushDraw: false, oesd: false, gutshot: false };
	}
	const cards = [...hole, ...board];
	const suitCounts = [0, 0, 0, 0];
	const holeSuits = new Set([suit(hole[0]), suit(hole[1])]);
	for (const c of cards) suitCounts[suit(c)]++;
	const flushDraw = suitCounts.some((count, s) => count === 4 && holeSuits.has(s));

	// Straight draw check using unique ranks (Ace high=12 and Ace low=-1).
	const rankSet = new Set(cards.map(rank));
	const holeRanks = new Set([rank(hole[0]), rank(hole[1])]);
	if (rankSet.has(12)) rankSet.add(-1);
	if (holeRanks.has(12)) holeRanks.add(-1);

	// Check if already a straight
	let madeStraight = false;
	for (let low = -1; low <= 8; low++) {
		let have = 0;
		for (let r = low; r < low + 5; r++) if (rankSet.has(r)) have++;
		if (have === 5) madeStraight = true;
	}
	if (madeStraight) return { flushDraw, oesd: false, gutshot: false };

	// Count missing ranks that would complete a straight using at least one hole card.
	const outs = new Set<number>();
	for (let add = 0; add < 13; add++) {
		if (rankSet.has(add)) continue;
		for (let low = -1; low <= 8; low++) {
			let have = 0;
			let usesHole = false;
			for (let r = low; r < low + 5; r++) {
				const present = rankSet.has(r) || r === add || (r === -1 && add === 12);
				if (present) have++;
				if (holeRanks.has(r)) usesHole = true;
			}
			if (have === 5 && usesHole) outs.add(add);
		}
	}
	return {
		flushDraw,
		oesd: outs.size >= 2,
		gutshot: outs.size === 1
	};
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

function reportPathOf(champion: Champion): string | null {
	const served =
		champion.evaluations.find((e) => e.candidate === 'bundle') ?? champion.evaluations[0];
	return served?.report ? `docs/${served.report}.md` : null;
}

/** Merge probability entries that map to the exact same real action `(kind, amount)`. */
function mergeActions(
	entries: readonly { action: Action; probability: number }[],
	legal: LegalActions
): p.CoachAction[] {
	const byKey = new Map<string, { action: Action; probability: number }>();
	for (const entry of entries) {
		if (entry.probability <= 0) continue;
		const amt = entry.action.amount ?? null;
		const key = `${entry.action.kind}:${amt ?? ''}`;
		const prev = byKey.get(key);
		if (prev) prev.probability += entry.probability;
		else byKey.set(key, { action: entry.action, probability: entry.probability });
	}
	const list = [...byKey.values()];
	const total = list.reduce((sum, x) => sum + x.probability, 0);
	if (total <= 0) return [];
	// Normalize and keep canonical order (fold, check/call, bet/raise ascending).
	const rankKind = (k: ActionKind) => (k === 'fold' ? 0 : k === 'check' || k === 'call' ? 1 : 2);
	list.sort(
		(a, b) =>
			rankKind(a.action.kind) - rankKind(b.action.kind) ||
			(a.action.amount ?? 0) - (b.action.amount ?? 0)
	);
	return list
		.map((item) => ({
			action: item.action.kind,
			amount: item.action.amount ?? null,
			label: formatCoachAction(item.action.kind, item.action.amount ?? null, legal),
			probability: Math.round((item.probability / total) * 1000) / 1000
		}))
		.filter((item) => item.probability >= 0.005 || list.length <= 2);
}

// ---- Blueprint inspection (HU, 6-max, 9-max) ----

interface InspectReal {
	seats: readonly number[];
	me: number;
	start: number[];
	contributions: number[];
	streetBets: number[];
	street: Street;
	currentBet: number;
	folded: Set<number>;
}

function realOf(view: SeatView): InspectReal {
	const n = view.stacks.length;
	const start = Array.from({ length: n }, (_, s) => (view.stacks[s] ?? 0) + view.contributions[s]);
	const contributions = new Array<number>(n).fill(0);
	const streetBets = new Array<number>(n).fill(0);
	for (const post of view.posts) {
		contributions[post.seat] += post.amount;
		if (post.kind !== 'ante') streetBets[post.seat] += post.amount;
	}
	return {
		seats: view.seatOrder,
		me: view.seat,
		start,
		contributions,
		streetBets,
		street: PREFLOP,
		currentBet: Math.max(...streetBets),
		folded: new Set()
	};
}

function copyReal(r: InspectReal): InspectReal {
	return {
		...r,
		start: [...r.start],
		contributions: [...r.contributions],
		streetBets: [...r.streetBets],
		folded: new Set(r.folded)
	};
}

function realToStreet(r: InspectReal, street: Street): void {
	if (street !== r.street) {
		r.street = street;
		r.streetBets.fill(0);
		r.currentBet = 0;
	}
}

function realApply(r: InspectReal, record: ActionRecord): void {
	r.contributions[record.seat] += record.added;
	r.streetBets[record.seat] += record.added;
	r.currentBet = Math.max(r.currentBet, r.streetBets[record.seat]);
	if (record.kind === 'fold') r.folded.add(record.seat);
}

function realPot(r: InspectReal): number {
	return r.contributions.reduce((a, b) => a + b, 0);
}

function realSpr(r: InspectReal, headsUp: boolean): number {
	const pot = realPot(r);
	if (!pot) return Infinity;
	if (headsUp) {
		let least = Infinity;
		for (const s of r.seats) least = Math.min(least, r.start[s] - r.contributions[s]);
		return least / pot;
	}
	const mine = r.start[r.me] - r.contributions[r.me];
	let most = -Infinity;
	for (const s of r.seats) {
		if (s !== r.me && !r.folded.has(s)) most = Math.max(most, r.start[s] - r.contributions[s]);
	}
	return (most === -Infinity ? mine : Math.min(mine, most)) / pot;
}

function pickDepthIndex(depths: readonly number[], effectiveBb: number): number {
	return depthClass(depths, effectiveBb);
}

function depthNotes(depths: readonly number[], effectiveBb: number, notes: string[]): boolean {
	const minDepth = Math.min(...depths);
	const maxDepth = Math.max(...depths);
	if (effectiveBb < minDepth * 0.5) {
		notes.push(
			`Effective stacks (${effectiveBb} bb) are much shallower than this model’s trained depths (${depths.join(', ')} bb), so this mix is approximate.`
		);
		return true;
	}
	if (effectiveBb > maxDepth * 1.4) {
		notes.push(
			`Effective stacks (${effectiveBb} bb) are deeper than this model’s trained depths (${depths.join(', ')} bb), so this mix is approximate.`
		);
		return true;
	}
	return false;
}

function mapRealAction(
	view: SeatView,
	token: string,
	measureValue: number | null,
	abstraction: Abstraction
): { action: Action; resized: boolean } {
	const legal = view.legal!;
	const ctx = isLegacyRules(sizingRules(abstraction))
		? DEFAULT_ACTION_CONTEXT
		: actionContext(view.actions, view.seatOrder, view.folded, view.seat, view.street);
	const options = abstractActionsIn(
		legal,
		view.street,
		streetLevel(view.actions, view.street),
		view.pot,
		view.currentBet,
		view.streetBets,
		abstraction,
		ctx
	);
	for (const option of options) {
		if (option.token === token) return { action: option.action, resized: false };
	}
	if (token === 'f' || token === 'k' || token === 'c') {
		if (legal.canCheck) return { action: Action.check(), resized: false };
		return { action: token === 'f' ? Action.fold() : Action.call(), resized: false };
	}
	const owed = view.currentBet - view.streetBets[view.seat];
	const raises = options.filter((o) => o.action.amount !== null);
	if (!raises.length || measureValue === null) {
		return { action: legal.canCheck ? Action.check() : Action.call(), resized: true };
	}
	const gap = (o: (typeof raises)[number]) =>
		Math.abs(((o.action.amount as number) - view.currentBet) / (view.pot + owed) - measureValue);
	let best = raises[0];
	for (const o of raises.slice(1)) if (gap(o) < gap(best)) best = o;
	return { action: best.action, resized: true };
}

function strategyRow(
	strategy: Uint8Array,
	first: number,
	width: number,
	n: number,
	bucket: number,
	buckets: number
): { probs: number[] | null; borrowed: boolean } {
	const row = (b: number) => {
		const at = first + b * width;
		let total = 0;
		for (let i = 0; i < n; i++) total += strategy[at + i];
		return { at, total };
	};
	const own = row(bucket);
	if (own.total > 0) {
		return {
			probs: Array.from({ length: n }, (_, i) => strategy[own.at + i] / own.total),
			borrowed: false
		};
	}
	let nearest: { at: number; total: number } | null = null;
	let nearestDistance = Infinity;
	for (let b = 0; b < buckets; b++) {
		const r = row(b);
		if (r.total > 0 && Math.abs(b - bucket) < nearestDistance) {
			nearest = r;
			nearestDistance = Math.abs(b - bucket);
		}
	}
	if (nearest === null) return { probs: null, borrowed: false };
	return {
		probs: Array.from({ length: n }, (_, i) => strategy[nearest!.at + i] / nearest!.total),
		borrowed: true
	};
}

function inspectHeadsUp(
	bundle: Bundle,
	champion: Champion,
	view: SeatView,
	hasSearch: boolean
): p.CoachBotMix {
	const legal = view.legal!;
	const hole = view.holeCards!;
	const effBb = effectiveDepthBb(view);
	const depths = bundle.trees.map((t) => t.depth);
	const d = pickDepthIndex(depths, effBb);
	const tree: Tree = bundle.trees[d];
	const rng = publicRng(view);
	const notes: string[] = [];
	let approximate = depthNotes(depths, effBb, notes);
	let offTree = false;
	let reentered = false;

	const starts = [0, 1, 2, 3].map((s) => {
		const out: number[] = [];
		tree.street.forEach((st, v) => {
			if (st === s && (tree.history[v] === '' || tree.history[v].endsWith('/'))) out.push(v);
		});
		return out;
	});

	const reenter = (street: Street, real: InspectReal): number | null => {
		reentered = true;
		const target = realSpr(real, true);
		const dist = (v: number) => {
			const a = tree.spr[v];
			if (a <= 0 || target <= 0 || !Number.isFinite(target)) {
				return Number.isFinite(target) ? Math.abs(a - target) : -a;
			}
			return Math.abs(Math.log(a) - Math.log(target));
		};
		const list = starts[street];
		if (!list.length) return null;
		let best = list[0];
		let bestDist = dist(best);
		for (const v of list.slice(1)) {
			const dv = dist(v);
			if (dv < bestDist) {
				best = v;
				bestDist = dv;
			}
		}
		return best;
	};

	const mapRaise = (node: number, record: ActionRecord, real: InspectReal): string | null => {
		const tokens = tree.tokens[node];
		const sized: [number, string][] = [];
		tree.measure[node].forEach((m, i) => {
			if (m !== null) sized.push([m, tokens[i]]);
		});
		if (!sized.length) return null;
		if (record.allIn && tokens.includes('a')) return 'a';
		const owed = real.currentBet - real.streetBets[record.seat];
		const x = (record.to - real.currentBet) / (realPot(real) + owed);
		if (x <= sized[0][0]) {
			if (x < sized[0][0]) offTree = true;
			return sized[0][1];
		}
		for (let i = 0; i + 1 < sized.length; i++) {
			const [a, ta] = sized[i];
			const [b, tb] = sized[i + 1];
			if (x <= b) {
				if (x === b) return tb;
				offTree = true;
				return rng.random() < pseudoHarmonic(a, b, x) ? ta : tb;
			}
		}
		if (x > sized[sized.length - 1][0]) offTree = true;
		return sized[sized.length - 1][1];
	};

	const walkStreet = (
		node: number,
		records: readonly ActionRecord[],
		real: InspectReal
	): [boolean, number | null] => {
		let at: number | null = node;
		for (const record of records) {
			if (at === null) return [false, null];
			const token =
				record.kind === 'bet' || record.kind === 'raise'
					? mapRaise(at, record, real)
					: { check: 'k', call: 'c', fold: 'f' }[record.kind];
			realApply(real, record);
			const idx = token === null ? -1 : tree.tokens[at].indexOf(token);
			if (idx < 0) return [false, null];
			const child: number = tree.children[at][idx];
			at = child >= 0 ? child : null;
		}
		return [true, at];
	};

	let real = realOf(view);
	let node: number | null = 0;
	for (let s = PREFLOP as Street; s <= view.street; s = (s + 1) as Street) {
		realToStreet(real, s);
		if (s > PREFLOP && (node === null || tree.street[node] !== s)) {
			node = reenter(s, real);
		}
		const records = view.actions.filter((r) => r.street === s);
		const start = copyReal(real);
		let ok = false;
		let reached: number | null = null;
		if (node !== null) [ok, reached] = walkStreet(node, records, real);
		if (!ok) {
			real = copyReal(start);
			const again = reenter(s, real);
			if (again === null) {
				node = null;
				break;
			}
			[ok, reached] = walkStreet(again, records, real);
			if (!ok) {
				node = null;
				break;
			}
		}
		node = reached;
	}
	if (node === null || tree.street[node] !== view.street) {
		node = reenter(view.street, real);
	}
	const wantPlayer = view.seat === view.button ? 0 : 1;
	if (node !== null && tree.player[node] !== wantPlayer) node = null;

	if (offTree) {
		approximate = true;
		notes.push(
			'A bet in this hand fell between the model’s trained sizes and was mapped to the nearest sizes.'
		);
	}
	if (reentered) {
		approximate = true;
		notes.push(
			'This line left the exact betting tree, so the model re-entered by stack-to-pot ratio.'
		);
	}
	if (hasSearch && view.street >= TURN) {
		notes.push(
			'In live heads-up play, RiverMind Hard also refines late streets with real-time search; shown here is its blueprint strategy.'
		);
	}

	const base: Omit<p.CoachBotMix, 'actions' | 'unavailable_reason'> = {
		bot: HARD,
		label: 'RiverMind Hard',
		champion: champion.name,
		report: reportPathOf(champion),
		trained_depths: depths,
		depth_used: tree.depth,
		approximate,
		notes
	};

	if (node === null) {
		return {
			...base,
			approximate: true,
			actions: [],
			unavailable_reason: 'This betting line falls outside the heads-up model’s trained tree.'
		};
	}

	const bucket = bundle.tables.bucket(hole, view.board);
	const street = tree.street[node];
	const first = bundle.base[d][street] + tree.offset[node];
	const { probs, borrowed } = strategyRow(
		bundle.strategy,
		first,
		tree.width[street],
		tree.children[node].length,
		bucket,
		bundle.buckets[street]
	);
	if (probs === null) {
		return {
			...base,
			approximate: true,
			actions: [],
			unavailable_reason: 'This node was not reached during training.'
		};
	}
	if (borrowed) {
		base.approximate = true;
		base.notes.push('Used the nearest trained hand strength bucket for this spot.');
	}

	const abstraction =
		bundle.manifest.abstraction === HU_M1.name
			? HU_M1
			: (() => {
					try {
						return abstractionNamed(bundle.manifest.abstraction);
					} catch {
						return HU_M1;
					}
				})();
	const entries = probs.map((probability, i) => {
		const { action } = mapRealAction(
			view,
			tree.tokens[node!][i],
			tree.measure[node!][i],
			abstraction
		);
		return { action, probability };
	});
	return { ...base, actions: mergeActions(entries, legal) };
}

function inspectMultiway(
	bundle: Bundle,
	champion: Champion,
	view: SeatView,
	nine: NineBundle | null
): p.CoachBotMix {
	const legal = view.legal!;
	const hole = view.holeCards!;
	const effBb = effectiveDepthBb(view);
	const depths = bundle.graphs.map((g) => g.depth);
	const d = pickDepthIndex(depths, effBb);
	const g: Graph = bundle.graphs[d];
	const abstraction = abstractionNamed(bundle.manifest.abstraction);
	const rng = publicRng(view);
	const notes: string[] = [];
	let approximate = depthNotes(depths, effBb, notes);

	const base: Omit<p.CoachBotMix, 'actions' | 'unavailable_reason'> = {
		bot: HARD,
		label: 'RiverMind Hard',
		champion: champion.name,
		report: reportPathOf(champion),
		trained_depths: depths,
		depth_used: g.depth,
		approximate,
		notes
	};

	// Nine-seat early preflop table
	if (nine !== null && isEarlyFirst(view)) {
		const options = earlyOptions(view, abstraction);
		const row = earlyRow(view, g.depth);
		const raw = row === null ? null : nine.early.probs(row, bundle.tables.bucket(hole, []));
		if (raw === null) {
			return {
				...base,
				approximate: true,
				actions: [],
				unavailable_reason: 'No trained early-seat strategy is recorded for this sequence.'
			};
		}
		const entries: { action: Action; probability: number }[] = [];
		NINE_ACTIONS.forEach((tok, i) => {
			const action = options.get(tok);
			if (action) entries.push({ action, probability: raw[i] });
		});
		const merged = mergeActions(entries, legal);
		if (!merged.length) {
			return {
				...base,
				approximate: true,
				actions: [],
				unavailable_reason: 'No legal early-seat action matched the model.'
			};
		}
		return { ...base, actions: merged };
	}

	// Place seats onto the 6-seat graph
	let seatMap: Map<number, number>;
	let unmapped = new Set<number>();
	if (view.seatOrder.length > g.seats) {
		if (nine === null) {
			return {
				...base,
				approximate: true,
				actions: [],
				unavailable_reason: 'No nine-seat model is loaded for this table size.'
			};
		}
		const order = view.seatOrder;
		const k = order.length;
		const early = earlySeats(order);
		const late = order.slice(2 + k - g.seats);
		const firstAct = new Map<number, string>();
		const entered = new Set<number>();
		for (const r of view.actions) {
			if (r.street !== PREFLOP) continue;
			if (!firstAct.has(r.seat)) firstAct.set(r.seat, r.kind);
			if (r.kind === 'call' || r.kind === 'bet' || r.kind === 'raise') entered.add(r.seat);
		}
		const placed = early.filter((s) => entered.has(s));
		let excess = placed.length + late.length - 4;
		if (excess > 0) {
			const foldedLate = late.filter((s) => firstAct.get(s) === 'fold' && !entered.has(s));
			const waitingLate = late.filter((s) => !firstAct.has(s) && s !== view.seat);
			for (const s of [...foldedLate, ...waitingLate]) {
				if (excess === 0) break;
				late.splice(late.indexOf(s), 1);
				excess--;
			}
			if (excess > 0) {
				return {
					...base,
					approximate: true,
					actions: [],
					unavailable_reason:
						'More than six players entered this pot, beyond the six-seat graph’s capacity.'
				};
			}
			approximate = true;
			notes.push('Early seats were projected onto the six-seat blueprint graph.');
		}
		placed.push(...late);
		const slots = [3, 4, 5, 0];
		seatMap = new Map();
		const from = 4 - placed.length;
		placed.forEach((s, i) => seatMap.set(s, slots[from + i]));
		seatMap.set(order[0], 1);
		seatMap.set(order[1], 2);
		unmapped = new Set(slots.slice(0, from));
		if (!seatMap.has(view.seat)) {
			return {
				...base,
				approximate: true,
				actions: [],
				unavailable_reason: 'This nine-seat spot could not be placed on the six-seat graph.'
			};
		}
	} else {
		seatMap = new Map();
		const k = view.seatOrder.length;
		view.seatOrder.forEach((seat, i) => {
			const back = k - 1 - i;
			seatMap.set(seat, back === 0 ? 0 : i <= 1 ? i + 1 : g.seats - back);
		});
	}

	const tokensAt = (node: number) => g.tokenSets[g.tokens[node]];
	const childOf = (node: number, token: string | null): number | undefined => {
		if (token === null) return undefined;
		const idx = tokensAt(node).indexOf(token);
		return idx < 0 ? undefined : g.children[g.first[node] + idx];
	};
	const startsByLive = g.starts.map((nodes) => {
		const map = new Map<number, number[]>();
		for (const v of nodes) {
			const list = map.get(g.live[v]);
			if (list) list.push(v);
			else map.set(g.live[v], [v]);
		}
		return map;
	});

	let offTree = false;
	let reentered = false;

	const openNode = (): number | null => {
		let node = 0;
		for (let i = g.seats - Math.min(view.seatOrder.length, g.seats); i > 0; i--) {
			if (tokensAt(node)[0] !== 'f') return null;
			node = g.children[g.first[node]];
			if (node < 0) return null;
		}
		return node;
	};

	const reenter = (street: Street, real: InspectReal): number | null => {
		if (street === PREFLOP) return openNode();
		if (view.seatOrder.length > g.seats) {
			if (real.seats.some((s) => !seatMap.has(s) && !real.folded.has(s))) return null;
		}
		let live = 0;
		for (const s of real.seats) {
			if (seatMap.has(s) && !real.folded.has(s)) live |= 1 << seatMap.get(s)!;
		}
		const list = startsByLive[street].get(live);
		if (!list || !list.length) return null;
		reentered = true;
		const target = realSpr(real, false);
		const dist = (v: number) => {
			const a = g.spr[v];
			if (a <= 0 || target <= 0 || !Number.isFinite(target)) {
				return Number.isFinite(target) ? Math.abs(a - target) : -a;
			}
			return Math.abs(Math.log(a) - Math.log(target));
		};
		let best = list[0];
		let bestDist = dist(best);
		for (const v of list.slice(1)) {
			const dv = dist(v);
			if (dv < bestDist) {
				best = v;
				bestDist = dv;
			}
		}
		return best;
	};

	const passTo = (node: number, actor: number, street: Street): number | null => {
		let at = node;
		for (let i = 2 * g.seats; i > 0; i--) {
			if (g.street[at] !== street) return null;
			if (g.player[at] === actor) return at;
			if (unmapped.has(g.player[at])) {
				const fold = childOf(at, 'f');
				if (fold !== undefined) {
					if (fold < 0) return null;
					at = fold;
					continue;
				}
			}
			const next = childOf(at, 'k') ?? childOf(at, 'c');
			if (next === undefined || next < 0) return null;
			at = next;
		}
		return null;
	};

	const mapRaise = (node: number, record: ActionRecord, real: InspectReal): string | null => {
		const tokens = tokensAt(node);
		const sized: [number, string][] = [];
		g.measureSets[g.measure[node]].forEach((m, i) => {
			if (m !== null) sized.push([m, tokens[i]]);
		});
		if (!sized.length) return null;
		if (record.allIn && tokens.includes('a')) return 'a';
		const owed = real.currentBet - real.streetBets[record.seat];
		const x = (record.to - real.currentBet) / (realPot(real) + owed);
		if (x <= sized[0][0]) {
			if (x < sized[0][0]) offTree = true;
			return sized[0][1];
		}
		for (let i = 0; i + 1 < sized.length; i++) {
			const [a, ta] = sized[i];
			const [b, tb] = sized[i + 1];
			if (x <= b) {
				if (x === b) return tb;
				offTree = true;
				return rng.random() < pseudoHarmonic(a, b, x) ? ta : tb;
			}
		}
		if (x > sized[sized.length - 1][0]) offTree = true;
		return sized[sized.length - 1][1];
	};

	const walkStreet = (
		node: number,
		records: readonly ActionRecord[],
		real: InspectReal,
		street: Street
	): [boolean, number | null] => {
		let at: number | null = node;
		for (const record of records) {
			if (!seatMap.has(record.seat)) {
				realApply(real, record);
				continue;
			}
			if (at === null) return [false, null];
			at = passTo(at, seatMap.get(record.seat)!, street);
			if (at === null) {
				realApply(real, record);
				return [false, null];
			}
			let token: string | null =
				record.kind === 'bet' || record.kind === 'raise'
					? mapRaise(at, record, real)
					: { check: 'k', call: 'c', fold: 'f' }[record.kind];
			if (token === null) {
				const toks = tokensAt(at);
				token = toks.includes('c') ? 'c' : toks.includes('k') ? 'k' : null;
				if (token !== null) offTree = true;
			}
			realApply(real, record);
			const next = childOf(at, token);
			if (next === undefined) return [false, null];
			at = next >= 0 ? next : null;
		}
		return [true, at];
	};

	let real = realOf(view);
	let node: number | null = openNode();
	for (let s = PREFLOP as Street; s <= view.street; s = (s + 1) as Street) {
		realToStreet(real, s);
		if (s > PREFLOP && (node === null || g.street[node] !== s)) {
			node = reenter(s, real);
		}
		const records = view.actions.filter((r) => r.street === s);
		const start = copyReal(real);
		let [ok, reached] = node === null ? [false, null] : walkStreet(node, records, real, s);
		if (!ok) {
			real = copyReal(start);
			const again = reenter(s, real);
			if (again === null) {
				node = null;
				break;
			}
			[ok, reached] = walkStreet(again, records, real, s);
			if (!ok) {
				node = null;
				break;
			}
		}
		node = reached;
	}
	const me = seatMap.get(view.seat)!;
	let found = node === null ? null : passTo(node, me, view.street);
	if (found === null) {
		const again = reenter(view.street, real);
		found = again === null ? null : passTo(again, me, view.street);
	}

	if (offTree) {
		approximate = true;
		notes.push(
			'A bet in this hand fell between the model’s trained sizes and was mapped to the nearest sizes.'
		);
	}
	if (reentered) {
		approximate = true;
		notes.push(
			'This line left the exact betting graph, so the model re-entered by stack-to-pot ratio.'
		);
	}
	base.approximate = approximate;

	if (found === null) {
		return {
			...base,
			approximate: true,
			actions: [],
			unavailable_reason: 'This betting sequence falls outside the multiway model’s graph.'
		};
	}

	const bucket = bundle.tables.bucket(hole, view.board);
	const street = g.street[found];
	const n = g.first[found + 1] - g.first[found];
	const first = bundle.base[d][street] + g.offset[found];
	const { probs, borrowed } = strategyRow(
		bundle.strategy,
		first,
		g.width[street],
		n,
		bucket,
		bundle.buckets[street]
	);
	if (probs === null) {
		return {
			...base,
			approximate: true,
			actions: [],
			unavailable_reason: 'This node was not reached during training.'
		};
	}
	if (borrowed) {
		base.approximate = true;
		base.notes.push('Used the nearest trained hand strength bucket for this spot.');
	}

	const toks = tokensAt(found);
	const measures = g.measureSets[g.measure[found]];
	const entries = probs.map((probability, i) => {
		const { action } = mapRealAction(view, toks[i], measures[i], abstraction);
		return { action, probability };
	});
	return { ...base, actions: mergeActions(entries, legal) };
}

function inspectChampion(hard: ChampionPolicy | null, view: SeatView): p.CoachBotMix | null {
	if (hard === null || view.legal === null || view.holeCards === null) return null;
	const dealt = view.seatOrder.length;
	if (dealt === 2) {
		return inspectHeadsUp(hard.bundle, hard.champion, view, hard.search !== null);
	}
	if (hard.multi !== null && dealt >= 3 && dealt <= hard.multi.champion.seats) {
		return inspectMultiway(hard.multi.bundle, hard.multi.champion, view, null);
	}
	if (hard.nine !== null && dealt <= NINE_SEATS) {
		if (isNineEarlyBundle(hard.nine.bundle)) {
			if (hard.multi !== null && dealt > hard.multi.champion.seats) {
				return inspectMultiway(
					hard.nine.base ?? hard.multi.bundle,
					hard.nine.champion,
					view,
					hard.nine.bundle
				);
			}
		} else if (dealt >= 3) {
			return inspectMultiway(hard.nine.bundle, hard.nine.champion, view, null);
		}
	}
	return null;
}

// ---- Fundamental basic-strategy principles ----

function preflopTier(score: number): string {
	if (score >= 12) return 'premium';
	if (score >= 9) return 'strong';
	if (score >= 7) return 'playable';
	if (score >= 5) return 'speculative';
	return 'marginal';
}

function buildPrinciples(
	view: SeatView,
	position: string,
	effBb: number,
	potOddsPct: number | null,
	equityPct: number | null
): string[] {
	const legal = view.legal!;
	const hole = view.holeCards!;
	const big = view.config.bigBlind;
	const principles: string[] = [];

	if (view.street === PREFLOP) {
		const score = chenScore(hole);
		const code = preflopHandCode(hole);
		const tier = preflopTier(score);
		const acts = streetActions(view);
		const raises = acts.filter((a) => a.kind === 'bet' || a.kind === 'raise');
		const limpers = acts.filter((a) => a.kind === 'call').length;
		const inPos = isInPosition(view);

		if (effBb <= 20) {
			if (legal.call > 0 && raises.length > 0 && potOddsPct !== null) {
				principles.push(
					`Short-stacked (${effBb} bb) with ${code} (${tier}): calling ${commas(legal.call)} into ${commas(view.pot)} needs ${potOddsPct}% equity.`
				);
				principles.push(
					score >= 9
						? 'At shallow stacks, strong pairs, broadways and suited aces comfortably beat the pot-odds price to call off.'
						: 'Against a short-stack jam, fold weak offsuit hands that are dominated and call with pairs, high cards and suited connectors that beat your pot-odds threshold.'
				);
			} else {
				principles.push(
					`Short-stacked (${effBb} bb) in ${position} with ${code} (${tier}): favour push-or-fold sizing rather than committing chips with small raises.`
				);
			}
			return principles;
		}

		if (raises.length === 0) {
			const openLow = inPos || view.seatOrder.length === 2 ? 2.5 : 3;
			const openHigh = inPos || view.seatOrder.length === 2 ? 3 : 4;
			if (limpers > 0) {
				const isoLow = Math.round((openLow + limpers) * big);
				const isoHigh = Math.round((openHigh + limpers) * big);
				principles.push(
					`${position} with ${code} (${tier}) facing ${limpers} ${limpers === 1 ? 'limper' : 'limpers'}: standard isolation sizing is ${openLow}×–${openHigh}× BB + 1 BB per limper (${commas(isoLow)}–${commas(isoHigh)}).`
				);
				if (legal.canCheck) {
					principles.push(
						score >= 8
							? 'With a strong hand in the big blind, raise to build the pot and punish limps rather than giving a free flop.'
							: 'Checking your option is fine with weaker holdings; avoid inflating the pot out of position with dominated hands.'
					);
				} else {
					principles.push(
						score >= 8
							? 'Isolate strong hands to play heads-up with initiative rather than limping behind.'
							: 'Limping marginal hands builds multiway pots with poor reverse implied odds; fold trash or take a disciplined price in position.'
					);
				}
			} else {
				const openLowChips = Math.round(openLow * big);
				const openHighChips = Math.round(openHigh * big);
				principles.push(
					`Unopened pot in ${position} with ${code} (${tier}): standard opening size is ${openLow}×–${openHigh}× BB (${commas(openLowChips)}–${commas(openHighChips)}).`
				);
				principles.push(
					inPos
						? 'In late position or on the button, you act last after the flop and can open a wider range profitably.'
						: 'In early position, open a tighter range because several players behind you can still wake up with strong hands.'
				);
			}
		} else if (raises.length === 1) {
			const openSize = view.currentBet;
			const threeBetIp = Math.round(openSize * 3);
			const threeBetOopLow = Math.round(openSize * 3.5);
			const threeBetOopHigh = Math.round(openSize * 4);
			principles.push(
				inPos
					? `Facing an open to ${commas(openSize)} in position (${position}) with ${code} (${tier}): a standard 3-bet is ~3× the open (~${commas(threeBetIp)}).`
					: `Facing an open to ${commas(openSize)} out of position (${position}) with ${code} (${tier}): a standard 3-bet is ~3.5×–4× the open (${commas(threeBetOopLow)}–${commas(threeBetOopHigh)}) to deny position.`
			);
			if (potOddsPct !== null) {
				principles.push(
					`Calling ${commas(legal.call)} into ${commas(view.pot)} requires ${potOddsPct}% equity. ${
						score >= 11
							? 'Premium hands usually 3-bet for value rather than slow-playing.'
							: score >= 8
								? 'Playable suited/paired hands can call in position or mix into 3-bets.'
								: 'Fold weak offsuit hands that get dominated when they make a pair.'
					}`
				);
			}
		} else {
			const facingAllIn = legal.raiseKind === null || legal.call >= (view.stacks[view.seat] ?? 0);
			if (facingAllIn && potOddsPct !== null) {
				principles.push(
					`Facing a big re-raise / all-in with ${code} (${tier}): calling ${commas(legal.call)} into ${commas(view.pot)} needs ${potOddsPct}% equity.`
				);
				principles.push(
					score >= 12
						? 'Premium pairs and AK are typically strong enough to continue against most 3-bet/4-bet jams.'
						: 'Respect heavy preflop re-raises at deep stacks; let go of medium hands that are crushed by top-of-range holdings.'
				);
			} else {
				const fourBet = Math.round(view.currentBet * 2.3);
				principles.push(
					`Facing a 3-bet to ${commas(view.currentBet)} in ${position} with ${code} (${tier}): non-all-in 4-bets are typically ~2.2×–2.5× (~${commas(fourBet)}), keeping fold equity and playability.`
				);
				if (potOddsPct !== null) {
					principles.push(
						`Calling ${commas(legal.call)} needs ${potOddsPct}% equity; prefer continuing in position with strong pairs, suited broadways and suited connectors.`
					);
				}
			}
		}
		return principles;
	}

	// Post-flop fundamentals
	const board = view.board;
	const draws = detectDraws(hole, board);
	const drawParts: string[] = [];
	if (draws.flushDraw) drawParts.push('a flush draw (~9 outs)');
	if (draws.oesd) drawParts.push('an open-ended straight draw (~8 outs)');
	else if (draws.gutshot) drawParts.push('a gutshot straight draw (~4 outs)');

	if (view.street === RIVER && unbeatable(hole, board)) {
		principles.push(
			'You hold an unbeatable hand (the nuts) on the river — never fold, and look to extract value.'
		);
		return principles;
	}

	if (legal.call > 0 && potOddsPct !== null) {
		const eqText =
			equityPct !== null ? ` Your raw hand strength is ${equityPct}% vs a random hand.` : '';
		principles.push(
			`Pot odds: calling ${commas(legal.call)} to win ${commas(view.pot + legal.call)} needs ${potOddsPct}% equity.${eqText}`
		);
		if (drawParts.length) {
			principles.push(
				`You also hold ${drawParts.join(' and ')} with ${view.street === FLOP ? 'two cards' : 'one card'} to come.`
			);
		} else if (view.street === RIVER) {
			principles.push(
				'On the river there are no cards left to come — compare your bluff-catcher’s chance of beating value + bluffs against your pot odds.'
			);
		}
	} else {
		const halfPot = Math.max(big, Math.round(view.pot * 0.5));
		const threeQuarter = Math.max(big, Math.round(view.pot * 0.75));
		if (equityPct !== null && equityPct >= 75) {
			principles.push(
				`Strong made hand (${equityPct}% raw strength): betting 50%–75% pot (${commas(halfPot)}–${commas(threeQuarter)}) builds the pot for value and charges draws.`
			);
		} else if (drawParts.length) {
			principles.push(
				`You hold ${drawParts.join(' and ')} — a natural semi-bluff candidate or free-card check depending on position.`
			);
		} else {
			principles.push(
				`Medium or marginal hand (${equityPct ?? 0}% raw strength) in ${position}: checking often controls the pot and protects your showdown value.`
			);
		}
	}
	return principles;
}

// ---- Action comparison / verdict ----

function actionFamily(kind: ActionKind): 'fold' | 'passive' | 'aggressive' {
	if (kind === 'fold') return 'fold';
	if (kind === 'check' || kind === 'call') return 'passive';
	return 'aggressive';
}

function buildVerdict(
	view: SeatView,
	chosen: { action: ActionKind; amount: number | null },
	bot: p.CoachBotMix | null,
	potOddsPct: number | null,
	equityPct: number | null
): p.CoachVerdict {
	const legal = view.legal!;
	const label = formatCoachAction(chosen.action, chosen.amount, legal);

	// 1. Compare directly against RiverMind Hard's strategy mix when available.
	if (bot !== null && bot.actions.length > 0) {
		const chosenFam = actionFamily(chosen.action);
		let familyProb = 0;
		for (const a of bot.actions) {
			if (actionFamily(a.action) === chosenFam) familyProb += a.probability;
		}
		familyProb = Math.min(1, Math.round(familyProb * 1000) / 1000);

		const top = [...bot.actions].sort((a, b) => b.probability - a.probability)[0];
		const topPct = Math.round(top.probability * 100);
		const famPct = Math.round(familyProb * 100);

		let rating: p.CoachRating;
		let summary: string;
		if (familyProb >= 0.35 || (familyProb >= 0.22 && actionFamily(top.action) === chosenFam)) {
			rating = 'solid';
			summary = `Matches RiverMind Hard’s primary line (${topPct}% ${top.label}).`;
		} else if (familyProb >= 0.1) {
			rating = 'mixed';
			summary = `RiverMind Hard mixes this action (${famPct}%), preferring ${top.label} (${topPct}%).`;
		} else {
			rating = 'unusual';
			summary = `RiverMind Hard rarely plays this line (${famPct}%); it usually chooses ${top.label} (${topPct}%).`;
		}
		return {
			action: chosen.action,
			amount: chosen.amount,
			label,
			rating,
			summary,
			chosen_probability: familyProb
		};
	}

	// 2. Fallback when no trained champion is loaded on this server: basic-strategy heuristic alignment.
	const hole = view.holeCards!;
	const rating = fundamentalRating(view, hole, chosen, potOddsPct, equityPct);
	const summary =
		rating === 'solid'
			? `Aligns with basic-strategy fundamentals for this spot (no trained champion is loaded on this server).`
			: rating === 'mixed'
				? `Playable alternative under basic strategy depending on opponent tendencies (no trained champion is loaded).`
				: `Unusual under basic-strategy fundamentals — check position, sizing and pot odds above.`;
	return {
		action: chosen.action,
		amount: chosen.amount,
		label,
		rating,
		summary,
		chosen_probability: null
	};
}

function fundamentalRating(
	view: SeatView,
	hole: HoleCards,
	chosen: { action: ActionKind; amount: number | null },
	potOddsPct: number | null,
	equityPct: number | null
): p.CoachRating {
	const legal = view.legal!;
	if (view.street === RIVER && unbeatable(hole, view.board) && chosen.action === 'fold') {
		return 'unusual';
	}
	if (legal.canCheck && chosen.action === 'fold') return 'unusual';

	if (view.street === PREFLOP) {
		const score = chenScore(hole);
		const fam = actionFamily(chosen.action);
		const raises = streetActions(view).filter((a) => a.kind === 'bet' || a.kind === 'raise').length;
		if (raises === 0) {
			if (score >= 10)
				return fam === 'aggressive' ? 'solid' : fam === 'passive' ? 'mixed' : 'unusual';
			if (score >= 7) return fam === 'aggressive' ? 'solid' : 'mixed';
			return fam === 'fold' || (legal.canCheck && fam === 'passive') ? 'solid' : 'mixed';
		}
		if (score >= 12) return fam === 'fold' ? 'unusual' : 'solid';
		if (score <= 5) return fam === 'fold' ? 'solid' : 'unusual';
		return fam === 'passive' ? 'solid' : 'mixed';
	}

	const eq = equityPct ?? 50;
	const odds = potOddsPct ?? 0;
	const fam = actionFamily(chosen.action);
	if (legal.call > 0) {
		if (eq >= odds + 15) return fam === 'fold' ? 'unusual' : 'solid';
		if (eq + 12 < odds) return fam === 'fold' ? 'solid' : 'mixed';
		return 'mixed';
	}
	if (eq >= 75) return fam === 'aggressive' ? 'solid' : 'mixed';
	return fam === 'passive' ? 'solid' : 'mixed';
}

// ---- Public API ----

export interface AnalyzeOptions {
	actionIndex?: number | null;
	chosen?: { action: ActionKind; amount: number | null } | null;
}

/**
 * Analyze one decision from `view` alone (strictly viewer hole cards + public state).
 * Never accepts or reads opponent hole cards or the undealt deck.
 */
export function analyzeDecision(
	view: SeatView,
	hard: ChampionPolicy | null,
	options: AnalyzeOptions = {}
): p.CoachAdvice {
	if (view.legal === null || view.holeCards === null) {
		throw new Error('cannot coach a view where the seat has no legal decision');
	}
	const legal = view.legal;
	const hole = view.holeCards;
	const position = positionName(view);
	const effBb = effectiveDepthBb(view);
	const potOddsPct =
		legal.call > 0 ? round1((legal.call / Math.max(1, view.pot + legal.call)) * 100) : null;
	const equityPct = view.board.length >= 3 ? round1(handStrength(hole, view.board) * 100) : null;
	const handLabel =
		view.board.length >= 3
			? nameHand([...hole, ...view.board].map(toProtoCard)).name
			: preflopHandCode(hole);
	const principles = buildPrinciples(view, position, effBb, potOddsPct, equityPct);
	const bot = inspectChampion(hard, view);
	const advice: p.CoachAdvice = {
		action_index: options.actionIndex ?? null,
		street: STREET_LABELS[view.street],
		position,
		effective_bb: effBb,
		pot: view.pot,
		to_call: legal.call,
		pot_odds_pct: potOddsPct,
		equity_pct: equityPct,
		hand_label: handLabel,
		principles,
		bot
	};
	if (options.chosen) {
		advice.verdict = buildVerdict(view, options.chosen, bot, potOddsPct, equityPct);
	}
	return advice;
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

/**
 * Analyze all of `viewerSeat`'s decisions in a finished hand record (or a single
 * decision when `onlyAction` is given). Every analysis runs strictly on `seatView`,
 * so opponent hole cards and undealt deck cards never influence the result.
 */
export function analyzeHandRecord(
	record: Record<string, unknown>,
	viewerSeat: number,
	hard: ChampionPolicy | null,
	onlyAction: number | null = null
): { canReplayFromHere: boolean; decisions: p.CoachAdvice[] } {
	const history = historyFromDict(record);
	let current = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	const dealtCount = current.dealtIn.filter(Boolean).length;
	const decisions: p.CoachAdvice[] = [];

	for (let i = 0; i < history.actions.length; i++) {
		const act = history.actions[i];
		const actingSeat = current.toAct;
		if (actingSeat === viewerSeat && (onlyAction === null || onlyAction === i)) {
			const view = seatView(current, viewerSeat);
			decisions.push(
				analyzeDecision(view, hard, {
					actionIndex: i,
					chosen: { action: act.kind, amount: act.amount ?? null }
				})
			);
			if (decisions.length >= MAX_HAND_DECISIONS) break;
		}
		current = apply(current, act);
		if (isOver(current)) break;
	}

	return {
		canReplayFromHere: dealtCount === 2,
		decisions
	};
}
