// Differential replay harness for the Node-to-Rust (`rivermind-node`) bot
// wrappers (P4B.6, P17.1, D-32(4)): replays lines from Rust's `bots-reference`
// through the live TypeScript wrappers (`NativeSimpleBotPolicy`,
// `NativeTournamentBot`, `SearchPolicy`) and compares hand records, action
// probabilities, medium choices, and stats.

import { dumps, handRecord, historyFromDict, type Json } from '../engine/history.ts';
import { apply, isOver, startHand, type Action, type HandState } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import {
	CallingStationPolicy,
	HeuristicPolicy,
	HeuristicV1Policy,
	MinBetPolicy,
	RandomPolicy,
	ShovePolicy,
	type NativeTournamentBot
} from './champions.ts';
import { requireNativeBot, type NativeBot } from './native.ts';
import { PythonRandom, type BotRandom, type Policy, type Stats } from './rng.ts';

const MAX_ACTIONS = 4_000;

export function simpleBots(addon: NativeBot = requireNativeBot()): Record<string, Policy> {
	return {
		random: new RandomPolicy(addon),
		calling_station: new CallingStationPolicy(addon),
		heuristic: new HeuristicPolicy(addon),
		heuristic_v1: new HeuristicV1Policy(addon),
		min_bettor: new MinBetPolicy(addon),
		shover: new ShovePolicy(addon)
	};
}

/** Play a hand to the end, each seat's bot drawing from the one `rng`. */
export async function play(
	state: HandState,
	seats: readonly string[],
	bots: Record<string, Policy>,
	rng: BotRandom,
	onAct?: (policy: Policy) => void
): Promise<HandState> {
	let steps = 0;
	while (!isOver(state)) {
		const seat = state.toAct as number;
		const policy = bots[seats[seat]];
		if (!policy) throw new Error(`no bot named ${seats[seat]}`);
		const action = await policy.act(seatView(state, seat), rng);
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
	/** The record the served bots produced. */
	readonly record: string;
	readonly probabilities: (number[] | null)[];
	readonly stats: Stats;
}

/** A trained or searching bot wrapper as the replay reads it. */
export interface AsyncTrainedPolicy {
	readonly stats: Stats;
	lastProbabilities: number[] | null;
	lastStrong?: boolean | null;
	newHand(): void;
	act(view: ReturnType<typeof seatView>, rng: PythonRandom): Promise<Action>;
}

/** Wrap a `NativeTournamentBot` as an `AsyncTrainedPolicy` + `Policy`. */
export function asTrainedPolicy(
	name: string,
	bot: NativeTournamentBot
): AsyncTrainedPolicy & Policy {
	return {
		name,
		get stats() {
			return bot.stats;
		},
		get lastProbabilities() {
			return bot.lastProbabilities;
		},
		set lastProbabilities(v: number[] | null) {
			bot.lastProbabilities = v;
		},
		get lastStrong() {
			return bot.lastStrong;
		},
		newHand() {
			bot.newHand();
		},
		async act(view, rng = new PythonRandom(0n)) {
			const action = await bot.act(view, rng, null);
			if (action === null) throw new Error(`native bot ${name} is unavailable`);
			return action;
		}
	};
}

const sortedStats = (stats: Stats): Stats =>
	Object.fromEntries(Object.entries(stats).sort(([a], [b]) => (a < b ? -1 : 1)));

/** Play the deal of one reference line with the served bots. */
export async function replayLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	blueprint?: AsyncTrainedPolicy & Policy
): Promise<LineResult> {
	const history = historyFromDict(record);
	const probabilities: (number[] | null)[] = [];
	blueprint?.newHand();
	const final = await play(
		startHand(history.config, history.startingStacks, history.button, { deck: history.deck }),
		meta.bots,
		bots,
		new PythonRandom(BigInt(meta.seed)),
		(policy) => {
			if (policy === blueprint) probabilities.push(blueprint.lastProbabilities);
		}
	);
	return {
		record: dumps(handRecord(final)),
		probabilities,
		stats: blueprint ? sortedStats(blueprint.stats) : {}
	};
}

export interface MediumLineResult extends LineResult {
	/** Which bot RiverMind Medium chose at each of its decisions. */
	readonly strong: (boolean | null)[];
}

/** Play the deal of one `bots-reference medium` line through Rust `ServedBot`. */
export async function replayMediumLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	mixed: AsyncTrainedPolicy & Policy,
	blueprint: AsyncTrainedPolicy & Policy
): Promise<MediumLineResult> {
	const history = historyFromDict(record);
	const probabilities: (number[] | null)[] = [];
	const strong: (boolean | null)[] = [];
	mixed.newHand();
	blueprint.newHand();
	const final = await play(
		startHand(history.config, history.startingStacks, history.button, { deck: history.deck }),
		meta.bots,
		bots,
		new PythonRandom(BigInt(meta.seed)),
		(policy) => {
			if (policy !== mixed) return;
			const isStrong = mixed.lastStrong ?? null;
			strong.push(isStrong);
			probabilities.push(isStrong ? mixed.lastProbabilities : null);
		}
	);
	return {
		record: dumps(handRecord(final)),
		probabilities,
		strong,
		stats: sortedStats(mixed.stats)
	};
}

/** Play the deal of one `bots-reference search` line (P5.8) through `SearchPolicy`. */
export async function replaySearchLine(
	meta: LineMeta,
	record: Json,
	bots: Record<string, Policy>,
	search: AsyncTrainedPolicy,
	blueprint: AsyncTrainedPolicy & Policy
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
			action = await policy.act(view, rng);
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
