// PostgreSQL persistence and deletion cascade tests for drill mastery progress (P15.3).
import { eq } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { drillProgress, players } from '../db/schema.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { DatabaseDrillProgress } from './drills.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('DatabaseDrillProgress on PostgreSQL (P15.3)', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;

	beforeAll(() => {
		pool = createPool(database, { max: 2 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool.end();
	});

	beforeEach(async () => {
		await resetDatabase(database);
		await migrate(database);
	});

	it('persists spaced-repetition mastery rows and erases cleanly on player deletion', async () => {
		await db.insert(players).values({ id: 'p_drill', handle: 'Study Pro' });
		const store = new DatabaseDrillProgress(db);
		const t0 = 1_700_000_000;

		const r1 = await store.record('p_drill', 'cbet_ip', 'solid', 0.05, t0);
		expect(r1.attempts).toBe(1);
		expect(r1.streak).toBe(1);
		expect(r1.interval_days).toBe(1);

		const r2 = await store.record('p_drill', 'cbet_ip', 'solid', 0.0, t0 + 100);
		expect(r2.attempts).toBe(2);
		expect(r2.streak).toBe(2);
		expect(r2.interval_days).toBe(3);

		const listedNow = await store.list('p_drill', t0 + 200);
		expect(listedNow.get('cbet_ip')?.due).toBe(false);
		expect(listedNow.get('cbet_ip')?.attempts).toBe(2);

		// Once 3+ days pass, the drill becomes due for spaced-repetition review
		const listedLater = await store.list('p_drill', t0 + 100 + 3 * 86_400 + 1);
		expect(listedLater.get('cbet_ip')?.due).toBe(true);

		// Player deletion cascades cleanly
		await db.delete(players).where(eq(players.id, 'p_drill'));
		const remaining = await db.select().from(drillProgress);
		expect(remaining).toEqual([]);
	});
});
