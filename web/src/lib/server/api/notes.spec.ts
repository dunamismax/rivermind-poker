// Private player notes, 6 color tags & bulk-claim import (P14.2, Q-4) in memory and over HTTP.
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { publicRef } from './auth.ts';
import { MAX_NOTE_LENGTH, PLAYER_NOTE_TAGS, type PlayerNoteItem } from './notes.ts';
import { Player, TestServer } from './tables.testing.ts';

let server: TestServer;

beforeEach(async () => {
	server = await new TestServer({ seed: 142 }).start();
});

afterEach(async () => {
	await server.stop();
});

const listNotes = (p: Player) => p.json<{ notes: PlayerNoteItem[] }>('GET', '/api/notes');

describe('private player notes over HTTP (P14.2)', () => {
	it('creates, updates, lists, deletes notes and tags, strictly private to their author', async () => {
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const carol = await Player.create(server);
		const bobRef = publicRef(bob.playerId);
		const carolRef = publicRef(carol.playerId);

		expect(await listNotes(alice)).toEqual({ notes: [] });

		// Save note + tag on Bob
		const saved = await alice.json<PlayerNoteItem>('PUT', `/api/notes/${bobRef}`, {
			tag: 'lag',
			note: '3-bets light from BTN'
		});
		expect(saved).toMatchObject({ ref: bobRef, tag: 'lag', note: '3-bets light from BTN' });

		// All 6 tags work
		for (const tag of PLAYER_NOTE_TAGS) {
			const res = await alice.json<PlayerNoteItem>('PUT', `/api/notes/${carolRef}`, {
				tag,
				note: `Tag ${tag}`
			});
			expect(res.tag).toBe(tag);
		}

		// Q-4 privacy: Bob and Carol never see Alice's notes
		expect(await listNotes(bob)).toEqual({ notes: [] });
		expect(await listNotes(carol)).toEqual({ notes: [] });
		expect((await listNotes(alice)).notes).toHaveLength(2);

		// Clearing both tag and note removes the entry
		const cleared = await alice.json<PlayerNoteItem>('PUT', `/api/notes/${carolRef}`, {
			tag: null,
			note: ''
		});
		expect(cleared).toMatchObject({ ref: carolRef, tag: null, note: '' });
		expect((await listNotes(alice)).notes.map((n) => n.ref)).toEqual([bobRef]);

		// Explicit DELETE removes the remaining note
		expect((await alice.request('DELETE', `/api/notes/${bobRef}`)).status).toBe(204);
		expect(await listNotes(alice)).toEqual({ notes: [] });
	});

	it('validates refs, self-notes, tags, and 500-char limit', async () => {
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const aliceRef = publicRef(alice.playerId);
		const bobRef = publicRef(bob.playerId);

		expect((await alice.request('PUT', '/api/notes/not-a-ref', { tag: 'nit' })).status).toBe(400);
		expect((await alice.request('DELETE', '/api/notes/bad')).status).toBe(400);
		expect((await alice.request('PUT', `/api/notes/${aliceRef}`, { tag: 'tag' })).status).toBe(400);
		expect((await alice.request('PUT', `/api/notes/${bobRef}`, { tag: 'shark' })).status).toBe(400);
		expect(
			(
				await alice.request('PUT', `/api/notes/${bobRef}`, {
					tag: 'station',
					note: 'x'.repeat(MAX_NOTE_LENGTH + 1)
				})
			).status
		).toBe(400);
		expect(
			(
				await alice.request('PUT', `/api/notes/${bobRef}`, {
					tag: 'station',
					note: 'x'.repeat(MAX_NOTE_LENGTH)
				})
			).status
		).toBe(200);
	});

	it('bulk-claims local notes via POST /api/notes/import without overwriting newer server notes', async () => {
		const alice = await Player.create(server);
		const bobRef = publicRef('p_bob_target');
		const cyRef = publicRef('p_cy_target');
		const aliceRef = publicRef(alice.playerId);

		await alice.request('PUT', `/api/notes/${bobRef}`, { tag: 'tag', note: 'Server note' });
		const imported = await alice.json<{ notes: PlayerNoteItem[] }>('POST', '/api/notes/import', {
			notes: [
				{ ref: bobRef, tag: 'maniac', note: 'Local older note' },
				{ ref: cyRef, tag: 'friend', note: 'Home game regular' },
				{ ref: aliceRef, tag: 'nit', note: 'Self should be ignored' }
			]
		});
		expect(imported.notes).toHaveLength(2);
		expect(imported.notes.find((n) => n.ref === bobRef)).toMatchObject({
			tag: 'tag',
			note: 'Server note'
		});
		expect(imported.notes.find((n) => n.ref === cyRef)).toMatchObject({
			tag: 'friend',
			note: 'Home game regular'
		});
	});

	it('erases authored and targeted notes cleanly on guest deletion', async () => {
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const aliceRef = publicRef(alice.playerId);
		const bobRef = publicRef(bob.playerId);

		await alice.request('PUT', `/api/notes/${bobRef}`, { tag: 'nit', note: 'Folds to 3-bets' });
		await bob.request('PUT', `/api/notes/${aliceRef}`, { tag: 'lag', note: 'Aggressive' });

		expect((await alice.request('DELETE', '/api/guest', { confirm: true })).status).toBe(200);
		expect(await server.site.notes.list(alice.playerId)).toEqual([]);
		expect((await listNotes(bob)).notes).toEqual([]);
	});
});
