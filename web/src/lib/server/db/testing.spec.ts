import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { MIGRATIONS_FOLDER } from './migrate.ts';
import {
	checkTestDatabaseUrl,
	databaseName,
	runDatabases,
	runOfDatabase,
	testDatabaseUrl,
	withDatabaseName,
	workerDatabaseName
} from './testing.ts';

describe('the test database', () => {
	it('must have test in its name', () => {
		expect(checkTestDatabaseUrl('postgresql://localhost/rivermind_test')).toBe(
			'postgresql://localhost/rivermind_test'
		);
		expect(() => checkTestDatabaseUrl('postgresql://u:p@localhost:5432/rivermind_poker')).toThrow(
			/refusing to reset database "rivermind_poker"/
		);
		expect(
			databaseName('postgresql://u:p@127.0.0.1:5432/rivermind_poker_test?sslmode=disable')
		).toBe('rivermind_poker_test');
	});

	it('is skipped locally without the variable but required in CI', () => {
		expect(testDatabaseUrl({})).toBeUndefined();
		expect(() => testDatabaseUrl({ CI: 'true' })).toThrow(/must be set in CI/);
		expect(() =>
			testDatabaseUrl({ RIVERMIND_TEST_DATABASE_URL: 'postgresql://localhost/rivermind' })
		).toThrow(/must contain 'test'/);
	});
});

describe("a run's databases (P6A.15)", () => {
	const base = 'postgresql://u:p@127.0.0.1:5432/rivermind_poker_test?sslmode=disable';

	it('are named after the base and the process, and keep test in every name', () => {
		const run = runDatabases(base, 4242);
		expect(run).toEqual({
			base,
			prefix: 'rivermind_poker_test_r4242',
			template: 'rivermind_poker_test_r4242_template'
		});
		expect(workerDatabaseName(run, '3')).toBe('rivermind_poker_test_r4242_w3');
		const worker = withDatabaseName(base, workerDatabaseName(run, 3));
		expect(worker).toBe(
			'postgresql://u:p@127.0.0.1:5432/rivermind_poker_test_r4242_w3?sslmode=disable'
		);
		expect(checkTestDatabaseUrl(worker)).toBe(worker);
		expect(() => runDatabases('postgresql://localhost/rivermind', 1)).toThrow(
			/must contain 'test'/
		);
		expect(() => runDatabases(`postgresql://localhost/${'test'.repeat(14)}`, 1)).toThrow(
			/too long/
		);
	});

	it("are told apart from the base's other databases by their process", () => {
		expect(runOfDatabase(base, 'rivermind_poker_test_r4242_w3')).toBe(4242);
		expect(runOfDatabase(base, 'rivermind_poker_test_r17_template')).toBe(17);
		expect(runOfDatabase(base, 'rivermind_poker_test')).toBeNull();
		expect(runOfDatabase(base, 'rivermind_poker_test_r4242')).toBeNull();
		expect(runOfDatabase(base, 'rivermind_poker_r4242_w1')).toBeNull();
		expect(runOfDatabase(base, 'other_rivermind_poker_test_r4242_w1')).toBeNull();
		expect(runOfDatabase('postgresql://localhost/a.test', 'aXtest_r1_w1')).toBeNull();
	});
});

describe('the migrations', () => {
	const journal = JSON.parse(
		readFileSync(join(MIGRATIONS_FOLDER, 'meta', '_journal.json'), 'utf8')
	) as { entries: { tag: string; when: number }[] };

	it('start from the baseline and have a file for every journal entry', () => {
		const tags = journal.entries.map((entry) => entry.tag);
		expect(tags[0]).toBe('0000_baseline');
		const files = readdirSync(MIGRATIONS_FOLDER).filter((name) => name.endsWith('.sql'));
		expect(files.sort()).toEqual(tags.map((tag) => `${tag}.sql`).sort());
		const whens = journal.entries.map((entry) => entry.when);
		expect(whens).toEqual([...whens].sort((a, b) => a - b));
	});

	it('never name a schema, so the tables follow search_path into app on ubuntu-vm', () => {
		for (const entry of journal.entries) {
			const sql = readFileSync(join(MIGRATIONS_FOLDER, `${entry.tag}.sql`), 'utf8');
			expect(sql, entry.tag).not.toMatch(/"public"\./);
		}
	});
});
