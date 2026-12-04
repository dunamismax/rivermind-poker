// The TypeScript side of the bots' differential tests (P4B.6): replays the
// lines the Rust core's `bots-reference` writes (P9.3c) and reports the first
// difference. scripts/bots-parity.ts drives it.

import { dumps, handRecord, historyFromDict, type Json } from '../engine/history.ts';
import { apply, isOver, startHand, type Action, type HandState } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import type { Stats } from './blueprint.ts';
import { STREETS, type CardTables } from './bundle.ts';
import type { CoherentMediumPolicy } from './levels.ts';
import { PythonRandom } from './mt.ts';
import {
	CallingStationPolicy,
	HeuristicPolicy,
	HeuristicV1Policy,
	MinBetPolicy,
	RandomPolicy,
	ShovePolicy,
	type BotRandom,
	type Policy
} from './policies.ts';
import { createHash } from 'node:crypto';

const MAX_ACTIONS = 4_000;

export function simpleBots(): Record<string, Policy> {
	return {
		random: new RandomPolicy(),
		calling_station: new CallingStationPolicy(),
		heuristic: new HeuristicPolicy(),
		heuristic_v1: new HeuristicV1Policy(),
		min_bettor: new MinBetPolicy(),
		shover: new ShovePolicy()
	};
}

/** Play a hand to the end, each seat's bot drawing from the one `rng`. */
export function play(
	state: HandState,
	seats: readonly string[],
	bots: Record<string, Policy>,
	rng: BotRandom,
	onAct?: (policy: Policy) => void
): HandState {
	let steps = 0;
	while (!isOver(state)) {
		const seat = state.toAct as number;
		const policy = bots[seats[seat]];
		if (!policy) throw new Error(`no bot named ${seats[seat]}`);
		const action = policy.act(seatView(state, seat), rng);
		onAct?.(policy);
		state = apply(state, action);
		if (++steps > MAX_ACTIONS) throw new Error('the hand did not end');
	}
	return state;
}

interface LineMeta {
	readonly bots: string[];
	readonly seed: string;
	readonly probabilities?: (number[] | null)[];
	readonly stats?: Stats;
}

export interface LineResult {
	/** The record the TypeScript bots produced. */
	readonly record: string;
	readonly probabilities: (number[] | null)[];
	readonly stats: Stats;
}

/** A blueprint policy of either table size, as the replay reads it. */
export interface TrainedPolicy extends Policy {
	readonly stats: Stats;
	lastProbabilities: number[] | null;
	newHand(): void;
}

/** Play the deal of one reference line with the TypeScript bots. */
export function replayLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	blueprint?: TrainedPolicy
): LineResult {
	const history = historyFromDict(record);
	const probabilities: (number[] | null)[] = [];
	blueprint?.newHand();
	const final = play(
		startHand(history.config, history.startingStacks, history.button, { deck: history.deck }),
		meta.bots,
		bots,
		new PythonRandom(BigInt(meta.seed)),
		(policy) => {
			if (policy === blueprint) probabilities.push(blueprint.lastProbabilities);
		}
	);
	const stats = blueprint
		? Object.fromEntries(Object.entries(blueprint.stats).sort(([a], [b]) => (a < b ? -1 : 1)))
		: {};
	return { record: dumps(handRecord(final)), probabilities, stats };
}

const sortedStats = (stats: Stats): Stats =>
	Object.fromEntries(Object.entries(stats).sort(([a], [b]) => (a < b ? -1 : 1)));

export interface MediumLineResult extends LineResult {
	/** Which bot RiverMind Medium chose at each of its decisions. */
	readonly strong: (boolean | null)[];
}

/**
 * Play the deal of one `bots-reference medium` line: RiverMind Medium (`mixed`,
 * whose strong bot is `champion`) against the line's other bot, which may be
 * `blueprint`, a second copy of the champion, or Medium itself.
 */
export function replayMediumLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	mixed: CoherentMediumPolicy,
	champion: TrainedPolicy,
	blueprint: TrainedPolicy
): MediumLineResult {
	const history = historyFromDict(record);
	const probabilities: (number[] | null)[] = [];
	const strong: (boolean | null)[] = [];
	mixed.newHand();
	blueprint.newHand();
	const final = play(
		startHand(history.config, history.startingStacks, history.button, { deck: history.deck }),
		meta.bots,
		bots,
		new PythonRandom(BigInt(meta.seed)),
		(policy) => {
			if (policy !== mixed) return;
			strong.push(mixed.lastStrong);
			probabilities.push(mixed.lastStrong ? champion.lastProbabilities : null);
		}
	);
	return {
		record: dumps(handRecord(final)),
		probabilities,
		strong,
		stats: sortedStats(mixed.stats)
	};
}

/** A searching bot as the replay reads it (`search.ts`, played by the Rust addon). */
export interface AsyncTrainedPolicy {
	readonly stats: Stats;
	lastProbabilities: number[] | null;
	newHand(): void;
	act(view: ReturnType<typeof seatView>, rng: PythonRandom): Promise<Action>;
}

/**
 * Play the deal of one `bots-reference search` line (P5.8): the searching
 * bot, `search`, against the line's other bot, the blueprint (`blueprint`) or
 * a simple one, every seat drawing from the line's one generator.
 */
export async function replaySearchLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	search: AsyncTrainedPolicy,
	blueprint: TrainedPolicy
): Promise<LineResult> {
	const history = historyFromDict(record);
	const probabilities: (number[] | null)[] = [];
	search.newHand();
	blueprint.newHand();
	const rng = new PythonRandom(BigInt(meta.seed));
	let state = startHand(history.config, history.startingStacks, history.button, {
		deck: history.deck
	});
	let steps = 0;
	while (!isOver(state)) {
		const seat = state.toAct as number;
		const name = meta.bots[seat];
		const view = seatView(state, seat);
		let action: Action;
		if (name === 'search') {
			action = await search.act(view, rng);
			probabilities.push(search.lastProbabilities);
		} else {
			const policy = name === 'blueprint' ? blueprint : bots[name];
			if (!policy) throw new Error(`no bot named ${name}`);
			action = policy.act(view, rng);
		}
		state = apply(state, action);
		if (++steps > MAX_ACTIONS) throw new Error('the hand did not end');
	}
	return { record: dumps(handRecord(state)), probabilities, stats: sortedStats(search.stats) };
}

/** The largest difference between two lists of probability vectors, or null if their shapes differ. */
export function largestDifference(
	a: readonly (readonly number[] | null)[],
	b: readonly (readonly number[] | null)[]
): number | null {
	if (a.length !== b.length) return null;
	let most = 0;
	for (let i = 0; i < a.length; i++) {
		const x = a[i];
		const y = b[i];
		if (x === null || y === null) {
			if (x !== y) return null;
			continue;
		}
		if (x.length !== y.length) return null;
		for (let j = 0; j < x.length; j++) most = Math.max(most, Math.abs(x[j] - y[j]));
	}
	return most;
}

// Card buckets

/** Boards drawn as the bots' reference draws them (`bundle.rs`) (SplitMix32). */
export function* sampleBoards(size: number, count: number, seed: number): Generator<number[]> {
	let state = seed >>> 0;
	const next = () => {
		state = (state + 0x9e3779b9) >>> 0;
		let z = state;
		z = Math.imul(z ^ (z >>> 16), 0x21f0aaad);
		z = Math.imul(z ^ (z >>> 15), 0x735a2d97);
		return (z ^ (z >>> 15)) >>> 0;
	};
	for (let i = 0; i < count; i++) {
		const board: number[] = [];
		while (board.length < size) {
			const c = next() % 52;
			if (!board.includes(c)) board.push(c);
		}
		yield board;
	}
}

/** The bucket digests of `differential.bucket_report`, through `CardTables.bucket`. */
export function bucketReport(tables: CardTables, count: number, seed: number) {
	const pairs: [number, number][] = [];
	for (let b = 1; b < 52; b++) for (let a = 0; a < b; a++) pairs.push([a, b]);
	const report: Record<string, { boards: number; sha256: string }> = {};
	const pre = new Uint16Array(1326);
	pairs.forEach(([a, b], i) => (pre[i] = tables.bucket([a, b])));
	report.preflop = { boards: 1, sha256: createHash('sha256').update(pre).digest('hex') };
	STREETS.forEach((street, k) => {
		const size = 3 + k;
		const hash = createHash('sha256');
		const values = new Uint16Array(1326);
		for (const board of sampleBoards(size, count, seed + size)) {
			pairs.forEach(([a, b], i) => {
				values[i] = board.includes(a) || board.includes(b) ? 0xffff : tables.bucket([a, b], board);
			});
			hash.update(values);
		}
		report[street] = { boards: count, sha256: hash.digest('hex') };
	});
	return report;
}
