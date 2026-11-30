// A burst of practice beside shared tables (P6A.5): 300 guests each start
// practice, play two hands and close the tab, forty at a time, on a server with
// room for fifty practice tables, while thirty shared tables are made and
// joined. Practice makes its own room by closing the tables nobody follows, so
// no request of either kind is refused. P7.3's load test runs the same burst on
// ubuntu-vm, through Caddy.
import { afterEach, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { Player, TestServer, type TableMessage } from './tables.testing.ts';

const GUESTS = 300;
const AT_ONCE = 40;
const MAX_PRACTICE = 50;
const SHARED = 30;

let server: TestServer | null = null;

afterEach(async () => {
	await server?.stop();
	server = null;
});

const handNo = (message: TableMessage): number => message.view.hand?.hand_no ?? 0;

it('lets 300 guests practise and go while shared tables are made and joined', async () => {
	const s = await new TestServer({
		tables: { maxPractice: MAX_PRACTICE, maxTables: SHARED }
	}).start();
	server = s;
	const refusals: string[] = [];
	let followed = 0;
	let mostFollowed = 0;

	async function practise(): Promise<void> {
		const guest = await Player.create(s);
		const response = await guest.request('POST', '/api/practice');
		if (response.status !== 200) {
			refusals.push(`practice ${response.status}: ${await response.text()}`);
			return;
		}
		const tableId = ((await response.json()) as p.PracticeResponse).table_id;
		const socket = await guest.socket();
		followed += 1;
		mostFollowed = Math.max(mostFollowed, followed);
		const first = handNo(await socket.join(tableId));
		await socket.playUntil(tableId, (m) => handNo(m) >= first + 2);
		// The tab closes: no leave, the table just stops being followed.
		socket.close();
		followed -= 1;
	}

	async function share(): Promise<void> {
		const [host, guest] = [await Player.create(s), await Player.create(s)];
		const made = await host.request('POST', '/api/tables', { seats: 2, bots: null });
		if (made.status !== 201) {
			refusals.push(`new table ${made.status}: ${await made.text()}`);
			return;
		}
		const tableId = ((await made.json()) as p.NewTableResponse).table_id;
		const seated = await guest.request('POST', `/api/tables/${tableId}/seat`, {});
		if (seated.status !== 200) refusals.push(`seat ${seated.status}: ${await seated.text()}`);
	}

	let started = 0;
	let shared = 0;
	async function worker(): Promise<void> {
		while (started < GUESTS) {
			started += 1;
			await practise();
			// Every tenth guest's turn, a shared table is made and joined beside the burst.
			if (started % 10 === 0 && shared < SHARED) {
				shared += 1;
				await share();
			}
		}
	}
	await Promise.all(Array.from({ length: AT_ONCE }, worker));
	await s.tables.settled();

	expect(refusals).toEqual([]);
	expect(started).toBe(GUESTS);
	expect(shared).toBe(SHARED);
	expect(mostFollowed).toBeLessThanOrEqual(AT_ONCE);
	expect(s.tables.openCount(true)).toBeLessThanOrEqual(MAX_PRACTICE);
	expect(s.tables.openCount(false)).toBe(SHARED);
}, 180_000);
