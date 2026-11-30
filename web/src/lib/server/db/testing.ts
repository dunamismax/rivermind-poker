/**
 * The disposable database for Vitest's database tests (`*.db.spec.ts`).
 *
 * Tests read `RIVERMIND_TEST_DATABASE_URL`, as the Python suite does, and
 * drop its `public` and `drizzle` schemas, so the database's name must
 * contain `test`. Without the variable the tests are skipped locally, but
 * in CI (`CI` set) they fail instead, so they can never be skipped silently.
 */
import pg from 'pg';

export const TEST_DATABASE_ENV = 'RIVERMIND_TEST_DATABASE_URL';

/** The database name in a `postgresql://` URL. */
export function databaseName(url: string): string {
	return decodeURIComponent(new URL(url).pathname.replace(/^\//, ''));
}

/** `url`, unless its database name lacks `test`. */
export function checkTestDatabaseUrl(url: string): string {
	const name = databaseName(url);
	if (!name.includes('test')) {
		throw new Error(
			`refusing to reset database ${JSON.stringify(name)}: its name must contain 'test'`
		);
	}
	return url;
}

/** The test database URL, or undefined to skip the database tests. */
export function testDatabaseUrl(
	env: Record<string, string | undefined> = process.env
): string | undefined {
	const url = env[TEST_DATABASE_ENV];
	if (!url) {
		if (env.CI) throw new Error(`${TEST_DATABASE_ENV} must be set in CI`);
		return undefined;
	}
	return checkTestDatabaseUrl(url);
}

/** Run `sql` on a fresh connection to `url`. */
export async function execute(
	url: string,
	sql: string,
	values: unknown[] = []
): Promise<pg.QueryResult> {
	const client = new pg.Client({ connectionString: url });
	await client.connect();
	try {
		return await client.query(sql, values);
	} finally {
		await client.end();
	}
}

/** Empty the test database: a new `public` schema and no Drizzle journal. */
export async function resetDatabase(url: string): Promise<void> {
	await execute(
		checkTestDatabaseUrl(url),
		'DROP SCHEMA IF EXISTS drizzle CASCADE; DROP SCHEMA IF EXISTS public CASCADE; CREATE SCHEMA public'
	);
}

/** `url` with its database name replaced by `name`. */
export function withDatabaseName(url: string, name: string): string {
	const parsed = new URL(url);
	parsed.pathname = `/${encodeURIComponent(name)}`;
	return parsed.toString();
}

/**
 * One Vitest run's databases (P6A.15): a migrated template and one clone per
 * worker, named after the run's base test database and the process that made
 * them, so two runs side by side never share one. Each has `test` in its name
 * because the base does.
 */
export interface RunDatabases {
	/** The base test database, `RIVERMIND_TEST_DATABASE_URL`, where they are made from. */
	base: string;
	/** `<base>_r<pid>`: the start of every name of this run. */
	prefix: string;
	/** `<prefix>_template`, migrated once. */
	template: string;
}

export function runDatabases(base: string, pid: number): RunDatabases {
	const prefix = `${databaseName(checkTestDatabaseUrl(base))}_r${pid}`;
	if (Buffer.byteLength(`${prefix}_template`) > 63) {
		throw new Error(`the test database's name is too long to number its clones: ${prefix}`);
	}
	return { base, prefix, template: `${prefix}_template` };
}

/** The database a Vitest worker with pool id `worker` uses. */
export function workerDatabaseName(run: RunDatabases, worker: string | number): string {
	return `${run.prefix}_w${worker}`;
}

/** The process id in a run's database name, or null for any other name. */
export function runOfDatabase(base: string, name: string): number | null {
	const match = new RegExp(`^${databaseName(base).replace(/\W/g, '\\$&')}_r(\\d+)_`).exec(name);
	return match ? Number(match[1]) : null;
}

const DUPLICATE_DATABASE = '42P04';
const INSUFFICIENT_PRIVILEGE = '42501';

function quote(name: string): string {
	return `"${name.replace(/"/g, '""')}"`;
}

/** Drop a database of a run, sending away anyone still connected. */
export async function dropTestDatabase(base: string, name: string): Promise<void> {
	checkTestDatabaseUrl(withDatabaseName(base, name));
	await execute(base, `DROP DATABASE IF EXISTS ${quote(name)} WITH (FORCE)`);
}

/** Make the run's template database, empty, or explain the privilege it needs. */
export async function createTemplate(run: RunDatabases): Promise<string> {
	await dropTestDatabase(run.base, run.template);
	try {
		await execute(run.base, `CREATE DATABASE ${quote(run.template)}`);
	} catch (error) {
		if ((error as { code?: string }).code === INSUFFICIENT_PRIVILEGE) {
			throw new Error(
				`the test role cannot create databases: give it CREATEDB (on ubuntu-vm, rerun deploy/setup-database.sh)`,
				{ cause: error }
			);
		}
		throw error;
	}
	return withDatabaseName(run.base, run.template);
}

/** The worker's database, cloned from the template the first time it is asked for. */
export async function workerDatabase(run: RunDatabases, worker: string | number): Promise<string> {
	const name = workerDatabaseName(run, worker);
	const url = checkTestDatabaseUrl(withDatabaseName(run.base, name));
	try {
		await execute(run.base, `CREATE DATABASE ${quote(name)} TEMPLATE ${quote(run.template)}`);
	} catch (error) {
		if ((error as { code?: string }).code !== DUPLICATE_DATABASE) throw error;
	}
	return url;
}

/** Every database of `run`, and of runs whose process has gone, dropped. */
export async function dropRunDatabases(
	base: string,
	run: RunDatabases | null,
	alive: (pid: number) => boolean
): Promise<string[]> {
	const result = await execute(base, 'SELECT datname FROM pg_database ORDER BY datname');
	const dropped: string[] = [];
	for (const { datname } of result.rows as { datname: string }[]) {
		const pid = runOfDatabase(base, datname);
		if (pid === null) continue;
		const ours = run !== null && datname.startsWith(`${run.prefix}_`);
		if (!ours && alive(pid)) continue;
		await dropTestDatabase(base, datname);
		dropped.push(datname);
	}
	return dropped;
}
