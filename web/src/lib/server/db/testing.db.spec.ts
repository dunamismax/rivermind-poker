// A run's databases (P6A.15): this worker is on a clone of the run's migrated
// template, and the clean-up drops a dead run's databases but not a live one's.
import { inject, describe, expect, it } from 'vitest';
import {
	databaseName,
	dropRunDatabases,
	execute,
	runDatabases,
	testDatabaseUrl,
	withDatabaseName
} from './testing.ts';

const url = testDatabaseUrl();
const run = inject('rivermindRun');

/** The names among `names` that exist. */
async function existing(base: string, names: string[]): Promise<string[]> {
	const result = await execute(
		base,
		'SELECT datname FROM pg_database WHERE datname = ANY($1) ORDER BY datname',
		[names]
	);
	return result.rows.map((row) => row.datname as string);
}

describe.skipIf(!url || !run)("a run's databases on PostgreSQL", () => {
	it("give this worker a database of its own, cloned from the run's migrated template", async () => {
		const name = databaseName(url as string);
		expect(name).toMatch(new RegExp(`^${run!.prefix}_w\\d+$`));
		const journal = await execute(
			withDatabaseName(run!.base, run!.template),
			'SELECT count(*)::int AS n FROM drizzle.__drizzle_migrations'
		);
		expect(journal.rows[0].n).toBeGreaterThan(0);
	});

	it("drop a run whose process has gone, and leave a live run's databases", async () => {
		const base = run!.base;
		const dead = runDatabases(base, 2_000_000_001);
		const live = runDatabases(base, 2_000_000_002);
		const names = [`${dead.prefix}_w1`, `${live.prefix}_w1`];
		for (const name of names) await execute(base, `CREATE DATABASE "${name}"`);
		try {
			const dropped = await dropRunDatabases(base, null, (pid) => pid !== 2_000_000_001);
			expect(dropped).toContain(names[0]);
			expect(dropped).not.toContain(names[1]);
			expect(await existing(base, names)).toEqual([names[1]]);
			// A run's own databases go whether or not its process is alive; this
			// run's and any other live run's stay.
			expect(await dropRunDatabases(base, live, () => true)).toEqual([names[1]]);
			expect(await existing(base, names)).toEqual([]);
		} finally {
			for (const name of names) await execute(base, `DROP DATABASE IF EXISTS "${name}"`);
		}
	});
});
