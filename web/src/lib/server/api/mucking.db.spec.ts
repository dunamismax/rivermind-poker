// Voluntary mucking persistence in PostgreSQL (P8.1): a post-hand `show_cards`
// updates the stored `hand_histories.record` atomically so `DatabaseHands` returns
// the revealed cards and opens them in the verifiable deal proof.
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { checkDeal, shownCards } from '../../deal.ts';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import { Player, TestServer, tick, waitFor } from './tables.testing.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('voluntary mucking on PostgreSQL (P8.1)', () => {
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

	it('persists voluntary post-hand show_cards into PostgreSQL hand_histories', async () => {
		const release: (() => void)[] = [];
		const sleep = () =>
			new Promise<void>((resolve) => {
				release.push(resolve);
			});

		const server = await new TestServer({
			seed: 42,
			site: { db },
			store: new TableStore(db),
			runner: { handPause: 5, sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 10_000 });

		const sa = await alice.socket();
		const sb = await bob.socket();
		await sa.join(tableId);
		await sb.join(tableId);
		await server.settle();

		// Fold whoever acts first pre-flop so the other wins uncontested.
		let folderSeat = -1;
		for (const [seat, sock] of [
			[0, sa],
			[1, sb]
		] as const) {
			const latest = sock.latest.get(tableId);
			if (latest?.view.you.legal?.can_fold) {
				folderSeat = seat;
				sock.act(tableId, latest, 'fold');
				break;
			}
		}
		expect(folderSeat).toBeGreaterThanOrEqual(0);
		await waitFor(() => {
			sa.drain();
			sb.drain();
			return Boolean(sa.latest.get(tableId)?.view.hand?.result);
		});
		for (let i = 0; i < 4; i++) {
			await tick();
			await waitFor(() => !(server.tables.manager.get(tableId)?.lock.busy ?? false));
			sa.drain();
			sb.drain();
		}

		const winnerSeat = folderSeat === 0 ? 1 : 0;
		const [winner, loser] = winnerSeat === 0 ? [alice, bob] : [bob, alice];
		const sw = winnerSeat === 0 ? sa : sb;

		// Before show_cards, PostgreSQL hand history hides winner's cards from loser.
		const list = await loser.json<p.HandListResponse>('GET', '/api/hands');
		const handId = list.hands[0].hand_id;
		const before = await loser.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		expect(before.seats.find((s) => s.seat === winnerSeat)!.cards).toBeNull();
		expect(before.seats.find((s) => s.seat === winnerSeat)!.shown).toBe(false);

		// Winner sends show_cards during the pause -> TableStore updates hand_histories.record in PG.
		sw.send({ type: 'show_cards', table_id: tableId });
		await waitFor(() => {
			sa.drain();
			sb.drain();
			return sa.latest.get(tableId)?.view.hand?.result?.shown.includes(winnerSeat) ?? false;
		});
		for (let i = 0; i < 4; i++) {
			await tick();
			await waitFor(() => !(server.tables.manager.get(tableId)?.lock.busy ?? false));
			sa.drain();
			sb.drain();
		}

		const after = await loser.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		const revealedSeat = after.seats.find((s) => s.seat === winnerSeat)!;
		expect(revealedSeat.shown).toBe(true);
		expect(revealedSeat.cards).toEqual(sw.latest.get(tableId)!.view.seats[winnerSeat]!.cards);
		expect(after.text).toContain(`${winner.name} shows`);
		expect(await checkDeal(after.deal!, shownCards(after))).toMatchObject({ ok: true });

		for (const done of release.splice(0)) done();
	});
});
