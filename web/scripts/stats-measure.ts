// Time GET /api/stats's database work for a guest with many stored hands (P6A.4):
// the replay of P6.2 (the newest hands read back and replayed through the engine)
// against the aggregate over the stored columns, and print the aggregate's plan.
//
//   RIVERMIND_TEST_DATABASE_URL=postgresql://localhost/rivermind_test node scripts/stats-measure.ts [hands]
//
// It empties and migrates that database, as the database tests do.
import { sql } from 'drizzle-orm';
import { createDatabase, createPool } from '../src/lib/server/db/index.ts';
import { migrate } from '../src/lib/server/db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../src/lib/server/db/testing.ts';
import { playRandomHand } from '../src/lib/server/engine/fuzz.ts';
import { handRecord } from '../src/lib/server/engine/history.ts';
import { seededRandom } from '../src/lib/server/engine/random.testing.ts';
import { DatabaseHands, seatRecords } from '../src/lib/server/api/hands.ts';
import { playerStats, STATS_HANDS } from '../src/lib/server/api/stats.ts';
import { TableStore, type FinishedHand } from '../src/lib/server/table/store.ts';

const url = testDatabaseUrl();
if (!url) throw new Error('set RIVERMIND_TEST_DATABASE_URL');
const count = Number(process.argv[2] ?? STATS_HANDS);
await resetDatabase(url);
await migrate(url);
const pool = createPool(url);
const db = createDatabase(pool);
const store = new TableStore(db);
const hands = new DatabaseHands(db);
const rng = seededRandom(7);
const GUEST = 'p_measured';

// The guest in every hand, beside other guests and bots; a tenth of them at practice.
let stored = 0;
for (let table = 0; stored < count; table++) {
	const practice = table % 10 === 9;
	const finished: FinishedHand[] = [];
	for (let n = 1; n <= 500 && stored < count; n++, stored++) {
		const state = playRandomHand(6, rng, { checkIllegal: false });
		let guest = false;
		const seats = state.stacks.map((_, seat) => {
			if (!state.dealtIn[seat]) return null;
			if (!guest) {
				guest = true;
				return { playerId: GUEST, name: 'Measured', bot: null };
			}
			return rng.below(2)
				? { playerId: `p_other${rng.below(50)}x${seat}`, name: 'Other', bot: null }
				: { playerId: `bot${seat}`, name: 'Bot', bot: 'calling' };
		});
		finished.push({
			handNo: n,
			button: state.button,
			record: handRecord(state),
			seats: seatRecords({ handNo: n, state, seats })
		});
	}
	await store.save({
		tableId: `t${table}`,
		name: `t${table}`,
		state: {
			config: {
				seat_count: 9,
				small_blind: 1,
				big_blind: 2,
				ante: 0,
				min_buy_in: 40,
				max_buy_in: 200
			},
			lobby: practice ? { practice: GUEST } : {}
		},
		seats: [],
		current: null,
		finished
	});
}
await db.execute(sql`ANALYZE`);
const rows = await db.execute(sql`SELECT count(*)::int AS n FROM hand_players`);
console.log(`stored ${stored} hands for the guest, ${rows.rows[0].n} seat rows in all`);

async function time(name: string, run: () => Promise<unknown>): Promise<unknown> {
	await run();
	const times: number[] = [];
	let result: unknown;
	for (let i = 0; i < 5; i++) {
		const start = performance.now();
		result = await run();
		times.push(performance.now() - start);
	}
	times.sort((a, b) => a - b);
	console.log(
		`${name}: median ${times[2].toFixed(1)} ms (best ${times[0].toFixed(1)}, worst ${times[4].toFixed(1)})`
	);
	return result;
}

// P6.2's route: the newest STATS_HANDS hands of any kind, read back and replayed.
const before = await time('replay (P6.2)', async () =>
	playerStats(await hands.played(GUEST, STATS_HANDS), GUEST, Number.MAX_SAFE_INTEGER)
);
const after = await time('aggregate (P6A.4)', () => hands.stats(GUEST));
console.log('replay', JSON.stringify(before));
console.log('aggregate', JSON.stringify(after));

const { rows: plan } = await pool.query(
	`EXPLAIN (ANALYZE, BUFFERS, COSTS OFF)
	WITH mine AS NOT MATERIALIZED (
		SELECT hp.hand_id, hp.net, hp.big_blind, hp.vpip, hp.pfr, t.practice
		FROM hand_players hp JOIN hands h ON h.id = hp.hand_id JOIN poker_tables t ON t.id = h.table_id
		WHERE hp.player_id = $1
	), wallet AS (
		SELECT net, big_blind, vpip, pfr FROM mine WHERE NOT practice AND big_blind IS NOT NULL
		ORDER BY hand_id DESC LIMIT ${STATS_HANDS}
	)
	SELECT big_blind, count(*), sum(net), count(*) FILTER (WHERE vpip), count(*) FILTER (WHERE pfr)
	FROM wallet GROUP BY big_blind
	UNION ALL
	SELECT NULL, (SELECT count(*) FROM (SELECT 1 FROM mine WHERE practice LIMIT ${STATS_HANDS}) p), 0, 0, 0`,
	[GUEST]
);
console.log(plan.map((row) => row['QUERY PLAN']).join('\n'));
const version = await pool.query('SHOW server_version');
console.log(`PostgreSQL ${version.rows[0].server_version}`);
await pool.end();
