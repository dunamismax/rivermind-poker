// `RiverMind Lifelike` (`piKL`, P10.3, P10.4, D-35), played by the Rust core
// through the Node addon (`crates/rivermind-core/src/pikl.rs`, `serve.rs`,
// `crates/rivermind-node`).
//
// Shares the process-wide memory-mapped champion bundles (`v1` or `v2` across
// 2-9 seats) and the embedded CC-BY-4.0 PHH human behavioral prior
// (`pi-human-v1.json`, zero site hands) inside Rust, while receiving each
// table's strictly in-memory `TableSessionTracker` snapshot and per-seat
// cardroom persona archetype (`0..=5`) at decision time and returning exact
// legal-action probabilities and Shannon entropy for `pace.ts`.

import { Action, type ActionKind } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import type { BotThinkContext } from '../table/pace.ts';
import type { Stats } from './blueprint.ts';
import { PythonRandom } from './mt.ts';
import { nativeLifelike, type LifelikeHandle, type NativeLifelike } from './native.ts';
import type { TablePersonaRoster } from './personas.ts';
import type { BotRandom } from './policies.ts';
import type { ReadonlyTableSession } from './session-tracker.ts';

/** Protocol bot kind for `RiverMind Lifelike` (D-35). */
export const LIFELIKE = 'lifelike';
/** Recommended operating KL-regularization parameter from `docs/evaluations/pikl-lifelike-pareto.md`. */
export const RECOMMENDED_TAU = 0.5;

export interface LifelikeBundles {
	readonly heads: string;
	readonly multi?: string;
	readonly nine?: string;
	readonly tau?: number;
}

interface NativeOpponentRead {
	readonly seat: number;
	readonly hands_observed: number;
	readonly vpip: number;
	readonly vpip_confidence: number;
	readonly pfr: number;
	readonly pfr_confidence: number;
	readonly three_bet: number;
	readonly three_bet_confidence: number;
	readonly fold_to_cbet: number;
	readonly fold_to_cbet_confidence: number;
	readonly open_shove_rate: number;
	readonly open_shove_confidence: number;
	readonly consecutive_open_shoves: number;
	readonly rolling_open_shoves: number;
	readonly rolling_open_shove_opps: number;
	readonly recent_preflop_all_ins: number;
	readonly recent_shown_bluffs: number;
}

export interface NativeSessionSnapshot {
	readonly seat_count: number;
	readonly seats: NativeOpponentRead[];
}

interface Answer {
	readonly action: { readonly kind: ActionKind; readonly amount: number | null };
	readonly rng: number[];
	readonly probabilities: number[];
	readonly entropy: number;
	readonly actionCount: number;
	readonly klToHuman: number;
	readonly stats: Stats;
	readonly seconds: number;
}

/**
 * Convert a strictly in-memory `TableSessionTracker` into the compact JSON
 * `TableSessionSnapshot` expected by `crates/rivermind-core/src/pikl.rs`.
 * Includes the current hand's public actions via `readWithCurrentHand`.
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
			fold_to_cbet: r.foldToCbet.estimate,
			fold_to_cbet_confidence: r.foldToCbet.confidence,
			open_shove_rate: r.openShove.estimate,
			open_shove_confidence: r.openShove.confidence,
			consecutive_open_shoves: r.consecutiveOpenShoves,
			rolling_open_shoves: r.rollingOpenShoves,
			rolling_open_shove_opps: r.rollingOpenShoveOpps,
			recent_preflop_all_ins: r.recentPreflopAllIns,
			recent_shown_bluffs: r.recentShownBluffs
		});
	}
	return { seat_count: session.seatCount, seats };
}

/** One table's `RiverMind Lifelike` policy, bound to that table's in-memory session & persona roster. */
export class TableLifelikePolicy {
	readonly name = LIFELIKE;
	readonly bundles: LifelikeBundles;
	readonly seats: number[];
	readonly tau: number;
	stats: Stats = {};
	lastProbabilities: number[] | null = null;
	lastEntropy: number | null = null;
	lastActionCount = 0;
	lastSeconds = 0;
	private readonly addon: NativeLifelike;
	private readonly bot: LifelikeHandle;
	private readonly session: ReadonlyTableSession | null;
	private readonly personas: TablePersonaRoster | null;

	constructor(
		bundles: LifelikeBundles,
		options: {
			addon?: NativeLifelike;
			session?: ReadonlyTableSession | null;
			personas?: TablePersonaRoster | null;
		} = {}
	) {
		const addon = options.addon ?? nativeLifelike();
		if (addon === null) {
			throw new Error('RiverMind Lifelike needs the Rust addon (RIVERMIND_NATIVE)');
		}
		this.addon = addon;
		this.bundles = bundles;
		this.session = options.session ?? null;
		this.personas = options.personas ?? null;
		this.bot = addon.lifelikeOpen(
			JSON.stringify({
				heads: bundles.heads,
				...(bundles.multi ? { multi: bundles.multi } : {}),
				...(bundles.nine ? { nine: bundles.nine } : {}),
				tau: bundles.tau ?? RECOMMENDED_TAU
			})
		);
		const described = JSON.parse(addon.lifelikeDescribe(this.bot)) as {
			tau: number;
			seats: number[];
		};
		this.tau = described.tau;
		this.seats = described.seats;
	}

	describe(): { tau: number; seats: number[] } {
		return JSON.parse(this.addon.lifelikeDescribe(this.bot)) as { tau: number; seats: number[] };
	}

	newHand(): void {
		this.addon.lifelikeNewHand(this.bot);
	}

	/** Decision entropy and legal-action probabilities for natural pacing (`pace.ts`). */
	lastDecision(): BotThinkContext | null {
		if (this.lastProbabilities === null || this.lastEntropy === null) return null;
		return {
			entropy: this.lastEntropy,
			actionCount: Math.max(1, this.lastActionCount),
			probabilities: this.lastProbabilities
		};
	}

	async act(view: SeatView, rng: BotRandom): Promise<Action> {
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Lifelike draws from a PythonRandom');
		}
		const before = rng.getState();
		const archetype = this.personas?.personaForSeat(view.seat)?.archetypeIndex ?? null;
		const session = this.session ? serializeSessionSnapshot(this.session, view) : null;
		const request = JSON.stringify({ view, rng: before, archetype, session });
		const answer = JSON.parse(await this.addon.lifelikeAct(this.bot, request)) as Answer;
		const after = rng.getState();
		if (after.every((word, i) => word === before[i])) rng.setState(answer.rng);
		this.stats = answer.stats;
		this.lastProbabilities = answer.probabilities;
		this.lastEntropy = answer.entropy;
		this.lastActionCount = answer.actionCount;
		this.lastSeconds = answer.seconds;
		return Action.of(answer.action.kind, answer.action.amount);
	}
}

/** Shared server-level `RiverMind Lifelike` factory; creates an isolated per-table policy via `forTable`. */
export class LifelikePolicy {
	readonly name = LIFELIKE;
	readonly bundles: LifelikeBundles;
	readonly seats: number[];
	readonly tau: number;
	private readonly addon: NativeLifelike;
	private readonly shared: TableLifelikePolicy;

	constructor(bundles: LifelikeBundles, options: { addon?: NativeLifelike } = {}) {
		const addon = options.addon ?? nativeLifelike();
		if (addon === null) {
			throw new Error('RiverMind Lifelike needs the Rust addon (RIVERMIND_NATIVE)');
		}
		this.addon = addon;
		this.bundles = bundles;
		this.shared = new TableLifelikePolicy(bundles, { addon });
		this.seats = [...this.shared.seats];
		this.tau = this.shared.tau;
	}

	act(view: SeatView, rng: BotRandom): Promise<Action> {
		return this.shared.act(view, rng);
	}

	lastDecision(): BotThinkContext | null {
		return this.shared.lastDecision();
	}

	forTable(session?: ReadonlyTableSession, personas?: TablePersonaRoster): TableLifelikePolicy {
		return new TableLifelikePolicy(this.bundles, {
			addon: this.addon,
			session: session ?? null,
			personas: personas ?? null
		});
	}
}
