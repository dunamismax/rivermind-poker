// Private player notes on PostgreSQL (`player_notes`, P14.2): CRUD, bulk import, and erasure.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { publicRef } from './auth.ts';
import { DatabaseNotes } from './notes.ts';
import { DatabasePlayers } from './players.ts';
import { Site } from './site.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('player notes on PostgreSQL (P14.2)', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;
	let players: DatabasePlayers;
	let notes: DatabaseNotes;

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database);
		db = createDatabase(pool);
		players = new DatabasePlayers(db);
		notes = new DatabaseNotes(db);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(sql`TRUNCATE players RESTART IDENTITY CASCADE`);
	});

	it('persists CRUD, bulk import, DB checks, and Site.erase cleanup', async () => {
		const alice = await players.create();
		const bob = await players.create();
		const cy = await players.create();
		const aliceRef = publicRef(alice.playerId);
		const bobRef = publicRef(bob.playerId);
		const cyRef = publicRef(cy.playerId);

		const saved = await notes.set(alice.playerId, bobRef, 'maniac', 'Overbets rivers', 100);
		expect(saved).toEqual({
			ok: true,
			record: { ref: bobRef, tag: 'maniac', note: 'Overbets rivers', updated_at: 100 }
		});
		expect(await notes.get(alice.playerId, bobRef)).toEqual({
			ref: bobRef,
			tag: 'maniac',
			note: 'Overbets rivers',
			updated_at: 100
		});
		// Strictly private to author
		expect(await notes.list(bob.playerId)).toEqual([]);

		// Bulk import keeps existing server note when overwrite=false, adds new one
		const imported = await notes.importMany(
			alice.playerId,
			[
				{ ref: bobRef, tag: 'nit', note: 'Old local' },
				{ ref: cyRef, tag: 'station', note: 'Never folds top pair' }
			],
			200,
			false
		);
		expect(imported).toEqual([
			{ ref: cyRef, tag: 'station', note: 'Never folds top pair', updated_at: 200 },
			{ ref: bobRef, tag: 'maniac', note: 'Overbets rivers', updated_at: 100 }
		]);

		// Bob also has a note on Alice
		await notes.set(bob.playerId, aliceRef, 'tag', 'Solid reg', 250);
		expect(await notes.list(bob.playerId)).toHaveLength(1);

		// Site.erase removes Alice's authored notes AND notes targeting Alice's ref
		const site = new Site({ secret: new Uint8Array(32).fill(7), db });
		await site.markDeleted(alice.playerId);
		await site.erase(alice.playerId);
		expect(await notes.list(alice.playerId)).toEqual([]);
		expect(await notes.list(bob.playerId)).toEqual([]);

		const remaining = await db.execute<{ n: number }>(
			sql`SELECT count(*)::int AS n FROM player_notes`
		);
		expect(remaining.rows[0].n).toBe(0);
	});

	it('resolves players by publicRef on PostgreSQL via Site.playerByRef', async () => {
		const site = new Site({ secret: new Uint8Array(32).fill(9), db });
		const ann = await players.create();
		await players.setUsername(ann.playerId, 'AnnRef', 10);
		const found = await site.playerByRef(publicRef(ann.playerId));
		expect(found).toMatchObject({ playerId: ann.playerId, username: 'AnnRef' });
		expect(await site.playerByRef('0000000000000000')).toBeNull();
	});
});
