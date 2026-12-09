// Accounts, sign-in and usernames (P11.1) on PostgreSQL: the checks of
// signin.testing.ts with every store in the database, and what the database holds.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { harness, signInSuite } from './signin.testing.ts';
import { appleSuite } from './apple.testing.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('accounts and sign-in, on PostgreSQL', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database, { max: 8 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(
			sql`TRUNCATE players, player_accounts, ledger_entries RESTART IDENTITY CASCADE`
		);
	});

	signInSuite(async () => ({ db }));

	appleSuite(async () => ({ db }));

	it('keeps only the provider’s account number, and refuses a second account per player', async () => {
		const { Browser, site } = harness({ db });
		const browser = new Browser();
		const alice = await browser.session();
		await browser.signIn('alice-sub');
		const rows = await db.execute(sql`SELECT * FROM player_accounts`);
		expect(rows.rows).toHaveLength(1);
		expect(Object.keys(rows.rows[0]).sort()).toEqual([
			'created_at',
			'player_id',
			'provider',
			'subject',
			'token'
		]);
		expect(rows.rows[0]).toMatchObject({
			provider: 'google',
			subject: 'alice-sub',
			player_id: alice.player_id
		});
		expect(await site.accounts.link(alice.player_id, 'google', 'another-sub')).toBe(false);
		expect(await site.accounts.link('p_other', 'google', 'alice-sub')).toBe(false);
	});

	it('refuses a username in another case at the database too', async () => {
		const { Browser } = harness({ db });
		const alice = new Browser();
		await alice.signIn('alice');
		await alice.json('PUT', '/api/account/username', { username: 'Same_Name' });
		await expect(
			db.execute(
				sql`UPDATE players SET username = 'same_name', handle = 'same_name' WHERE username IS NULL`
			)
		).resolves.toBeDefined(); // no other row yet
		const bob = new Browser();
		await bob.signIn('bob');
		await expect(
			db.execute(
				sql`UPDATE players SET username = 'SAME_NAME', handle = 'SAME_NAME' WHERE username IS NULL`
			)
		).rejects.toThrow();
		await expect(
			db.execute(sql`UPDATE players SET username = 'Other' WHERE username IS NULL`)
		).rejects.toThrow(); // a username is the handle
	});
});
