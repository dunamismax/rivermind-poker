// The verifiable deal with every hand stored in PostgreSQL (P7.9): the salts go
// into the stored hand record and come back as the same proof.
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, describe, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import { checkLiveDeals } from './deal.testing.ts';
import { TestServer } from './tables.testing.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('the verifiable deal on PostgreSQL', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;
	const servers: TestServer[] = [];

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database, { max: 8 });
		db = createDatabase(pool);
		await db.execute(sql`SELECT 1`);
	});

	afterAll(async () => {
		await pool?.end();
	});

	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	it('stores each hand with its salts and proves it from the database', async () => {
		const server = await new TestServer({ site: { db }, store: new TableStore(db) }).start();
		servers.push(server);
		await checkLiveDeals(server);
	});
});
