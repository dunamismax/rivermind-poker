import { describe, expect, it, vi } from 'vitest';
import {
	clampNoteText,
	GUEST_NOTES_KEY,
	isNamedAccount,
	isPlayerNoteTag,
	isValidPublicRef,
	MAX_NOTE_LENGTH,
	NOTE_NAMES_KEY,
	NOTE_TAG_META,
	noteCharCount,
	noteTooltip,
	PLAYER_NOTE_TAGS,
	readGuestNotes,
	readNoteNames,
	toImportPayload,
	writeGuestNotes,
	type StorageLike
} from './notes.ts';
import { PlayerNotesStore } from './notes.svelte.ts';

function memoryStorage(): StorageLike & { data: Map<string, string> } {
	const data = new Map<string, string>();
	return {
		data,
		getItem: (key) => data.get(key) ?? null,
		setItem: (key, value) => {
			data.set(key, value);
		},
		removeItem: (key) => {
			data.delete(key);
		}
	};
}

const REF_A = '0123456789abcdef';
const REF_B = 'fedcba9876543210';

describe('player notes pure helpers (P14.2)', () => {
	it('defines all 6 color tags and validates refs, usernames and 500-char notes', () => {
		expect(PLAYER_NOTE_TAGS).toEqual(['tag', 'lag', 'nit', 'station', 'maniac', 'friend']);
		for (const tag of PLAYER_NOTE_TAGS) {
			expect(isPlayerNoteTag(tag)).toBe(true);
			expect(NOTE_TAG_META[tag].label.length).toBeGreaterThan(0);
		}
		expect(isPlayerNoteTag('fish')).toBe(false);
		expect(isValidPublicRef(REF_A)).toBe(true);
		expect(isValidPublicRef('not-a-ref')).toBe(false);

		expect(isNamedAccount('Ace_Player1')).toBe(true);
		expect(isNamedAccount('Quiet Heron 42')).toBe(false);
		expect(isNamedAccount('Guest 1234')).toBe(false);

		const over = '🃏'.repeat(MAX_NOTE_LENGTH + 10);
		const clamped = clampNoteText(over);
		expect(noteCharCount(clamped)).toBe(MAX_NOTE_LENGTH);

		expect(noteTooltip({ ref: REF_A, tag: 'lag', note: '3-bets light', updated_at: 1 })).toBe(
			'LAG: 3-bets light'
		);
	});

	it('round-trips guest notes and builds import payloads cleanly', () => {
		const storage = memoryStorage();
		writeGuestNotes(storage, {
			[REF_A]: { ref: REF_A, tag: 'tag', note: 'Solid reg', updated_at: 10 },
			[REF_B]: { ref: REF_B, tag: 'maniac', note: '', updated_at: 20 }
		});
		const loaded = readGuestNotes(storage);
		expect(loaded[REF_A]?.note).toBe('Solid reg');
		expect(loaded[REF_B]?.tag).toBe('maniac');
		const payload = toImportPayload(loaded);
		expect(payload.map((p) => p.ref)).toEqual([REF_B, REF_A]);
	});
});

describe('PlayerNotesStore (P14.2)', () => {
	it('persists guest notes in localStorage and remembers names for replay lookup', async () => {
		const storage = memoryStorage();
		const store = new PlayerNotesStore({ storage, now: () => 100 });
		await store.sync(false);

		await store.save(REF_A, 'lag', '  Likes to float flops  ', 'RiverShark');
		expect(store.get(REF_A)).toEqual({
			ref: REF_A,
			tag: 'lag',
			note: 'Likes to float flops',
			updated_at: 100
		});
		expect(storage.getItem(GUEST_NOTES_KEY)).toContain('Likes to float flops');
		expect(readNoteNames(storage)).toEqual({ rivershark: REF_A });
		expect(store.forSeat({ name: 'RiverShark', kind: 'human', you: false })?.tag).toBe('lag');
		expect(store.forSeat({ name: 'RiverShark', kind: 'human', you: true })).toBeNull();
		expect(store.forSeat({ name: 'RiverMind Hard 1', kind: 'bot', you: false })).toBeNull();

		await store.remove(REF_A);
		expect(store.get(REF_A)).toBeNull();
		expect(storage.getItem(GUEST_NOTES_KEY)).toBeNull();
	});

	it('bulk-imports guest localStorage notes on sign-in and syncs CRUD with /api/notes', async () => {
		const storage = memoryStorage();
		writeGuestNotes(storage, {
			[REF_A]: { ref: REF_A, tag: 'station', note: 'Calls river bets', updated_at: 50 }
		});

		const calls: { url: string; method: string; body?: string }[] = [];
		const fetcher = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const url = String(input);
			const method = init?.method ?? 'GET';
			const body = typeof init?.body === 'string' ? init.body : undefined;
			calls.push({ url, method, body });
			if (url === '/api/notes/import' && method === 'POST') {
				return new Response(
					JSON.stringify({
						notes: [{ ref: REF_A, tag: 'station', note: 'Calls river bets', updated_at: 200 }]
					}),
					{ status: 200, headers: { 'content-type': 'application/json' } }
				);
			}
			if (url === `/api/notes/${REF_B}` && method === 'PUT') {
				return new Response(
					JSON.stringify({ ref: REF_B, tag: 'friend', note: 'Home game regular', updated_at: 210 }),
					{ status: 200, headers: { 'content-type': 'application/json' } }
				);
			}
			if (url === `/api/notes/${REF_B}` && method === 'DELETE') {
				return new Response(null, { status: 204 });
			}
			return new Response(JSON.stringify({ notes: [] }), {
				status: 200,
				headers: { 'content-type': 'application/json' }
			});
		}) as unknown as typeof fetch;

		const store = new PlayerNotesStore({ storage, fetcher, now: () => 200 });
		await store.sync(true);

		expect(calls[0]).toMatchObject({ url: '/api/notes/import', method: 'POST' });
		expect(JSON.parse(calls[0].body!)).toEqual({
			notes: [{ ref: REF_A, tag: 'station', note: 'Calls river bets' }],
			overwrite: false
		});
		// Local guest queue cleared once imported into the signed-in account.
		expect(storage.getItem(GUEST_NOTES_KEY)).toBeNull();
		expect(store.get(REF_A)?.tag).toBe('station');

		await store.save(REF_B, 'friend', 'Home game regular', 'Buddy_1');
		expect(calls[1]).toMatchObject({ url: `/api/notes/${REF_B}`, method: 'PUT' });
		expect(store.get(REF_B)?.tag).toBe('friend');

		await store.remove(REF_B);
		expect(calls[2]).toMatchObject({ url: `/api/notes/${REF_B}`, method: 'DELETE' });
		expect(store.get(REF_B)).toBeNull();

		store.clearLocal();
		expect(storage.getItem(NOTE_NAMES_KEY)).toBeNull();
		expect(store.get(REF_A)).toBeNull();
	});
});
