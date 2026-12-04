// Cardroom personas and display-name roster for RiverMind Lifelike (P10.3, P10.4, D-35).
//
// Aligns 1:1 with P10.1's 6 clustered human style archetypes in
// `crates/rivermind-core/src/human_prior.rs` and `docs/evaluations/phh-human-prior.md`:
//   0: tag_regular         ("TAG Regular")
//   1: lag_action          ("LAG Action")
//   2: tricky_trap         ("Tricky/Trap")
//   3: gritty_hero_caller  ("Gritty Hero-Caller")
//   4: tight_passive       ("Tight-Passive")
//   5: loose_splashy       ("Loose-Splashy")
//
// Display names are strictly <= 8 ASCII letters so they fit phone pods cleanly
// beside the honest `Bot` label every bot seat always wears (D-7).
//
// Persona assignment is deterministic from a table seed (independent of deck
// and bot RNGs so `pnpm bots:parity` and seeded deals are never perturbed),
// maximizes archetype diversity across 2-9 seats, never duplicates a display
// name at a table, and holds each seat's persona coherently for its whole
// session.

import { createHash } from 'node:crypto';

/** Canonical archetype IDs matching `Archetype::name()` in `crates/rivermind-core/src/human_prior.rs`. */
export type ArchetypeId =
	| 'tag_regular'
	| 'lag_action'
	| 'tricky_trap'
	| 'gritty_hero_caller'
	| 'tight_passive'
	| 'loose_splashy';

/** Reference macro profile stats from P10.1 (`docs/evaluations/phh-human-prior.md`). */
export interface ArchetypeReferenceStats {
	readonly vpip: number;
	readonly pfr: number;
	readonly limp: number;
	readonly threeBet: number;
	readonly cbet: number;
	readonly wtsd: number;
	readonly aggressionFactor: number;
}

/** Static definition of one P10.1 human cardroom archetype and its name roster. */
export interface ArchetypeProfile {
	/** Integer index matching `Archetype as usize` in `human_prior.rs` (0..5). */
	readonly index: 0 | 1 | 2 | 3 | 4 | 5;
	readonly id: ArchetypeId;
	/** Label matching `Archetype::label()` in `human_prior.rs`. */
	readonly label: string;
	readonly shortDescription: string;
	/** Observed share of the 11,987-player P10.1 PHH training cluster pool. */
	readonly poolShare: number;
	readonly referenceStats: ArchetypeReferenceStats;
	/** Curated <=8-letter realistic cardroom display names for this archetype. */
	readonly names: readonly string[];
}

/** Maximum display-name length that fits phone pods cleanly (`faces.ts`). */
export const MAX_POD_NAME_LENGTH = 8;

/** Ordered tuple of all 6 P10.1 archetypes (index 0..5). */
export const ARCHETYPES: readonly ArchetypeProfile[] = Object.freeze([
	Object.freeze({
		index: 0,
		id: 'tag_regular',
		label: 'TAG Regular',
		shortDescription: 'Selective preflop, sharp c-bettor, disciplined under pressure.',
		poolShare: 0.131,
		referenceStats: Object.freeze({
			vpip: 0.236,
			pfr: 0.142,
			limp: 0.053,
			threeBet: 0.052,
			cbet: 0.723,
			wtsd: 0.23,
			aggressionFactor: 5.06
		}),
		names: Object.freeze(['Claire', 'Marcus', 'Devon', 'Hannah', 'Nolan', 'Tessa'])
	}),
	Object.freeze({
		index: 1,
		id: 'lag_action',
		label: 'LAG Action',
		shortDescription: 'Wide opener, frequent 3-bettor, keeps pots active across streets.',
		poolShare: 0.102,
		referenceStats: Object.freeze({
			vpip: 0.53,
			pfr: 0.359,
			limp: 0.06,
			threeBet: 0.157,
			cbet: 0.63,
			wtsd: 0.311,
			aggressionFactor: 2.76
		}),
		names: Object.freeze(['Rico', 'Zoe', 'Dante', 'Kira', 'Blaze', 'Jax'])
	}),
	Object.freeze({
		index: 2,
		id: 'tricky_trap',
		label: 'Tricky/Trap',
		shortDescription: 'Balanced regular who mixes slow-plays, traps and heavy c-bets.',
		poolShare: 0.213,
		referenceStats: Object.freeze({
			vpip: 0.26,
			pfr: 0.156,
			limp: 0.047,
			threeBet: 0.053,
			cbet: 0.818,
			wtsd: 0.281,
			aggressionFactor: 2.42
		}),
		names: Object.freeze(['Sloane', 'Victor', 'Mina', 'Cyrus', 'Vera', 'Owen'])
	}),
	Object.freeze({
		index: 3,
		id: 'gritty_hero_caller',
		label: 'Gritty Hero-Caller',
		shortDescription: 'Stubborn postflop defender who hates folding pairs and catches bluffs.',
		poolShare: 0.17,
		referenceStats: Object.freeze({
			vpip: 0.282,
			pfr: 0.149,
			limp: 0.061,
			threeBet: 0.058,
			cbet: 0.499,
			wtsd: 0.415,
			aggressionFactor: 1.69
		}),
		names: Object.freeze(['Mitch', 'Carla', 'Gabe', 'Naomi', 'Frank', 'Rory'])
	}),
	Object.freeze({
		index: 4,
		id: 'tight_passive',
		label: 'Tight-Passive',
		shortDescription: 'Patient cardroom regular who waits for solid holdings and avoids spew.',
		poolShare: 0.221,
		referenceStats: Object.freeze({
			vpip: 0.211,
			pfr: 0.088,
			limp: 0.074,
			threeBet: 0.024,
			cbet: 0.523,
			wtsd: 0.232,
			aggressionFactor: 1.79
		}),
		names: Object.freeze(['Arthur', 'Helen', 'Walt', 'Grace', 'Simon', 'Ruth'])
	}),
	Object.freeze({
		index: 5,
		id: 'loose_splashy',
		label: 'Loose-Splashy',
		shortDescription: 'Lively action player who limps and calls wide to see plenty of flops.',
		poolShare: 0.162,
		referenceStats: Object.freeze({
			vpip: 0.473,
			pfr: 0.091,
			limp: 0.269,
			threeBet: 0.029,
			cbet: 0.609,
			wtsd: 0.3,
			aggressionFactor: 1.89
		}),
		names: Object.freeze(['Sunny', 'Louie', 'Trixie', 'Benny', 'Jules', 'Milo'])
	})
]);

export const ARCHETYPE_BY_ID: Readonly<Record<ArchetypeId, ArchetypeProfile>> = Object.freeze({
	tag_regular: ARCHETYPES[0],
	lag_action: ARCHETYPES[1],
	tricky_trap: ARCHETYPES[2],
	gritty_hero_caller: ARCHETYPES[3],
	tight_passive: ARCHETYPES[4],
	loose_splashy: ARCHETYPES[5]
});

export function archetypeByIndex(index: number): ArchetypeProfile {
	const profile = ARCHETYPES[index];
	if (profile === undefined) {
		throw new RangeError(`archetype index ${index} out of range (0..${ARCHETYPES.length - 1})`);
	}
	return profile;
}

/** One bot seat's coherent cardroom persona for a table session (D-7, D-35). */
export interface SeatPersona {
	readonly seat: number;
	readonly archetype: ArchetypeId;
	readonly archetypeIndex: 0 | 1 | 2 | 3 | 4 | 5;
	readonly archetypeLabel: string;
	/** Phone-pod-safe (<=8-letter) cardroom display name. */
	readonly displayName: string;
	/** Always explicitly marked as a bot under D-7. */
	readonly botKind: 'lifelike';
	readonly honestBotLabel: 'Bot';
}

export type PersonaSeed = string | number | bigint;

/** Deterministic PRNG derived via SHA-256 so persona choice never touches deck or bot RNGs. */
class SeedStream {
	private state: bigint;

	constructor(seed: PersonaSeed) {
		const digest = createHash('sha256')
			.update(`rivermind-persona-v1:${String(seed)}`)
			.digest();
		this.state = digest.readBigUInt64LE(0) || 0x9e3779b97f4a7c15n;
	}

	nextU64(): bigint {
		// SplitMix64 step (deterministic, fast, full 64-bit mixing).
		this.state = (this.state + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn;
		let z = this.state;
		z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn;
		z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn;
		return (z ^ (z >> 31n)) & 0xffffffffffffffffn;
	}

	below(bound: number): number {
		if (!Number.isInteger(bound) || bound <= 0) throw new RangeError('bound must be positive int');
		return Number(this.nextU64() % BigInt(bound));
	}

	shuffle<T>(items: readonly T[]): T[] {
		const out = [...items];
		for (let i = out.length - 1; i > 0; i--) {
			const j = this.below(i + 1);
			[out[i], out[j]] = [out[j], out[i]];
		}
		return out;
	}
}

/**
 * Deterministically assign distinct cardroom personas and display names to a set
 * of seats on a 2-9 seat table.
 *
 * - Heads-up / <= 6 seats: every assigned seat receives a unique archetype and
 *   a unique display name.
 * - 7-9 seats: all 6 archetypes appear at least once before any archetype repeats
 *   (at most 2 seats share an archetype), and all display names remain 100% unique.
 */
export function assignTablePersonas(
	seatCount: number,
	seed: PersonaSeed,
	seats?: readonly number[]
): ReadonlyMap<number, SeatPersona> {
	if (!Number.isInteger(seatCount) || seatCount < 2 || seatCount > 9) {
		throw new RangeError('a table has 2 to 9 seats');
	}
	const targetSeats =
		seats === undefined
			? Array.from({ length: seatCount }, (_, s) => s)
			: [...new Set(seats)].sort((a, b) => a - b);

	for (const s of targetSeats) {
		if (!Number.isInteger(s) || s < 0 || s >= seatCount) {
			throw new RangeError(`seat ${s} out of range for ${seatCount}-seat table`);
		}
	}

	const stream = new SeedStream(seed);
	const roster = new TablePersonaRoster(seatCount, seed, stream);
	const out = new Map<number, SeatPersona>();
	for (const seat of targetSeats) {
		out.set(seat, roster.assignSeat(seat));
	}
	return out;
}

/**
 * Per-table coherent persona manager (`forTable` lifecycle).
 *
 * Holds each seat's assigned archetype and display name for the duration of its
 * session so players can build genuine reads on individual seats across hands.
 * Supports dynamic seating (`assignSeat`), departures (`releaseSeat`), and
 * fresh re-assignment (`reassignSeat`) without repeating active display names
 * or over-concentrating archetypes.
 */
export class TablePersonaRoster {
	readonly seatCount: number;
	readonly seed: PersonaSeed;
	private readonly stream: SeedStream;
	private readonly seated = new Map<number, SeatPersona>();
	/** Shuffled deck of archetype indices drawn in full-cycle rounds of 6. */
	private archetypeBag: number[] = [];
	/** Per-archetype shuffled name queues so names never collide. */
	private readonly nameBags: Map<ArchetypeId, string[]> = new Map();

	constructor(seatCount: number, seed: PersonaSeed, stream?: SeedStream) {
		if (!Number.isInteger(seatCount) || seatCount < 2 || seatCount > 9) {
			throw new RangeError('a table has 2 to 9 seats');
		}
		this.seatCount = seatCount;
		this.seed = seed;
		this.stream = stream ?? new SeedStream(seed);
		this.refillArchetypeBag();
		for (const profile of ARCHETYPES) {
			this.nameBags.set(profile.id, this.stream.shuffle(profile.names));
		}
	}

	static forTable(seatCount: number, seed: PersonaSeed): TablePersonaRoster {
		return new TablePersonaRoster(seatCount, seed);
	}

	/** Current persona for `seat`, or null if unassigned. */
	personaForSeat(seat: number): SeatPersona | null {
		return this.seated.get(seat) ?? null;
	}

	/** All currently assigned seat personas in seat order. */
	activePersonas(): readonly SeatPersona[] {
		return [...this.seated.values()].sort((a, b) => a.seat - b.seat);
	}

	/**
	 * Assign a coherent session persona to `seat`, or return its existing persona
	 * if already assigned.
	 */
	assignSeat(seat: number): SeatPersona {
		if (!Number.isInteger(seat) || seat < 0 || seat >= this.seatCount) {
			throw new RangeError(`seat ${seat} out of range for ${this.seatCount}-seat table`);
		}
		const existing = this.seated.get(seat);
		if (existing !== undefined) return existing;

		const archetype = this.pickNextArchetype();
		const displayName = this.pickUnusedName(archetype);
		const persona: SeatPersona = Object.freeze({
			seat,
			archetype: archetype.id,
			archetypeIndex: archetype.index,
			archetypeLabel: archetype.label,
			displayName,
			botKind: 'lifelike',
			honestBotLabel: 'Bot'
		});
		this.seated.set(seat, persona);
		return persona;
	}

	/** Release a seat's persona when the bot leaves the seat. */
	releaseSeat(seat: number): void {
		this.seated.delete(seat);
	}

	/**
	 * Restore an existing seated `RiverMind Lifelike` bot (e.g. after a server restart)
	 * so its display name keeps the same archetype coherently across restarts.
	 */
	syncExistingSeat(seat: number, displayName: string): SeatPersona {
		if (!Number.isInteger(seat) || seat < 0 || seat >= this.seatCount) {
			throw new RangeError(`seat ${seat} out of range for ${this.seatCount}-seat table`);
		}
		const existing = this.seated.get(seat);
		if (existing !== undefined && existing.displayName === displayName) return existing;
		const profile = ARCHETYPES.find((a) => a.names.includes(displayName));
		if (profile === undefined) return this.assignSeat(seat);
		const persona: SeatPersona = Object.freeze({
			seat,
			archetype: profile.id,
			archetypeIndex: profile.index,
			archetypeLabel: profile.label,
			displayName,
			botKind: 'lifelike',
			honestBotLabel: 'Bot'
		});
		this.seated.set(seat, persona);
		return persona;
	}

	/** Replace a seat with a fresh persona (e.g. new session or bot swap). */
	reassignSeat(seat: number): SeatPersona {
		const previous = this.seated.get(seat);
		this.seated.delete(seat);
		const next = this.assignSeat(seat);
		if (previous !== undefined && next.displayName === previous.displayName) {
			// Avoid immediate same-name re-roll if another name is available.
			const altName = this.pickUnusedName(ARCHETYPE_BY_ID[next.archetype], previous.displayName);
			const updated: SeatPersona = Object.freeze({ ...next, displayName: altName });
			this.seated.set(seat, updated);
			return updated;
		}
		return next;
	}

	/** Clear all seat assignments (on table close). */
	clear(): void {
		this.seated.clear();
	}

	private refillArchetypeBag(): void {
		this.archetypeBag = this.stream.shuffle([0, 1, 2, 3, 4, 5]);
	}

	private pickNextArchetype(): ArchetypeProfile {
		// Count active seats per archetype so we always prefer underrepresented archetypes first.
		const counts = new Array<number>(ARCHETYPES.length).fill(0);
		for (const p of this.seated.values()) counts[p.archetypeIndex] += 1;
		const minCount = Math.min(...counts);

		// Search the current shuffled bag for an archetype at `minCount`.
		let idx = this.archetypeBag.findIndex((i) => counts[i] === minCount);
		if (idx === -1) {
			this.refillArchetypeBag();
			idx = this.archetypeBag.findIndex((i) => counts[i] === minCount);
		}
		const chosen = this.archetypeBag.splice(idx, 1)[0];
		if (this.archetypeBag.length === 0) this.refillArchetypeBag();
		return ARCHETYPES[chosen];
	}

	private pickUnusedName(profile: ArchetypeProfile, avoid?: string): string {
		const activeNames = new Set<string>();
		for (const p of this.seated.values()) activeNames.add(p.displayName);
		if (avoid) activeNames.add(avoid);

		let bag = this.nameBags.get(profile.id);
		if (!bag || bag.length === 0) {
			bag = this.stream.shuffle(profile.names);
			this.nameBags.set(profile.id, bag);
		}
		let idx = bag.findIndex((name) => !activeNames.has(name));
		if (idx === -1) {
			bag = this.stream.shuffle(profile.names);
			this.nameBags.set(profile.id, bag);
			idx = bag.findIndex((name) => !activeNames.has(name));
		}
		if (idx !== -1) {
			return bag.splice(idx, 1)[0];
		}
		// Fallback across the whole roster if every name in one archetype were somehow active.
		for (const other of ARCHETYPES) {
			for (const candidate of other.names) {
				if (!activeNames.has(candidate)) return candidate;
			}
		}
		return profile.names[0];
	}
}
