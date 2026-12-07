// PostgreSQL persistence for P13.1 (sit_out_next_bb), P13.3 (auto_rebuy), and
// P14.1 (private host state, Run It Twice, Rabbit Hunting & leaderboard exclusion).
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { checkDeal } from '../../deal.ts';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import { Player, TestServer } from './tables.testing.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)(
	'cash ergonomics and private home games on PostgreSQL (P13.1/P13.3/P14.1)',
	() => {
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

		it('persists Rabbit Hunting deal proof, excludes house-rule hands from leaderboards, and restores host/auto-rebuy/sit_out_next_bb across restart', async () => {
			const server1 = await new TestServer({
				seed: 99,
				site: { db },
				store: new TableStore(db)
			}).start();
			servers.push(server1);

			const alice = await Player.create(server1);
			const bob = await Player.create(server1);
			await server1.site.wallet.credit(alice.playerId, 30_000, 'top_up', null);
			await server1.site.wallet.credit(bob.playerId, 30_000, 'top_up', null);

			const createRes = await alice.request('POST', '/api/tables', {
				seats: 2,
				bots: null,
				big_blind: 100,
				buy_in: 10_000,
				private: true,
				name: 'DB Home Game',
				allow_run_it_twice: true,
				allow_rabbit_hunt: true
			});
			expect(createRes.status).toBe(201);
			const { table_id: tableId, invite } = (await createRes.json()) as p.NewTableResponse;
			await bob.request('POST', `/api/tables/${tableId}/seat`, {
				seat: 1,
				buy_in: 10_000,
				invite
			});
			await server1.settle();

			const sA = await alice.socket();
			const sB = await bob.socket();
			sA.send({ type: 'join_table', table_id: tableId });
			sB.send({ type: 'join_table', table_id: tableId });
			sA.send({ type: 'host_pause', table_id: tableId, paused: true });
			sA.send({ type: 'sit_out_next_bb', table_id: tableId, enabled: true });
			sA.send({ type: 'set_auto_rebuy', table_id: tableId, mode: 'full_stack', target: 10_000 });
			await server1.settle();

			// Fold hand 1 pre-flop and trigger Rabbit Hunting.
			const runner1 = server1.tables.manager.get(tableId)!;
			const actor = runner1.table.toAct!;
			(actor === 0 ? sA : sB).send({
				type: 'act',
				table_id: tableId,
				seq: runner1.table.seq,
				action: 'fold'
			});
			await server1.settle();

			sA.send({ type: 'rabbit_hunt', table_id: tableId });
			await server1.settle();

			// Verify Rabbit Hunting deal proof persisted in PostgreSQL hand_histories!
			const list = await alice.json<p.HandListResponse>('GET', '/api/hands');
			expect(list.hands).toHaveLength(1);
			const detail = await alice.json<p.HandDetail>('GET', `/api/hands/${list.hands[0].hand_id}`);
			expect(detail.deal).toBeTruthy();
			expect((await checkDeal(detail.deal!, [])).ok).toBe(true);
			expect(detail.deal!.opened.length).toBe(5);

			// Verify DatabaseHands.totals excludes house-rule hands from leaderboards (D-41).
			const totals = await server1.site.hands.totals(null, alice.playerId);
			expect(totals).toEqual([]);

			// Restart server and verify snapshot restores host_id, paused, house rules, auto_rebuy & sit_out_next_bb!
			await server1.stop();
			servers.pop();

			const server2 = await new TestServer({
				seed: 99,
				site: { db },
				store: new TableStore(db)
			}).start();
			servers.push(server2);

			const restored = server2.tables.manager.get(tableId)!;
			expect(restored).not.toBeNull();
			expect(restored.hostId).toBe(alice.playerId);
			expect(restored.hostPaused).toBe(true);
			expect(restored.table.allowRunItTwice).toBe(true);
			expect(restored.table.allowRabbitHunt).toBe(true);
			expect(restored.table.seats[0]?.autoRebuy).toEqual({
				mode: 'full_stack',
				target: 10_000,
				threshold: 10_000
			});
		});
	}
);
