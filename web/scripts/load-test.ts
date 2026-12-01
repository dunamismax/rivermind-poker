// The load test (P7.3): people playing at shared tables with bots, and a burst of practice
// beside them (P6A.5), against a running site, timing every action from the moment it is sent
// to the moment the table's view shows it.
//
//   node scripts/load-test.ts --url http://127.0.0.1:4490 [--unit NAME] [--out results.json]
//
// It needs nothing beyond Node 26: fetch, and the WebSocket built into Node, which can send a
// cookie. Each simulated guest makes its own session (POST /api/session) from its own address,
// sent as X-Forwarded-For, which the site trusts only from loopback, as it does behind Caddy.
// So it is run on the host beside the site it loads, never against the live site from outside:
// there every guest would share this machine's address and meet the per-address limits.
//
// Steady load: --tables tables (default 20), alternately 6 and 9 seats, with RiverMind Hard,
// Medium and Easy in turn as the bots (--bots hard,medium,heuristic), each with --people people (default 5) who think for
// --think-min to --think-max seconds and then check, call, fold or now and then raise.
// The burst (P6A.5): after --burst-after seconds, --burst guests (default 300), --at-once at a
// time (40), each start practice, play two hands and close the tab, while every tenth makes a
// shared heads-up table and another guest takes its second seat (--shared, 30). The run lasts
// --minutes (5) or until the burst is over, whichever is later.
//
// With --unit, the site's systemd unit's memory is read every five seconds (run as root).
// It prints the round trips' percentiles, overall and during the burst, the refusals and
// errors, the hands dealt and the memory, and writes them as JSON to --out.
import { execFile } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { loadavg } from 'node:os';
import { parseArgs, promisify } from 'node:util';
import type * as p from '../src/lib/protocol-v2.ts';

const run = promisify(execFile);

const { values: options } = parseArgs({
	options: {
		url: { type: 'string' },
		tables: { type: 'string', default: '20' },
		people: { type: 'string', default: '5' },
		minutes: { type: 'string', default: '5' },
		'think-min': { type: 'string', default: '0.5' },
		'think-max': { type: 'string', default: '2' },
		burst: { type: 'string', default: '300' },
		'at-once': { type: 'string', default: '40' },
		shared: { type: 'string', default: '30' },
		'burst-after': { type: 'string', default: '60' },
		bots: { type: 'string', default: 'hard,medium,heuristic' },
		unit: { type: 'string' },
		out: { type: 'string' }
	}
});
if (!options.url) throw new Error('--url is required, such as http://127.0.0.1:4490');
const BASE = options.url.replace(/\/$/, '');
const WS_URL = BASE.replace(/^http/, 'ws') + '/ws';
const TABLES = Number(options.tables);
const PEOPLE = Number(options.people);
const MINUTES = Number(options.minutes);
const THINK = [Number(options['think-min']), Number(options['think-max'])];
const BURST = Number(options.burst);
const AT_ONCE = Number(options['at-once']);
const SHARED = Number(options.shared);
const BURST_AFTER = Number(options['burst-after']);
const BOTS = options.bots.split(',');

const now = (): number => performance.now();
const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));
const started = now();
const seconds = (): number => (now() - started) / 1000;

// --- What is measured. ----------------------------------------------------------------------

/** Each action's round trip in ms, with when it was sent (seconds into the run). */
const trips: { at: number; ms: number; burst: boolean }[] = [];
const refusals: string[] = [];
const errors = new Map<string, number>();
const memory: { at: number; current: number; peak: number | null }[] = [];
const load: { at: number; one: number }[] = [];
let burstWindow: [number, number] | null = null;
let practised = 0;
let sharedMade = 0;
let busted = 0;
const handsSeen = new Map<string, { first: number; last: number }>();

function countError(code: string): void {
	errors.set(code, (errors.get(code) ?? 0) + 1);
}

function percentile(sorted: number[], q: number): number | null {
	if (!sorted.length) return null;
	return sorted[Math.min(sorted.length - 1, Math.ceil(q * sorted.length) - 1)];
}

function summary(values: number[]) {
	const sorted = [...values].sort((a, b) => a - b);
	const round = (v: number | null) => (v === null ? null : Math.round(v * 10) / 10);
	return {
		count: sorted.length,
		p50: round(percentile(sorted, 0.5)),
		p95: round(percentile(sorted, 0.95)),
		p99: round(percentile(sorted, 0.99)),
		max: round(sorted.at(-1) ?? null)
	};
}

// --- A guest: a session from an address of its own. ------------------------------------------

let addresses = 0;

class Guest {
	readonly address: string;
	cookie = '';
	playerId = '';
	balance = 0;

	constructor() {
		addresses += 1;
		const n = addresses;
		this.address = `10.${(n >> 16) & 255}.${(n >> 8) & 255}.${n & 255}`;
	}

	static async create(): Promise<Guest> {
		const guest = new Guest();
		const response = await guest.request('POST', '/api/session');
		if (response.status !== 200) {
			throw new Error(`session ${response.status}: ${await response.text()}`);
		}
		const cookie = /rm_session=([^;]+)/.exec(response.headers.get('set-cookie') ?? '');
		if (!cookie) throw new Error('no session cookie was set');
		guest.cookie = `rm_session=${cookie[1]}`;
		const session = (await response.json()) as p.SessionResponse;
		guest.playerId = session.player_id;
		guest.balance = session.balance;
		return guest;
	}

	request(method: string, path: string, body?: unknown): Promise<Response> {
		const headers: Record<string, string> = { 'x-forwarded-for': this.address };
		if (this.cookie) headers.cookie = this.cookie;
		if (body !== undefined) headers['content-type'] = 'application/json';
		return fetch(BASE + path, {
			method,
			headers,
			body: body === undefined ? undefined : JSON.stringify(body)
		});
	}

	/** An open socket that has been welcomed. */
	connect(): Promise<Connection> {
		return Connection.open(this);
	}
}

/** One socket, playing every table it follows. */
class Connection {
	readonly socket: WebSocket;
	readonly guest: Guest;
	readonly tables = new Map<string, Seat>();
	closed = false;

	private constructor(socket: WebSocket, guest: Guest) {
		this.socket = socket;
		this.guest = guest;
	}

	static open(guest: Guest): Promise<Connection> {
		const socket = new WebSocket(WS_URL, {
			headers: { cookie: guest.cookie, 'x-forwarded-for': guest.address }
		} as unknown as string[]);
		const connection = new Connection(socket, guest);
		return new Promise((resolve, reject) => {
			const timer = setTimeout(() => reject(new Error('no welcome in 30 s')), 30_000);
			socket.onopen = () => connection.send({ type: 'hello', protocol: 2 });
			socket.onerror = () => countError('socket_error');
			socket.onclose = () => {
				connection.closed = true;
				clearTimeout(timer);
				reject(new Error('the socket closed before the welcome'));
			};
			socket.onmessage = (event) => {
				const message = JSON.parse(String(event.data)) as { type: string };
				if (message.type === 'welcome') {
					clearTimeout(timer);
					socket.onclose = () => (connection.closed = true);
					socket.onmessage = (next) => connection.receive(JSON.parse(String(next.data)));
					resolve(connection);
				}
			};
		});
	}

	send(message: object): void {
		if (!this.closed) this.socket.send(JSON.stringify(message));
	}

	receive(message: { type: string; table_id?: string | null }): void {
		if (message.type === 'error') {
			const error = message as p.ErrorMessage;
			countError(error.code);
			if (error.table_id) this.tables.get(error.table_id)?.refused();
		} else if (message.type === 'table') {
			const table = message as p.TableMessage;
			this.tables.get(table.table_id)?.update(table);
		}
	}

	/** Follow a table and play its turns; resolves with its first view. */
	follow(tableId: string, burst = false): Promise<Seat> {
		const seat = new Seat(this, tableId, burst);
		this.tables.set(tableId, seat);
		this.send({ type: 'join_table', table_id: tableId });
		return seat.first.then(() => seat);
	}

	close(): void {
		this.closed = true;
		this.socket.close();
	}
}

/** One person's seat at one table: answers each turn after a moment's thought. */
class Seat {
	latest: p.TableMessage | null = null;
	/** The turn last answered or being thought about. */
	answered = 0;
	/** The action in flight: the view's seq it was sent on, and when. */
	pending: { seq: number; sent: number; at: number } | null = null;
	readonly first: Promise<void>;
	private arrived!: () => void;
	private waiters: { test: (m: p.TableMessage) => boolean; resolve: () => void }[] = [];
	private wasBusted = false;
	private sat = false;
	readonly connection: Connection;
	readonly tableId: string;
	readonly burst: boolean;

	constructor(connection: Connection, tableId: string, burst: boolean) {
		this.connection = connection;
		this.tableId = tableId;
		this.burst = burst;
		this.first = new Promise((resolve) => (this.arrived = resolve));
	}

	update(message: p.TableMessage): void {
		const view = message.view;
		if (this.latest === null) this.arrived();
		this.latest = message;
		const hand = view.hand?.hand_no;
		if (hand !== undefined && !this.burst) {
			const seen = handsSeen.get(this.tableId);
			if (!seen) handsSeen.set(this.tableId, { first: hand, last: hand });
			else seen.last = Math.max(seen.last, hand);
		}
		if (this.pending !== null && view.seq > this.pending.seq) {
			trips.push({ at: this.pending.at, ms: now() - this.pending.sent, burst: this.burst });
			this.pending = null;
		}
		// A seat a bot is giving up is held until its hand ends; then the person buys in and
		// sits, as a page does (connection.svelte.ts's #sitWhenReady).
		const hold = view.you.hold;
		if (view.you.seat === null && hold?.ready && !this.sat) {
			this.sat = true;
			const most = view.settings.max_buy_in;
			const buyIn = Math.min(most, this.connection.guest.balance || most);
			this.connection.send({ type: 'sit', table_id: this.tableId, seat: hold.seat, buy_in: buyIn });
		}
		const me = view.you.seat;
		if (me !== null && !view.practice && view.seats[me]?.stack === 0 && !this.wasBusted) {
			this.wasBusted = true;
			busted += 1;
		}
		const turn = view.turn;
		if (view.you.legal !== null && turn !== null && turn.seq > this.answered) {
			this.answered = turn.seq;
			const think = this.burst ? 0.3 : THINK[0] + Math.random() * (THINK[1] - THINK[0]);
			setTimeout(() => this.act(turn.seq), think * 1000);
		}
		this.waiters = this.waiters.filter((waiter) => {
			if (!waiter.test(message)) return true;
			waiter.resolve();
			return false;
		});
	}

	refused(): void {
		this.pending = null;
	}

	private act(turnSeq: number): void {
		const view = this.latest?.view;
		if (!view || view.turn?.seq !== turnSeq || view.you.legal === null) return;
		const legal = view.you.legal;
		const big = view.settings.big_blind;
		let action: p.ActionKind = 'fold';
		let amount: number | null = null;
		if (legal.raise_kind !== null && Math.random() < 0.12 && legal.min_to <= 20 * big) {
			action = legal.raise_kind;
			amount = legal.min_to;
		} else if (legal.can_check) action = 'check';
		else if (legal.call <= 10 * big || !legal.can_fold) action = 'call';
		const message: p.ActMessage = { type: 'act', table_id: this.tableId, seq: view.seq, action };
		if (amount !== null) message.amount = amount;
		this.pending = { seq: view.seq, sent: now(), at: seconds() };
		this.connection.send(message);
	}

	/** Resolves once a view at this table passes `test`. */
	until(test: (m: p.TableMessage) => boolean, limitMs: number): Promise<void> {
		if (this.latest && test(this.latest)) return Promise.resolve();
		return new Promise((resolve, reject) => {
			const timer = setTimeout(() => reject(new Error(`no such view in ${limitMs} ms`)), limitMs);
			this.waiters.push({
				test,
				resolve: () => {
					clearTimeout(timer);
					resolve();
				}
			});
		});
	}
}

// --- Steady load. -----------------------------------------------------------------------------

const steady: Connection[] = [];

async function seatTable(index: number): Promise<void> {
	const seats = index % 2 === 0 ? 6 : 9;
	const bots = BOTS[index % BOTS.length];
	const host = await Guest.create();
	const made = await host.request('POST', '/api/tables', { seats, bots });
	if (made.status !== 201) {
		refusals.push(`steady table ${made.status}: ${await made.text()}`);
		return;
	}
	const tableId = ((await made.json()) as p.NewTableResponse).table_id;
	const people = [host];
	for (let n = 1; n < PEOPLE; n++) {
		const guest = await Guest.create();
		const seated = await guest.request('POST', `/api/tables/${tableId}/seat`, {});
		if (seated.status !== 200) {
			refusals.push(`steady seat ${seated.status}: ${await seated.text()}`);
			continue;
		}
		people.push(guest);
	}
	for (const person of people) {
		const connection = await person.connect();
		steady.push(connection);
		await connection.follow(tableId);
	}
}

// --- The burst (P6A.5). -----------------------------------------------------------------------

async function practise(): Promise<void> {
	const guest = await Guest.create();
	const response = await guest.request('POST', '/api/practice', {});
	if (response.status !== 200) {
		refusals.push(`practice ${response.status}: ${await response.text()}`);
		return;
	}
	const tableId = ((await response.json()) as p.PracticeResponse).table_id;
	const connection = await guest.connect();
	try {
		const seat = await connection.follow(tableId, true);
		const first = seat.latest?.view.hand?.hand_no ?? 0;
		await seat.until((m) => (m.view.hand?.hand_no ?? 0) >= first + 2, 120_000);
		practised += 1;
	} catch (error) {
		refusals.push(`practice play: ${(error as Error).message}`);
	} finally {
		// The tab closes: no leave, the table just stops being followed.
		connection.close();
	}
}

async function share(): Promise<void> {
	const [host, guest] = [await Guest.create(), await Guest.create()];
	const made = await host.request('POST', '/api/tables', { seats: 2, bots: null });
	if (made.status !== 201) {
		refusals.push(`shared table ${made.status}: ${await made.text()}`);
		return;
	}
	const tableId = ((await made.json()) as p.NewTableResponse).table_id;
	const seated = await guest.request('POST', `/api/tables/${tableId}/seat`, {});
	if (seated.status !== 200) refusals.push(`shared seat ${seated.status}: ${await seated.text()}`);
	else sharedMade += 1;
}

async function burst(): Promise<void> {
	let begun = 0;
	let shared = 0;
	const worker = async () => {
		while (begun < BURST) {
			begun += 1;
			await practise();
			if (begun % 10 === 0 && shared < SHARED) {
				shared += 1;
				await share();
			}
		}
	};
	const from = seconds();
	await Promise.all(Array.from({ length: AT_ONCE }, worker));
	burstWindow = [from, seconds()];
}

// --- Memory and load. -------------------------------------------------------------------------

async function sample(): Promise<void> {
	load.push({ at: seconds(), one: loadavg()[0] });
	if (!options.unit) return;
	try {
		const { stdout } = await run('systemctl', [
			'show',
			'-p',
			'MemoryCurrent',
			'-p',
			'MemoryPeak',
			options.unit
		]);
		const value = (key: string) => {
			const found = new RegExp(`^${key}=(\\d+)$`, 'm').exec(stdout);
			return found ? Number(found[1]) : null;
		};
		const current = value('MemoryCurrent');
		if (current !== null) memory.push({ at: seconds(), current, peak: value('MemoryPeak') });
	} catch {
		// systemctl is missing or the unit is gone: no memory sample.
	}
}

// --- The run. ---------------------------------------------------------------------------------

const sampler = setInterval(() => void sample(), 5_000);
await sample();
console.log(`seating ${TABLES} tables of ${PEOPLE} people at ${BASE}`);
for (let index = 0; index < TABLES; index++) await seatTable(index);
console.log(`${steady.length} people seated in ${seconds().toFixed(1)} s`);

const bursting = (async () => {
	if (BURST <= 0) return;
	await sleep(Math.max(0, BURST_AFTER - seconds()) * 1000);
	console.log(`burst: ${BURST} guests, ${AT_ONCE} at a time, at ${seconds().toFixed(0)} s`);
	await burst();
	console.log(`burst over at ${seconds().toFixed(0)} s`);
})();
const progress = setInterval(() => {
	const recent = trips.filter((t) => t.at > seconds() - 30).map((t) => t.ms);
	const s = summary(recent);
	console.log(
		`${seconds().toFixed(0)} s: ${trips.length} actions, last 30 s p95 ${s.p95} ms, ` +
			`${practised} practised, ${refusals.length} refused`
	);
}, 30_000);
await Promise.all([bursting, sleep(MINUTES * 60_000)]);
clearInterval(progress);
clearInterval(sampler);
await sample();
for (const connection of steady) connection.close();

const hands = [...handsSeen.values()].reduce((total, s) => total + s.last - s.first, 0);
// Set inside burst(), which the compiler does not follow.
const span = burstWindow as [number, number] | null;
const inBurst = span ? trips.filter((t) => t.at >= span[0] && t.at <= span[1]) : [];
const result = {
	url: BASE,
	seconds: Math.round(seconds()),
	steady: { tables: TABLES, people: steady.length, think: THINK, hands, busted },
	trips: {
		all: summary(trips.map((t) => t.ms)),
		steady: summary(trips.filter((t) => !t.burst).map((t) => t.ms)),
		practice: summary(trips.filter((t) => t.burst).map((t) => t.ms)),
		duringBurst: summary(inBurst.map((t) => t.ms))
	},
	burst: {
		guests: BURST,
		atOnce: AT_ONCE,
		practised,
		shared: sharedMade,
		window: span?.map((s) => Math.round(s)) ?? null
	},
	refusals,
	errors: Object.fromEntries(errors),
	memory: memory.length
		? {
				unit: options.unit,
				maxCurrentMB: Math.round(Math.max(...memory.map((m) => m.current)) / 2 ** 20),
				peakMB: memory.at(-1)!.peak === null ? null : Math.round(memory.at(-1)!.peak! / 2 ** 20),
				samples: memory.map((m) => [Math.round(m.at), Math.round(m.current / 2 ** 20)])
			}
		: null,
	loadAverage: { max: Math.max(...load.map((l) => l.one)) }
};
console.log(
	JSON.stringify(
		{ ...result, memory: result.memory && { ...result.memory, samples: undefined } },
		null,
		2
	)
);
if (options.out) writeFileSync(options.out, JSON.stringify(result, null, 2) + '\n');
process.exit(0);
