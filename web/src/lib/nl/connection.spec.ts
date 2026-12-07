import { describe, expect, it } from 'vitest';
import type { TableView } from '../protocol-v2.ts';
import {
	CLOSED_TABLE_MESSAGE,
	LEGACY_CLOSED_MESSAGE,
	LEGACY_SEAT_KEY,
	MAX_OPEN_TABLES,
	NlConnection,
	LEGACY_PLAYER_KEY,
	TAB_ACTIVE_KEY,
	TAB_TABLES_KEY,
	TABLE_KEY,
	backoff,
	type SocketLike
} from './connection.svelte.ts';

class MockSocket implements SocketLike {
	readyState = 0;
	sent: Record<string, unknown>[] = [];
	closed = false;
	onopen: ((event: unknown) => void) | null = null;
	onmessage: ((event: { data: unknown }) => void) | null = null;
	onclose: ((event: unknown) => void) | null = null;
	send(data: string) {
		this.sent.push(JSON.parse(data));
	}
	close() {
		this.closed = true;
	}
	open() {
		this.readyState = 1;
		this.onopen?.({});
	}
	receive(message: unknown) {
		this.onmessage?.({ data: JSON.stringify(message) });
	}
	drop() {
		this.readyState = 3;
		this.onclose?.({});
	}
}

class MemoryStorage {
	items = new Map<string, string>();
	getItem(key: string) {
		return this.items.get(key) ?? null;
	}
	setItem(key: string, value: string) {
		this.items.set(key, value);
	}
	removeItem(key: string) {
		this.items.delete(key);
	}
}

const SESSION = { player_id: 'p_1', name: 'Quiet Heron 42', created: false, balance: 20000 };

function view(seq: number, legal = true): TableView {
	return {
		table_id: 't1',
		name: 'Table',
		seq,
		server_time: 1000,
		settings: {
			seat_count: 2,
			small_blind: 50,
			big_blind: 100,
			ante: 0,
			min_buy_in: 4000,
			max_buy_in: 10000,
			action_seconds: 20,
			time_bank_seconds: 30
		},
		seats: [null, null],
		hand: null,
		turn: null,
		you: {
			player_id: 'p_1',
			seat: 0,
			legal: legal
				? {
						can_fold: true,
						can_check: false,
						call: 50,
						raise_kind: 'raise',
						min_to: 200,
						max_to: 10000
					}
				: null,
			time_bank: 30,
			pending_rebuy: 0,
			sitting_out: false,
			sitting_out_next: false,
			hold: null,
			waitlist_position: null
		},
		private: false,
		invite: null,
		holds: [],
		waitlist: 0
	};
}

function setup(saved = true, tableStatus = 201) {
	const sockets: MockSocket[] = [];
	const timers: (() => void)[] = [];
	const storage = new MemoryStorage();
	if (saved) storage.setItem(TABLE_KEY, JSON.stringify('t1'));
	const requests: { url: string; init?: RequestInit }[] = [];
	const fetcher = (async (url: string, init?: RequestInit) => {
		requests.push({ url, init });
		if (url === '/api/session') return new Response(JSON.stringify(SESSION), { status: 200 });
		if (url === '/api/wallet') {
			return new Response(JSON.stringify({ balance: 12000, notice: 'Play money', entries: [] }));
		}
		if (url === '/api/relations' || url.startsWith('/api/relations/')) {
			const players =
				init?.method === 'PUT'
					? [{ ref: 'r_bob', name: 'Bold Badger 3', kind: JSON.parse(String(init.body)).kind }]
					: [];
			return new Response(JSON.stringify({ players }));
		}
		if (url === '/api/reports')
			return new Response(JSON.stringify({ recorded: true }), { status: 201 });
		if (url === '/api/practice') {
			const practice = { table_id: 'tp', seat: 0, created: true, bot: 'heuristic', stack: 10000 };
			return new Response(JSON.stringify(practice));
		}
		if (url === '/api/quick-seat') {
			const hold = { seat: 1, name: 'Quiet Heron 42', ready: false, until: null };
			return new Response(JSON.stringify({ table_id: 't3', seat: 1, seated: false, hold }));
		}
		if (url === '/api/tournaments') {
			return new Response(JSON.stringify({ table_id: 'mtt_1', seat: 0, invite: 'priv-code-123' }), {
				status: 201
			});
		}
		if (tableStatus === 401) {
			tableStatus = 201; // the retry after a new session succeeds
			return new Response(JSON.stringify({ detail: 'Your session has ended.' }), { status: 401 });
		}
		return new Response(JSON.stringify({ table_id: 't2', seat: 0 }), { status: 201 });
	}) as typeof fetch;
	const connection = new NlConnection({
		connect: () => {
			const socket = new MockSocket();
			sockets.push(socket);
			return socket;
		},
		storage,
		fetcher,
		setTimer: (callback) => timers.push(callback),
		clearTimer: () => {},
		now: () => 1002.5
	});
	return { connection, sockets, timers, storage, requests };
}

describe('NlConnection', () => {
	it('quick-seats, and sits as soon as the held seat is ready', async () => {
		const { connection, sockets, requests } = setup(false);
		await connection.start();
		await connection.quickSeat({ seats: 6, big_blind: null, buy_in: null });
		const quick = requests.find((r) => r.url === '/api/quick-seat');
		expect(JSON.parse(String(quick?.init?.body))).toEqual({
			seats: 6,
			big_blind: null,
			buy_in: null
		});
		expect(connection.tableId).toBe('t3');
		const socket = sockets[0];
		socket.open();
		const watching = (ready: boolean, seat: number | null = null): TableView => {
			const v = { ...view(3, false), table_id: 't3' };
			v.you = {
				...v.you,
				seat,
				hold: seat === null ? { seat: 1, name: 'Q', ready, until: ready ? 1060 : null } : null
			};
			return v;
		};
		// A bot finishes its hand first: nothing is sent yet.
		socket.receive({ type: 'table', table_id: 't3', view: watching(false), events: [] });
		expect(socket.sent.map((m) => m.type)).toEqual(['hello', 'join_table']);
		// Ready: the page buys in for as much as fits (the 10,000 maximum here) and sits.
		socket.receive({ type: 'table', table_id: 't3', view: watching(true), events: [] });
		expect(socket.sent.at(-1)).toEqual({ type: 'sit', table_id: 't3', seat: 1, buy_in: 10000 });
		socket.receive({ type: 'table', table_id: 't3', view: watching(false, 1), events: [] });
		socket.receive({ type: 'table', table_id: 't3', view: watching(true), events: [] });
		expect(socket.sent.filter((m) => m.type === 'sit')).toHaveLength(1); // only once
	});

	it('starts a session, says hello and joins the saved table, then keeps the newest view', async () => {
		const { connection, sockets, requests } = setup();
		expect(await connection.start()).toBe(true);
		expect(requests.map((r) => r.url)).toEqual(['/api/session', '/api/relations']);
		expect(requests[0].init?.method).toBe('POST');
		expect(requests[0].init?.credentials).toBe('same-origin');
		expect(JSON.parse(String(requests[0].init?.body))).toEqual({});
		expect(connection.player).toEqual({ player_id: 'p_1', name: 'Quiet Heron 42' });
		expect(connection.balance).toBe(20000);
		const socket = sockets[0];
		socket.open();
		// The cookie authenticates the socket: no token is ever sent.
		expect(socket.sent).toEqual([
			{ type: 'hello', protocol: 2 },
			{ type: 'join_table', table_id: 't1' }
		]);
		socket.receive({ type: 'welcome', protocol: 2, player_id: 'p_1', name: 'Quiet Heron 42' });
		socket.receive({
			type: 'table',
			table_id: 't1',
			view: view(5),
			events: [{ seq: 5, kind: 'turn', seat: 0 }]
		});
		expect(connection.status).toBe('open');
		expect(connection.view?.seq).toBe(5);
		expect(connection.log).toHaveLength(1);
		expect(connection.clockOffset).toBe(2.5);
		socket.receive({ type: 'table', table_id: 'other', view: view(9), events: [] });
		expect(connection.view?.seq).toBe(5); // another table's message is ignored
	});

	it('logs each event with the name in its seat at the time', async () => {
		const { connection, sockets } = setup();
		await connection.start();
		const socket = sockets[0];
		socket.open();
		const seat = (name: string, kind: 'human' | 'bot') => ({
			...{ seat: 1, name, kind, bot: kind === 'bot' ? 'random' : null, stack: 5000, bet: 0 },
			...{ ref: kind === 'bot' ? null : 'r_1' },
			...{ in_hand: false, folded: false, all_in: false, sitting_out: false, leaving: false },
			...{ connected: true, has_cards: false, cards: null }
		});
		const withSeat = (seq: number, info: ReturnType<typeof seat>): TableView => ({
			...view(seq, false),
			seats: [null, info]
		});
		socket.receive({
			type: 'table',
			table_id: 't1',
			view: withSeat(4, seat('Bot 2', 'bot')),
			events: []
		});
		// The bot gives up its seat and a person sits down in it.
		socket.receive({
			type: 'table',
			table_id: 't1',
			view: withSeat(6, seat('Quiet Heron 42', 'human')),
			events: [
				{ seq: 5, kind: 'left', seat: 1, amount: 5000 },
				{ seq: 6, kind: 'seated', seat: 1, name: 'Quiet Heron 42', amount: 5000 }
			]
		});
		expect(connection.log.map((e) => [e.kind, e.who])).toEqual([
			['left', 'Bot 2'],
			['seated', 'Quiet Heron 42']
		]);
	});

	it('sends actions with the view seq, one at a time', async () => {
		const { connection, sockets } = setup();
		await connection.start();
		const socket = sockets[0];
		socket.open();
		socket.receive({ type: 'table', table_id: 't1', view: view(7), events: [] });
		expect(connection.act('raise', 400)).toBe(true);
		expect(connection.act('fold')).toBe(false); // waiting for the answer
		expect(socket.sent.at(-1)).toEqual({
			type: 'act',
			table_id: 't1',
			seq: 7,
			action: 'raise',
			amount: 400
		});
		socket.receive({
			type: 'error',
			code: 'stale',
			message: 'that action was for an earlier turn',
			table_id: 't1'
		});
		expect(connection.pending).toBe(false);
		expect(connection.notice?.text).toMatch(/earlier turn/);
		expect(socket.sent.at(-1)).toEqual({ type: 'refresh', table_id: 't1' });
		socket.receive({ type: 'table', table_id: 't1', view: view(8, false), events: [] });
		expect(connection.act('fold')).toBe(false); // not our turn
	});

	it('reconnects with backoff and rejoins', async () => {
		const { connection, sockets, timers } = setup();
		await connection.start();
		sockets[0].open();
		sockets[0].drop();
		expect(connection.status).toBe('closed');
		expect(timers).toHaveLength(1);
		timers[0]();
		expect(sockets).toHaveLength(2);
		sockets[1].open();
		expect(sockets[1].sent.map((m) => m.type)).toEqual(['hello', 'join_table']);
		expect(backoff(0)).toBe(1000);
		expect(backoff(5)).toBe(8000);
	});

	it('forgets a closed table but keeps the player', async () => {
		const { connection, sockets, storage } = setup();
		await connection.start();
		sockets[0].open();
		sockets[0].receive({ type: 'error', code: 'unknown_table', message: 'gone', table_id: 't1' });
		expect(connection.tableId).toBeNull();
		expect(connection.closedMessage).toBe(CLOSED_TABLE_MESSAGE);
		expect(storage.getItem(TABLE_KEY)).toBeNull();
		expect(connection.player?.player_id).toBe('p_1');
	});

	it('returns to the lobby with the server’s message when the session has ended', async () => {
		const { connection, sockets, storage } = setup();
		await connection.start();
		sockets[0].open();
		const message = 'Your session has ended. Reload the page to start a new one.';
		sockets[0].receive({ type: 'error', code: 'unauthorized', message, table_id: null });
		expect(connection.tableId).toBeNull();
		expect(connection.player).toBeNull();
		expect(connection.closedMessage).toBe(message);
		expect(storage.getItem(TABLE_KEY)).toBeNull();
	});

	it('moves a Phase 3 player onto a session cookie once', async () => {
		const { connection, storage, requests } = setup();
		storage.setItem(
			LEGACY_PLAYER_KEY,
			JSON.stringify({ player_id: 'p_1', name: 'Guest 1234', token: 'p_1.sig' })
		);
		await connection.start();
		expect(JSON.parse(String(requests[0].init?.body))).toEqual({ legacy_token: 'p_1.sig' });
		expect(storage.getItem(LEGACY_PLAYER_KEY)).toBeNull();
		expect(connection.tableId).toBe('t1');
	});

	it('still rejoins the saved table when the session request fails', async () => {
		const sockets: MockSocket[] = [];
		const storage = new MemoryStorage();
		storage.setItem(TABLE_KEY, JSON.stringify('t1'));
		const connection = new NlConnection({
			connect: () => {
				const socket = new MockSocket();
				sockets.push(socket);
				return socket;
			},
			storage,
			fetcher: (async () => new Response('', { status: 503 })) as typeof fetch
		});
		expect(await connection.start()).toBe(true);
		expect(connection.player).toBeNull();
		sockets[0].open();
		sockets[0].receive({ type: 'welcome', protocol: 2, player_id: 'p_1', name: 'Quiet Heron 42' });
		expect(connection.player).toEqual({ player_id: 'p_1', name: 'Quiet Heron 42' });
	});

	it('starts a session once, then starts tables with its cookie', async () => {
		const { connection, sockets, requests, storage } = setup(false);
		expect(await connection.start()).toBe(false);
		await connection.newTable({ seats: 6, bots: 'heuristic' });
		expect(requests.map((r) => r.url)).toEqual([
			'/api/session',
			'/api/relations',
			'/api/tables',
			'/api/wallet'
		]);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(connection.balance).toBe(12000); // the buy-in left the wallet
		expect(new Headers(requests[2].init?.headers).get('Authorization')).toBeNull();
		expect(requests[2].init?.credentials).toBe('same-origin');
		expect(JSON.parse(String(requests[2].init?.body))).toEqual({ seats: 6, bots: 'heuristic' });
		expect(connection.tableId).toBe('t2');
		expect(JSON.parse(storage.getItem(TABLE_KEY) ?? 'null')).toBe('t2');
		await connection.newTable({ seats: 2 });
		expect(requests.filter((r) => r.url === '/api/session')).toHaveLength(1);
		expect(sockets.at(-2)?.closed).toBe(true); // the old socket was closed
	});

	it('practises in one request, keeps the practice table and refills only there', async () => {
		const { connection, sockets, requests, storage } = setup(false);
		await connection.start();
		await connection.practice();
		const call = requests.find((r) => r.url === '/api/practice');
		expect(call?.init?.method).toBe('POST');
		expect(connection.tableId).toBe('tp');
		expect(JSON.parse(storage.getItem(TABLE_KEY) ?? 'null')).toBe('tp');
		const socket = sockets[0];
		socket.open();
		// Asking again while there keeps the same socket.
		await connection.practice();
		expect(sockets).toHaveLength(1);
		const regular = { ...view(4, false), table_id: 'tp' };
		socket.receive({ type: 'table', table_id: 'tp', view: regular, events: [] });
		expect(connection.refill()).toBe(false);
		socket.receive({
			type: 'table',
			table_id: 'tp',
			view: { ...regular, practice: true },
			events: []
		});
		expect(connection.refill()).toBe(true);
		expect(socket.sent.at(-1)).toEqual({ type: 'rebuy', table_id: 'tp', amount: 10000 });
		// The wallet is never read for practice.
		expect(requests.filter((r) => r.url === '/api/wallet')).toHaveLength(0);
	});

	it('starts a new session and retries when the old one has ended', async () => {
		const { connection, requests } = setup(false, 401);
		await connection.start();
		await connection.newTable({ seats: 2 });
		expect(requests.map((r) => r.url).filter((url) => url !== '/api/wallet')).toEqual([
			'/api/session',
			'/api/relations',
			'/api/tables',
			'/api/session',
			'/api/tables'
		]);
		expect(connection.tableId).toBe('t2');
	});

	it('tells a returning short-deck player that their table closed', async () => {
		const { connection, storage, sockets } = setup(false);
		storage.setItem(LEGACY_SEAT_KEY, JSON.stringify({ table_id: 'old', token: 'x' }));
		expect(await connection.start()).toBe(false);
		expect(connection.closedMessage).toBe(LEGACY_CLOSED_MESSAGE);
		expect(storage.getItem(LEGACY_SEAT_KEY)).toBeNull();
		expect(sockets).toHaveLength(0);
	});

	it('leaves the table on request', async () => {
		const { connection, sockets, storage } = setup();
		await connection.start();
		sockets[0].open();
		connection.leave();
		expect(sockets[0].sent.at(-1)).toEqual({ type: 'leave_table', table_id: 't1' });
		expect(sockets[0].closed).toBe(true);
		expect(storage.getItem(TABLE_KEY)).toBeNull();
		expect(connection.tableId).toBeNull();
	});

	it('shows reactions beside their seat for a moment, and sends preset ones', async () => {
		const { connection, sockets, timers } = setup();
		await connection.start();
		const socket = sockets[0];
		socket.open();
		socket.receive({ type: 'table', table_id: 't1', view: view(5), events: [] });
		expect(connection.react('nice_hand')).toBe(true);
		expect(socket.sent.at(-1)).toEqual({ type: 'react', table_id: 't1', reaction: 'nice_hand' });
		const reaction = {
			type: 'reaction',
			table_id: 't1',
			name: 'Bob',
			ref: 'r_bob',
			reaction: 'wow',
			text: 'Wow'
		};
		socket.receive({ ...reaction, seat: 1 });
		socket.receive({ ...reaction, table_id: 'other', seat: 0 });
		expect(Object.keys(connection.reactions)).toEqual(['1']);
		expect(connection.reactions[1].text).toBe('Wow');
		// A newer reaction from the same seat outlasts the older one's timer.
		socket.receive({ ...reaction, seat: 1, reaction: 'thanks', text: 'Thanks' });
		timers.at(-2)?.();
		expect(connection.reactions[1].text).toBe('Thanks');
		timers.at(-1)?.();
		expect(connection.reactions).toEqual({});
		// A refused reaction shows its message without asking for the view again.
		const sent = socket.sent.length;
		socket.receive({
			type: 'error',
			code: 'rate_limited',
			message: 'Wait a moment.',
			table_id: 't1'
		});
		expect(connection.notice?.text).toBe('Wait a moment.');
		expect(socket.sent).toHaveLength(sent);
	});

	it('mutes, blocks and reports the person in a seat', async () => {
		const { connection, sockets, requests } = setup();
		await connection.start();
		sockets[0].open();
		sockets[0].receive({
			type: 'reaction',
			table_id: 't1',
			seat: 1,
			name: 'Bob',
			ref: 'r_bob',
			reaction: 'wow',
			text: 'Wow'
		});
		await connection.relate(1, 'mute');
		const put = requests.find((r) => r.init?.method === 'PUT');
		expect(put?.url).toBe('/api/relations');
		expect(JSON.parse(String(put?.init?.body))).toEqual({ table_id: 't1', seat: 1, kind: 'mute' });
		expect(connection.relationOf('r_bob')).toBe('mute');
		expect(connection.relationOf('r_carol')).toBeNull();
		expect(connection.reactions).toEqual({}); // the muted player's reaction goes at once
		await connection.unrelate('r_bob');
		expect(requests.at(-1)?.url).toBe('/api/relations/r_bob');
		expect(requests.at(-1)?.init?.method).toBe('DELETE');
		expect(connection.relations).toEqual([]);
		expect(await connection.report(1, 'collusion')).toBe(true);
		const report = requests.find((r) => r.url === '/api/reports');
		expect(JSON.parse(String(report?.init?.body))).toEqual({
			table_id: 't1',
			seat: 1,
			reason: 'collusion'
		});
	});

	it('stores private MTT invite codes on creation and refreshes balance after rebuy', async () => {
		const { connection, sockets, timers, requests } = setup();
		await connection.start();
		const created = await connection.newTournament({
			seats: 6,
			buy_in: 0,
			level_seconds: 180,
			bots: 'heuristic',
			private: true,
			kind: 'mtt',
			field: 12
		});
		expect(created.invite).toBe('priv-code-123');
		expect(connection.privateTournamentInvites).toEqual({ mtt_1: 'priv-code-123' });
		connection.clearPrivateTournamentInvite('mtt_1');
		expect(connection.privateTournamentInvites).toEqual({});

		sockets[0].open();
		sockets[0].receive({ type: 'table', table_id: 't1', view: view(2), events: [] });
		const walletsBefore = requests.filter((r) => r.url === '/api/wallet').length;
		expect(connection.rebuy(500)).toBe(true);
		timers.at(-1)?.();
		await Promise.resolve();
		expect(requests.filter((r) => r.url === '/api/wallet').length).toBe(walletsBefore + 1);
	});

	it('isolates per-tab routing via sessionStorage and prioritizes deep-linked ?table= ids (P13.4)', async () => {
		const sharedLocal = new MemoryStorage();
		sharedLocal.setItem(TABLE_KEY, JSON.stringify('t_other_tab'));
		const tab1Session = new MemoryStorage();
		tab1Session.setItem(TAB_TABLES_KEY, JSON.stringify(['t_tab1']));
		tab1Session.setItem(TAB_ACTIVE_KEY, JSON.stringify('t_tab1'));

		const sockets1: MockSocket[] = [];
		const fetcher = (async (url: string) => {
			if (url === '/api/session') return new Response(JSON.stringify(SESSION), { status: 200 });
			if (url === '/api/relations')
				return new Response(JSON.stringify({ players: [] }), { status: 200 });
			return new Response('{}', { status: 200 });
		}) as typeof fetch;

		// Tab 1 reloads with its own sessionStorage table, ignoring localStorage written by Tab 2.
		const tab1 = new NlConnection({
			connect: () => {
				const s = new MockSocket();
				sockets1.push(s);
				return s;
			},
			storage: sharedLocal,
			sessionStorage: tab1Session,
			fetcher
		});
		expect(await tab1.start()).toBe(true);
		expect(tab1.tableId).toBe('t_tab1');
		expect(tab1.openTables).toEqual(['t_tab1']);

		// A deep link `/?table=t_push` takes priority over both localStorage and sessionStorage.
		const tab2Session = new MemoryStorage();
		const sockets2: MockSocket[] = [];
		const tab2 = new NlConnection({
			connect: () => {
				const s = new MockSocket();
				sockets2.push(s);
				return s;
			},
			storage: sharedLocal,
			sessionStorage: tab2Session,
			fetcher
		});
		expect(await tab2.start('t_push')).toBe(true);
		expect(tab2.tableId).toBe('t_push');
		expect(tab2.openTables).toEqual(['t_push']);
		sockets2[0].open();
		expect(sockets2[0].sent).toContainEqual({ type: 'join_table', table_id: 't_push' });
	});

	it('follows up to 4 open tables on one socket with scoped slots and partial leave (P13.4)', async () => {
		const sockets: MockSocket[] = [];
		const storage = new MemoryStorage();
		const tabStorage = new MemoryStorage();
		let createdCount = 0;
		const fetcher = (async (url: string) => {
			if (url === '/api/session') return new Response(JSON.stringify(SESSION), { status: 200 });
			if (url === '/api/relations')
				return new Response(JSON.stringify({ players: [] }), { status: 200 });
			if (url === '/api/wallet') {
				return new Response(JSON.stringify({ balance: 12000, notice: 'Play money', entries: [] }), {
					status: 200
				});
			}
			if (url === '/api/tables') {
				createdCount += 1;
				return new Response(JSON.stringify({ table_id: `t${createdCount}`, seat: 0 }), {
					status: 201
				});
			}
			return new Response('{}', { status: 200 });
		}) as typeof fetch;

		const connection = new NlConnection({
			connect: () => {
				const s = new MockSocket();
				sockets.push(s);
				return s;
			},
			storage,
			sessionStorage: tabStorage,
			fetcher
		});

		await connection.start();
		await connection.newTable({ seats: 2 });
		sockets[0].open();
		expect(connection.openTables).toEqual(['t1']);

		// Add tables 2, 3 and 4 via openLobbyToAdd on the exact same WebSocket.
		for (let i = 2; i <= MAX_OPEN_TABLES; i++) {
			connection.openLobbyToAdd();
			expect(connection.browsingLobby).toBe(true);
			await connection.newTable({ seats: 2 });
			expect(connection.browsingLobby).toBe(false);
		}
		expect(sockets).toHaveLength(1);
		expect(connection.openTables).toEqual(['t1', 't2', 't3', 't4']);
		expect(connection.tableId).toBe('t4');

		// Refuses opening a 5th table cleanly.
		connection.openLobbyToAdd();
		expect(connection.browsingLobby).toBe(false);
		expect(connection.notice?.text).toMatch(/at most 4 tables/i);

		// Receives independent views for t1 and t2 and acts via scoped slot(t1).
		sockets[0].receive({
			type: 'table',
			table_id: 't1',
			view: { ...view(3), table_id: 't1' },
			events: []
		});
		sockets[0].receive({
			type: 'table',
			table_id: 't2',
			view: { ...view(7), table_id: 't2' },
			events: []
		});
		expect(connection.views['t1']?.seq).toBe(3);
		expect(connection.views['t2']?.seq).toBe(7);

		const slot1 = connection.slot('t1');
		expect(slot1.act('call')).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({ type: 'act', table_id: 't1', seq: 3, action: 'call' });
		expect(slot1.pending).toBe(true);
		expect(connection.slot('t2').pending).toBe(false);

		// Leaving t4 keeps t1, t2, t3 open on the same socket and focuses t1.
		connection.leaveTable('t4');
		expect(sockets[0].closed).toBe(false);
		expect(connection.openTables).toEqual(['t1', 't2', 't3']);
		expect(connection.tableId).toBe('t1');
	});

	it('sends sit_out_next_bb, set_auto_rebuy, host controls, run_it_twice_vote and rabbit_hunt messages', async () => {
		const { connection, sockets } = setup();
		await connection.start();
		sockets[0].open();
		sockets[0].receive({ type: 'table', table_id: 't1', view: view(1), events: [] });

		expect(connection.sitOutNextBb(true)).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'sit_out_next_bb',
			table_id: 't1',
			enabled: true
		});

		expect(
			connection.setAutoRebuy({ mode: 'below_threshold', threshold: 6000, target: 10000 })
		).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'set_auto_rebuy',
			table_id: 't1',
			mode: 'below_threshold',
			target: 10000,
			threshold: 6000
		});

		expect(connection.hostPause(true)).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'host_pause',
			table_id: 't1',
			paused: true
		});

		expect(connection.hostBot(2, 'heuristic')).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'host_bot',
			table_id: 't1',
			seat: 2,
			bot: 'heuristic'
		});

		expect(connection.hostKick(1)).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'host_kick',
			table_id: 't1',
			seat: 1
		});

		expect(connection.runItTwiceVote(true)).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'run_it_twice_vote',
			table_id: 't1',
			accept: true
		});

		expect(connection.rabbitHunt()).toBe(true);
		expect(sockets[0].sent.at(-1)).toEqual({
			type: 'rabbit_hunt',
			table_id: 't1'
		});
	});
});
