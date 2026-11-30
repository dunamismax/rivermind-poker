/**
 * Before each file of Vitest's `db` project (P6A.15): point
 * `RIVERMIND_TEST_DATABASE_URL` at this worker's own database, cloned from the
 * run's migrated template (`vitest-global.ts`). Files on one worker run one
 * after another and each resets its database, as they did on the shared one.
 */
import { inject } from 'vitest';
import { TEST_DATABASE_ENV, workerDatabase } from './testing.ts';

const run = inject('rivermindRun');
if (run) {
	const worker = process.env.VITEST_POOL_ID ?? '1';
	process.env[TEST_DATABASE_ENV] = await workerDatabase(run, worker);
}
