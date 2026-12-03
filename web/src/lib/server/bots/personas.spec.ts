import { describe, expect, it } from 'vitest';
import { podName } from '../../nl/faces.ts';
import {
	ARCHETYPES,
	ARCHETYPE_BY_ID,
	MAX_POD_NAME_LENGTH,
	TablePersonaRoster,
	archetypeByIndex,
	assignTablePersonas,
	type ArchetypeId
} from './personas.ts';

describe('cardroom personas & display-name roster (P10.3, P10.4, D-35)', () => {
	it('aligns 1:1 with P10.1 human_prior.rs archetypes (exact order, ids, labels)', () => {
		expect(ARCHETYPES).toHaveLength(6);
		const expected: [number, ArchetypeId, string][] = [
			[0, 'tag_regular', 'TAG Regular'],
			[1, 'lag_action', 'LAG Action'],
			[2, 'tricky_trap', 'Tricky/Trap'],
			[3, 'gritty_hero_caller', 'Gritty Hero-Caller'],
			[4, 'tight_passive', 'Tight-Passive'],
			[5, 'loose_splashy', 'Loose-Splashy']
		];
		for (const [idx, id, label] of expected) {
			const profile = archetypeByIndex(idx);
			expect(profile.index).toBe(idx);
			expect(profile.id).toBe(id);
			expect(profile.label).toBe(label);
			expect(ARCHETYPE_BY_ID[id]).toBe(profile);
		}
		const totalShare = ARCHETYPES.reduce((sum, p) => sum + p.poolShare, 0);
		expect(totalShare).toBeCloseTo(1.0, 2);
	});

	it('curates globally unique, <=8-letter phone-pod-safe cardroom names across all archetypes', () => {
		const forbidden = new Set([
			'bot',
			'guest',
			'rivermind',
			'dealer',
			'easy',
			'medium',
			'hard',
			'lifelike',
			'random',
			'calling'
		]);
		const allNames = new Set<string>();
		for (const profile of ARCHETYPES) {
			expect(profile.names.length).toBeGreaterThanOrEqual(4);
			for (const name of profile.names) {
				expect(name.length).toBeLessThanOrEqual(MAX_POD_NAME_LENGTH);
				expect(name).toMatch(/^[A-Z][a-z]{2,7}$/);
				expect(forbidden.has(name.toLowerCase())).toBe(false);
				expect(allNames.has(name)).toBe(false);
				allNames.add(name);
				// Cleanly passes through `podName` as a single visible pod token.
				expect(podName(name)).toEqual([{ text: name, pod: true }]);
			}
		}
		expect(allNames.size).toBe(36);
	});

	it('assigns 100% distinct archetypes and names at 6-max, and full coverage + unique names at 9-max', () => {
		for (const seed of ['tbl_alpha', 'tbl_beta', 'tbl_gamma', 42, 999n]) {
			const six = assignTablePersonas(6, seed);
			expect(six.size).toBe(6);
			const sixArchetypes = new Set([...six.values()].map((p) => p.archetype));
			const sixNames = new Set([...six.values()].map((p) => p.displayName));
			expect(sixArchetypes.size).toBe(6);
			expect(sixNames.size).toBe(6);

			const nine = assignTablePersonas(9, seed);
			expect(nine.size).toBe(9);
			const nineArchetypes = new Set([...nine.values()].map((p) => p.archetype));
			const nineNames = new Set([...nine.values()].map((p) => p.displayName));
			expect(nineArchetypes.size).toBe(6); // all 6 archetypes represented
			expect(nineNames.size).toBe(9); // zero duplicate display names
			const counts = new Map<ArchetypeId, number>();
			for (const p of nine.values()) {
				counts.set(p.archetype, (counts.get(p.archetype) ?? 0) + 1);
				expect(p.botKind).toBe('lifelike');
				expect(p.honestBotLabel).toBe('Bot');
			}
			for (const c of counts.values()) expect(c).toBeLessThanOrEqual(2);
		}
	});

	it('is deterministic per table seed, varies across HU sessions, and holds seat personas coherently', () => {
		const a = assignTablePersonas(6, 'table-xyz-123');
		const b = assignTablePersonas(6, 'table-xyz-123');
		expect([...a.entries()]).toEqual([...b.entries()]);

		// Across many HU table seeds, all 6 archetypes are sampled.
		const huSeen = new Set<ArchetypeId>();
		for (let i = 0; i < 60; i++) {
			const hu = assignTablePersonas(2, `hu-session-${i}`, [1]);
			huSeen.add(hu.get(1)!.archetype);
		}
		expect(huSeen.size).toBe(6);

		// Whole-session coherence: repeated queries keep the exact persona; release/reassign stays collision-free.
		const roster = TablePersonaRoster.forTable(6, 'coherent-session');
		const s1 = roster.assignSeat(1);
		const s2 = roster.assignSeat(2);
		expect(roster.assignSeat(1)).toBe(s1);
		expect(roster.personaForSeat(1)).toBe(s1);
		expect(s1.displayName).not.toBe(s2.displayName);
		expect(s1.archetype).not.toBe(s2.archetype);

		const replaced = roster.reassignSeat(1);
		expect(replaced.displayName).not.toBe(s1.displayName);
		expect(replaced.displayName).not.toBe(s2.displayName);

		roster.releaseSeat(2);
		expect(roster.personaForSeat(2)).toBeNull();
		roster.clear();
		expect(roster.activePersonas()).toHaveLength(0);
	});
});
