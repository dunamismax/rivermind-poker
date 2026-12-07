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
import {
	nativeBot,
	nativeLifelike,
	type BotHandle,
	type IcmDecisionMeta,
	type LifelikeHandle,
	type NativeBot,
	type NativeLifelike,
	type TournamentContext
} from './native.ts';
import type { TablePersonaRoster } from './personas.ts';
import type { BotRandom } from './policies.ts';
import {
	serializeSessionSnapshot,
	type NativeSessionSnapshot,
	type ReadonlyTableSession
} from './session-tracker.ts';

/** Protocol bot kind for `RiverMind Lifelike` (D-35). */
export const LIFELIKE = 'lifelike';
/** Recommended operating KL-regularization parameter from `docs/evaluations/pikl-lifelike-pareto.md`. */
export const RECOMMENDED_TAU = 0.5;
export { serializeSessionSnapshot, type NativeSessionSnapshot };

export interface LifelikeBundles {
	readonly heads: string;
	readonly multi?: string;
	readonly nine?: string;
	/** The six-seat bundle a legacy `nine` early table builds on, when it is not `multi` (D-38). */
	readonly nineBase?: string;
	readonly tau?: number;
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
	readonly icm?: IcmDecisionMeta | null;
}

type LifelikeBackend =
	| { readonly mode: 'unified'; readonly addon: NativeBot; readonly handle: BotHandle }
	| { readonly mode: 'legacy'; readonly addon: NativeLifelike; readonly handle: LifelikeHandle };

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
	lastIcm: IcmDecisionMeta | null = null;
	private readonly backend: LifelikeBackend;
	private readonly session: ReadonlyTableSession | null;
	private readonly personas: TablePersonaRoster | null;

	constructor(
		bundles: LifelikeBundles,
		options: {
			addon?: NativeLifelike;
			nativeBot?: NativeBot | null;
			session?: ReadonlyTableSession | null;
			personas?: TablePersonaRoster | null;
		} = {}
	) {
		this.bundles = bundles;
		this.session = options.session ?? null;
		this.personas = options.personas ?? null;
		const unifiedAddon =
			options.nativeBot !== undefined
				? options.nativeBot
				: options.addon === undefined
					? nativeBot()
					: null;
		if (unifiedAddon !== null) {
			const handle = unifiedAddon.botOpen(
				JSON.stringify({
					kind: LIFELIKE,
					heads: bundles.heads,
					...(bundles.multi ? { multi: bundles.multi } : {}),
					...(bundles.nine ? { nine: bundles.nine } : {}),
					...(bundles.nineBase ? { nineBase: bundles.nineBase } : {}),
					tau: bundles.tau ?? RECOMMENDED_TAU
				})
			);
			this.backend = { mode: 'unified', addon: unifiedAddon, handle };
			const described = JSON.parse(unifiedAddon.botDescribe(handle)) as {
				tau: number;
				seats: number[];
			};
			this.tau = described.tau;
			this.seats = described.seats;
		} else {
			const addon = options.addon ?? nativeLifelike();
			if (addon === null) {
				throw new Error('RiverMind Lifelike needs the Rust addon (RIVERMIND_NATIVE)');
			}
			const handle = addon.lifelikeOpen(
				JSON.stringify({
					heads: bundles.heads,
					...(bundles.multi ? { multi: bundles.multi } : {}),
					...(bundles.nine ? { nine: bundles.nine } : {}),
					...(bundles.nineBase ? { nineBase: bundles.nineBase } : {}),
					tau: bundles.tau ?? RECOMMENDED_TAU
				})
			);
			this.backend = { mode: 'legacy', addon, handle };
			const described = JSON.parse(addon.lifelikeDescribe(handle)) as {
				tau: number;
				seats: number[];
			};
			this.tau = described.tau;
			this.seats = described.seats;
		}
	}

	/** Whether this policy routes through the unified Rust `ServedBot` (`botAct`, P17.1). */
	get unified(): boolean {
		return this.backend.mode === 'unified';
	}

	describe(): { tau: number; seats: number[] } {
		const raw =
			this.backend.mode === 'unified'
				? this.backend.addon.botDescribe(this.backend.handle)
				: this.backend.addon.lifelikeDescribe(this.backend.handle);
		const parsed = JSON.parse(raw) as { tau: number; seats: number[] };
		return { tau: parsed.tau, seats: parsed.seats };
	}

	newHand(): void {
		if (this.backend.mode === 'unified') {
			this.backend.addon.botNewHand(this.backend.handle);
		} else {
			this.backend.addon.lifelikeNewHand(this.backend.handle);
		}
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

	private async decide(
		view: SeatView,
		rng: BotRandom,
		tournament?: TournamentContext | null
	): Promise<Action> {
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Lifelike draws from a PythonRandom');
		}
		const before = rng.getState();
		const archetype = this.personas?.personaForSeat(view.seat)?.archetypeIndex ?? null;
		const session = this.session ? serializeSessionSnapshot(this.session, view) : null;
		const payload: Record<string, unknown> = { view, rng: before, archetype, session };
		if (tournament) payload.tournament = tournament;
		const request = JSON.stringify(payload);
		const raw =
			this.backend.mode === 'unified'
				? await this.backend.addon.botAct(this.backend.handle, request)
				: await this.backend.addon.lifelikeAct(this.backend.handle, request);
		const answer = JSON.parse(raw) as Answer;
		const after = rng.getState();
		if (after.every((word, i) => word === before[i])) rng.setState(answer.rng);
		this.stats = answer.stats;
		this.lastProbabilities = answer.probabilities;
		this.lastEntropy = answer.entropy;
		this.lastActionCount = answer.actionCount;
		this.lastSeconds = answer.seconds;
		this.lastIcm = answer.icm ?? null;
		return Action.of(answer.action.kind, answer.action.amount);
	}

	act(view: SeatView, rng: BotRandom): Promise<Action> {
		return this.decide(view, rng, null);
	}

	actTournament(view: SeatView, rng: BotRandom, tournament: TournamentContext): Promise<Action> {
		return this.decide(view, rng, tournament);
	}
}

/** Shared server-level `RiverMind Lifelike` factory; creates an isolated per-table policy via `forTable`. */
export class LifelikePolicy {
	readonly name = LIFELIKE;
	readonly bundles: LifelikeBundles;
	readonly seats: number[];
	readonly tau: number;
	private readonly addon: NativeLifelike | undefined;
	private readonly unifiedAddon: NativeBot | null | undefined;
	private readonly shared: TableLifelikePolicy;

	constructor(
		bundles: LifelikeBundles,
		options: { addon?: NativeLifelike; nativeBot?: NativeBot | null } = {}
	) {
		this.addon = options.addon;
		this.unifiedAddon = options.nativeBot;
		this.bundles = bundles;
		this.shared = new TableLifelikePolicy(bundles, {
			addon: options.addon,
			nativeBot: options.nativeBot
		});
		this.seats = [...this.shared.seats];
		this.tau = this.shared.tau;
	}

	get unified(): boolean {
		return this.shared.unified;
	}

	act(view: SeatView, rng: BotRandom): Promise<Action> {
		return this.shared.act(view, rng);
	}

	actTournament(view: SeatView, rng: BotRandom, tournament: TournamentContext): Promise<Action> {
		return this.shared.actTournament(view, rng, tournament);
	}

	lastDecision(): BotThinkContext | null {
		return this.shared.lastDecision();
	}

	forTable(session?: ReadonlyTableSession, personas?: TablePersonaRoster): TableLifelikePolicy {
		return new TableLifelikePolicy(this.bundles, {
			addon: this.addon,
			nativeBot: this.unifiedAddon,
			session: session ?? null,
			personas: personas ?? null
		});
	}
}
