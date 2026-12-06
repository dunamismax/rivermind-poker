// The owner's counts (P7.1): the errors a process logs, and a voice service that does
// not answer. The open tables are counted through the admin socket (server/admin.spec.ts),
// the database's totals in counts.db.spec.ts, the voice tally in the voice service's spec.
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { describe, expect, it } from 'vitest';
import type { VoiceTally } from '../voice/service.ts';
import { ClientCounts } from './clients.ts';
import { countErrors, errorCount, voiceTally, withClients } from './counts.ts';
import { countLines } from './moderation.ts';

describe("the owner's counts (P7.1)", () => {
	it('counts every error logged after it starts, and still logs it', () => {
		const logged: unknown[][] = [];
		const target = { error: (...args: unknown[]) => logged.push(args) } as unknown as Console;
		const before = errorCount();
		countErrors(target);
		target.error('one', 1);
		target.error(new Error('two'));
		expect(errorCount() - before).toBe(2);
		expect(logged).toEqual([['one', 1], [new Error('two')]]);
		// Once only: a second call does not wrap again.
		countErrors(target);
		target.error('three');
		expect(errorCount() - before).toBe(3);
	});

	it('reads the voice tally, and says when the service does not answer', async () => {
		const tally: VoiceTally = {
			since: 1_796_000_000,
			rooms: 1,
			people: 3,
			rooms_opened: 4,
			joins: 9,
			refused: { 'not-seated': 1, 'bad-token': 2 },
			dropped: 1,
			failed_requests: 0,
			paths_lost: 2,
			ice_restarts: 1,
			dtls_failed: 0,
			media_deaths: 0
		};
		const server = createServer((request, response) => {
			if (request.url === '/counts') response.end(JSON.stringify(tally));
			else response.writeHead(404).end();
		});
		await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
		const { port } = server.address() as AddressInfo;
		try {
			expect(await voiceTally(`http://127.0.0.1:${port}`)).toEqual(tally);
		} finally {
			await new Promise<void>((resolve) => server.close(() => resolve()));
		}
		// Nothing listens there now.
		expect(await voiceTally(`http://127.0.0.1:${port}`)).toBe('unreachable');
		const lines = countLines({
			since: 1_796_000_000,
			now: 1_796_000_100,
			tables: {
				public: 0,
				private: 0,
				practice: 3,
				in_hand: 2,
				people: 3,
				connected: 3,
				bots: 3,
				following: 3
			},
			stored: {
				guests: 1200,
				guests_new_day: 40,
				guests_seen_day: 90,
				hands: 51234,
				hands_day: 800,
				guests_played: 700,
				guests_returned: 150
			},
			errors: 0,
			voice: tally
		});
		expect(lines.slice(3)).toEqual([
			'Guests: 1,200 (40 new and 90 seen in the last 24 hours). Hands stored: 51,234 (800 in the last 24 hours).',
			'Guests who played a hand: 700; of them, 150 played on two days or more.',
			'Errors logged since start: 0.',
			'Voice, up since 2026-11-30 00:53 UTC: 1 rooms open with 3 people; 4 rooms opened and 9 joins since start.',
			'Voice failures since start: refused bad-token 2, not-seated 1; 1 sockets dropped, 0 requests failed, ' +
				'2 paths lost, 1 ICE restarts, 0 DTLS failures, 0 media worker deaths.'
		]);
	});

	it('includes the web vs iOS client funnel when attached via withClients (P12.3)', () => {
		const clients = new ClientCounts();
		clients.add('guest_made', 'site');
		clients.add('guest_made', 'site');
		clients.add('guest_made', 'ios');
		clients.add('session', 'site');
		clients.add('socket', 'ios');
		clients.add('signed_in', 'ios');
		clients.add('reloaded', 'site');
		const lines = countLines(
			withClients(
				{
					since: 1_796_000_000,
					now: 1_796_000_100,
					tables: {
						public: 0,
						private: 0,
						practice: 0,
						in_hand: 0,
						people: 0,
						connected: 0,
						bots: 0,
						following: 0
					},
					stored: null,
					errors: 0,
					voice: null
				},
				clients.snapshot()
			)
		);
		expect(lines).toContain(
			'Clients since start (web / iOS): 2 / 1 guests made, 1 / 0 sessions, 0 / 1 sockets, 0 / 1 sign-ins, 1 / 0 reloads, 0 / 0 deleted.'
		);
	});
});
