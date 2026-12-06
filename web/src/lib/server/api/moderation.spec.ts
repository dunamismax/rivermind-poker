// The moderator's commands (P4.5, P4B.8a) on the memory stores: what each
// prints, and what it refuses.
import { describe, expect, it } from 'vitest';
import { ago, moderate, ModerationError, tableCommand, USAGE, when } from './moderation.ts';
import { MemoryPlayers } from './players.ts';
import { handleAllowed, MemorySafety } from './safety.ts';

async function site() {
	const players = new MemoryPlayers();
	const safety = new MemorySafety();
	const [alice, bob] = [await players.create(), await players.create()];
	return {
		players,
		safety,
		alice,
		bob,
		run: (...args: string[]) => moderate(args, { players, safety })
	};
}

describe('moderation', () => {
	it('writes a time as a UTC minute', () => {
		expect(when(Date.UTC(2026, 10, 21, 16, 5, 59) / 1000)).toBe('2026-11-21 16:05 UTC');
	});

	it('lists reports newest first, naming both players, the table and the hand', async () => {
		const { safety, alice, bob, run } = await site();
		const report = { reporterId: alice.playerId, targetId: bob.playerId, targetHandle: bob.handle };
		await safety.report({ ...report, reason: 'abuse', tableId: null, handNo: null, at: 1_000_000 });
		await safety.report({
			...report,
			reason: 'collusion',
			tableId: 't_9',
			handNo: 12,
			at: 2_000_000
		});
		expect(await run('reports')).toEqual([
			`#2  open      ${when(2_000_000)}  collusion  ${bob.handle} (${bob.playerId})  by ${alice.handle} (${alice.playerId}) at table t_9, hand 12`,
			`#1  open      ${when(1_000_000)}  abuse      ${bob.handle} (${bob.playerId})  by ${alice.handle} (${alice.playerId})`
		]);
		expect(await run('reports', '--limit', '1')).toHaveLength(1);
		// Mark report #1 reviewed and verify status appears in the listing.
		expect(await run('reports', '--review', '1')).toEqual(['Marked report #1 reviewed.']);
		expect(await run('reports')).toEqual([
			`#2  open      ${when(2_000_000)}  collusion  ${bob.handle} (${bob.playerId})  by ${alice.handle} (${alice.playerId}) at table t_9, hand 12`,
			`#1  reviewed  ${when(1_000_000)}  abuse      ${bob.handle} (${bob.playerId})  by ${alice.handle} (${alice.playerId})`
		]);
		await expect(run('reports', '--review', '99')).rejects.toThrow('No report #99.');
		// A reporter the players table no longer holds is still named by id.
		await safety.report({
			...report,
			reporterId: 'p_gone',
			reason: 'abuse',
			tableId: null,
			handNo: null,
			at: 3_000_000
		});
		expect((await run('reports'))[0]).toMatch(/ {2}by p_gone$/);
	});

	it('lists signals newest first with their players and detail', async () => {
		const { safety, alice, bob, run } = await site();
		expect(await run('signals')).toEqual([]);
		await safety.signal({
			kind: 'same_address',
			tableId: 't_3',
			playerIds: [alice.playerId, bob.playerId],
			detail: { address: 'a1b2' },
			at: 1_500_000
		});
		expect(await run('signals')).toEqual([
			`${when(1_500_000)}  same_address  table t_3  ${alice.playerId}, ${bob.playerId}  {"address":"a1b2"}`
		]);
	});

	it('gives a player a new handle that passes the filter, notifies cache invalidation, and says so', async () => {
		const { players, safety, bob, run } = await site();
		const forgotten: string[] = [];
		const [line] = await moderate(['rename', bob.playerId], {
			players,
			safety,
			forget: async (id) => {
				forgotten.push(id);
			}
		});
		const renamed = await players.get(bob.playerId);
		expect(renamed!.handle).not.toBe(bob.handle);
		expect(handleAllowed(renamed!.handle)).toBe(true);
		expect(line).toBe(`${bob.playerId}: ${bob.handle} -> ${renamed!.handle}`);
		expect(forgotten).toEqual([bob.playerId]);
		await expect(run('rename', 'p_nobody')).rejects.toThrow('No player p_nobody.');
	});

	it('suspends, unsuspends and voice-suspends a player (P12.3)', async () => {
		const { players, safety, bob } = await site();
		const events: string[] = [];
		const now = () => 1_700_000_000;
		const stores = {
			players,
			safety,
			now,
			forget: async (id: string) => void events.push(`forget:${id}`),
			onSuspend: async (id: string) => void events.push(`suspend:${id}`),
			refreshVoice: async (id: string) => void events.push(`voice:${id}`)
		};
		expect(await moderate(['suspend', bob.playerId], stores)).toEqual([
			`Suspended ${bob.handle} (${bob.playerId}).`
		]);
		expect((await players.get(bob.playerId))?.suspendedAt).toBe(1_700_000_000);
		expect(await moderate(['unsuspend', bob.playerId], stores)).toEqual([
			`Unsuspended ${bob.handle} (${bob.playerId}).`
		]);
		expect((await players.get(bob.playerId))?.suspendedAt).toBeUndefined();
		await expect(moderate(['unsuspend', bob.playerId], stores)).rejects.toThrow(
			`${bob.playerId} is not suspended.`
		);
		await expect(moderate(['suspend', 'p_nobody'], stores)).rejects.toThrow('No player p_nobody.');

		expect(await moderate(['voice-suspend', bob.playerId], stores)).toEqual([
			`${bob.handle} (${bob.playerId}) may not speak in voice until ${when(1_700_000_000 + 24 * 3600)}.`
		]);
		expect(await moderate(['voice-suspend', bob.playerId, '--hours', '48'], stores)).toEqual([
			`${bob.handle} (${bob.playerId}) may not speak in voice until ${when(1_700_000_000 + 48 * 3600)}.`
		]);
		expect(await moderate(['suspensions'], stores)).toEqual([
			`until ${when(1_700_000_000 + 48 * 3600)}  ${bob.handle} (${bob.playerId})`
		]);
		expect(await moderate(['lift', bob.playerId], stores)).toEqual([
			`${bob.playerId} may speak in voice again.`
		]);
		expect(events).toEqual([
			`suspend:${bob.playerId}`,
			`forget:${bob.playerId}`,
			`voice:${bob.playerId}`,
			`voice:${bob.playerId}`,
			`voice:${bob.playerId}`
		]);
	});

	it('answers anything else with the usage', async () => {
		const { run } = await site();
		for (const args of [
			[],
			['delete'],
			['reports', '--limit'],
			['reports', '--limit', '0'],
			['reports', '--limit', 'ten'],
			['reports', '--review'],
			['reports', '--review', '0'],
			['reports', '--review', 'abc'],
			['reports', 'extra'],
			['signals', '--limit', '5', 'more'],
			['rename'],
			['rename', 'p_1', 'p_2'],
			['rename', '--all'],
			['suspend'],
			['suspend', '--all'],
			['unsuspend'],
			['voice-suspend'],
			['voice-suspend', 'p_1', '--hours'],
			['voice-suspend', 'p_1', '--hours', '0'],
			['voice-suspend', 'p_1', '--hours', '9999']
		]) {
			const failure = await run(...args).then(
				() => null,
				(error: unknown) => error
			);
			expect(failure, args.join(' ')).toBeInstanceOf(ModerationError);
			expect((failure as Error).message).toBe(USAGE);
		}
	});

	it('writes how long ago a table was used (P6A.18)', () => {
		expect([ago(20), ago(60 * 12), ago(3 * 3600 + 5 * 60), ago(-5)]).toEqual([
			'just now',
			'12 min ago',
			'3 h 05 min ago',
			'just now'
		]);
	});

	it('sends the table commands to the server and refuses them misspelt (P6A.18)', async () => {
		const asked: string[] = [];
		const server = async (method: string, path: string) => {
			asked.push(`${method} ${path}`);
			if (path.includes('/kick/')) {
				return {
					status: 200,
					body: { table_id: 't1', seat: 0, player_id: 'p_1', name: 'Quiet Heron', deferred: false }
				};
			}
			if (path.includes('/cancel')) {
				return { status: 200, body: { cancelled: 'mtt_abc', refunded: 2, tables_closed: 2 } };
			}
			return { status: 200, body: { tables: [] } };
		};
		expect(await tableCommand(['tables'], server)).toEqual(['No open tables.']);
		await tableCommand(['close', 't/1'], server);
		// An id may start with a dash (2026-11-30: `-xqX32FODPWc` was refused as a flag).
		await tableCommand(['close', '-xqX32FODPWc'], server);
		await tableCommand(['close', '--', '-xqX32FODPWc'], server);
		await tableCommand(['close', '--', '--all'], server);
		expect(await tableCommand(['kick', '-xqX32FODPWc', '1'], server)).toEqual([
			'Kicked Quiet Heron (p_1) from seat 1 at table -xqX32FODPWc.'
		]);
		expect(await tableCommand(['cancel-mtt', 'mtt_abc'], server)).toEqual([
			'Cancelled tournament mtt_abc: closed 2 table(s) and refunded 2 entrant(s).'
		]);
		expect(asked).toEqual([
			'GET /tables',
			'POST /tables/t%2F1/close',
			'POST /tables/-xqX32FODPWc/close',
			'POST /tables/-xqX32FODPWc/close',
			'POST /tables/--all/close',
			'POST /tables/-xqX32FODPWc/kick/0',
			'POST /mtts/mtt_abc/cancel'
		]);
		for (const wrong of [
			['tables', 'x'],
			['close'],
			['close', '--'],
			['close', '--all'],
			['close', '-h'],
			['close', 'a', 'b'],
			['close', '--', 'a', 'b'],
			['kick'],
			['kick', 't1'],
			['kick', 't1', '0'],
			['kick', 't1', '10'],
			['kick', 't1', 'abc'],
			['cancel-mtt'],
			['cancel-mtt', '--all'],
			['cancel-mtt', 'mtt_1', 'extra']
		]) {
			await expect(tableCommand(wrong, server)).rejects.toThrow(USAGE);
		}
		const down = async () => ({ status: 500, body: { detail: 'The request failed.' } });
		await expect(tableCommand(['tables'], down)).rejects.toThrow('The request failed.');
	});
});
