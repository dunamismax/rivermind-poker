// The runtime `server/index.ts` starts with (P4B.5b): made from the
// environment alone, as `node build/start.js` makes it, it deals every live
// table from the operating system's cryptographic randomness (D-8), never a
// seeded generator.
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LIFELIKE_EVAL } from '../../nl/lifelike-eval.ts';
import type * as p from '../../protocol-v2.ts';
import { COHERENT_MEDIUM_EVALUATED, REGISTRY, type Champion } from '../bots/champions.ts';
import { NATURAL_BOT_PACE, NATURAL_HAND_PAUSE } from '../table/pace.ts';
import { cryptoDealer } from '../table/runner.ts';
import {
	createRuntime,
	describeLifelike,
	describeMedium,
	EASY_MEDIUM_V2_REPORT,
	LIFELIKE_REPORT,
	loadSecret,
	type Runtime
} from './runtime.ts';

const drawn = vi.hoisted(() => [] as number[]);

// Every bound asked of `crypto.randomInt` is noted, then answered by the real one.
vi.mock('node:crypto', async (original) => {
	const actual = await original<typeof import('node:crypto')>();
	return {
		...actual,
		randomInt: (bound: number) => {
			drawn.push(bound);
			return actual.randomInt(bound);
		}
	};
});

const runtimes: Runtime[] = [];
const scratch: string[] = [];

afterEach(async () => {
	while (runtimes.length) await runtimes.pop()!.close();
	while (scratch.length) rmSync(scratch.pop()!, { recursive: true, force: true });
	vi.restoreAllMocks();
});

function start(env: Record<string, string> = {}): Runtime {
	vi.spyOn(console, 'warn').mockImplementation(() => {});
	const runtime = createRuntime({ RIVERMIND_HAND_PAUSE: '0', RIVERMIND_BOT_DELAY: '0', ...env });
	runtimes.push(runtime);
	return runtime;
}

async function call(runtime: Runtime, method: string, path: string, cookie = '') {
	const headers: Record<string, string> = { host: '127.0.0.1:4320' };
	if (cookie) headers.cookie = cookie;
	return runtime.api(new Request(`http://127.0.0.1:4320${path}`, { method, headers }), {
		peer: '127.0.0.1'
	});
}

describe('the runtime of a started server', () => {
	it('deals from crypto.randomInt (D-8)', async () => {
		const runtime = start();
		await runtime.start();
		expect(runtime.tables.options.dealer()).toBe(cryptoDealer);
		expect(runtime.tables.options.requirePerson).toBe(true);
		const visit = await call(runtime, 'POST', '/api/session');
		const cookie = (visit.headers.get('set-cookie') ?? '').split(';')[0];
		drawn.length = 0;
		const practice = await call(runtime, 'POST', '/api/practice', cookie);
		const { table_id: tableId } = (await practice.json()) as p.PracticeResponse;
		const runner = runtime.tables.manager.get(tableId)!;
		expect(runner.rng).toBe(cryptoDealer);
		await runner.waitUntil((table) => table.handNo >= 1);
		// The first hand: the button among the two players, then a whole Fisher-Yates
		// shuffle of 52 cards, each draw from the operating system.
		const shuffle = Array.from({ length: 51 }, (_, i) => 52 - i);
		const at = drawn.indexOf(52);
		expect(drawn[at - 1]).toBe(2);
		expect(drawn.slice(at, at + 51)).toEqual(shuffle);
		const deck = runner.table.hand!.deck;
		expect(new Set(deck).size).toBe(52);
	});

	it('reads its settings from the environment and refuses bad ones', async () => {
		const runtime = start({
			RIVERMIND_PRACTICE_STACK: '300',
			RIVERMIND_MAX_TABLES: '7',
			RIVERMIND_MAX_PRACTICE: '9',
			RIVERMIND_HAND_PAUSE: '0.4',
			RIVERMIND_BOT_DELAY: '0.05'
		});
		expect(runtime.site.practiceStack).toBe(300);
		expect(runtime.tables.maxTables).toBe(7);
		expect(runtime.tables.maxPractice).toBe(9);
		expect(runtime.tables.options.handPause).toBe(0.4);
		expect(runtime.tables.options.botDelay).toBe(0.05);
		expect(runtime.tables.store).toBeNull(); // no DATABASE_URL: everything in memory
		const defaults = start({ RIVERMIND_HAND_PAUSE: '', RIVERMIND_BOT_DELAY: '' });
		expect([defaults.tables.options.handPause, defaults.tables.options.botDelay]).toEqual([
			NATURAL_HAND_PAUSE,
			NATURAL_BOT_PACE
		]);
		expect(defaults.tables.maxTables).toBe(200);
		expect(defaults.tables.maxPractice).toBe(300);
		for (const bad of [
			{ RIVERMIND_HAND_PAUSE: '-1' },
			{ RIVERMIND_BOT_DELAY: 'soon' },
			{ RIVERMIND_MAX_TABLES: '0' },
			{ RIVERMIND_MAX_PRACTICE: '0' }
		]) {
			expect(() => createRuntime(bad), JSON.stringify(bad)).toThrow(RangeError);
		}
	});

	it('makes its secret file once, private to the server, and reads it back', () => {
		const dir = mkdtempSync(join(tmpdir(), 'rivermind-secret-'));
		scratch.push(dir);
		const file = join(dir, 'state', 'secret');
		const made = loadSecret({ RIVERMIND_SECRET_FILE: file });
		expect(made).toHaveLength(64);
		expect(statSync(file).mode & 0o777).toBe(0o600);
		expect(readFileSync(file, 'utf8').trim()).toBe(Buffer.from(made!).toString('utf8'));
		expect(loadSecret({ RIVERMIND_SECRET_FILE: file })).toEqual(made);
		// The variable wins over the file, as serve-nl's does.
		const named = loadSecret({ RIVERMIND_SECRET: 'from-env', RIVERMIND_SECRET_FILE: file });
		expect(Buffer.from(named!).toString('utf8')).toBe('from-env');
		expect(loadSecret({})).toBeNull();
	});

	it('publishes non-empty D-7 evaluation metadata for every coherent Medium and v2 Lifelike champion (P12.1)', () => {
		const root = resolve(import.meta.dirname, '../../../../..');
		expect(existsSync(join(root, EASY_MEDIUM_V2_REPORT))).toBe(true);
		expect(existsSync(join(root, LIFELIKE_REPORT))).toBe(true);
		expect(LIFELIKE_REPORT).toBe('docs/evaluations/pikl-lifelike-v2.md');

		// Every champion in COHERENT_MEDIUM_EVALUATED (including 9max-s2-s0-12000m) has published results and report.
		for (const name of COHERENT_MEDIUM_EVALUATED) {
			const fake: Champion = {
				format: name.startsWith('hu-') ? 'heads-up' : name.startsWith('6max-') ? '6-max' : '9-max',
				seats: name.startsWith('hu-') ? 2 : name.startsWith('6max-') ? 6 : 9,
				name,
				abstraction: name,
				iterations: 1000,
				promoted: '2026-12-06',
				replaced: null,
				checkpoint: { manifest_sha256: 'a', files: {} },
				bundle: { levels: 255, table_set: 'b', files: {} },
				evaluations: []
			};
			const desc = describeMedium(fake);
			expect(desc.report, name).toBe(EASY_MEDIUM_V2_REPORT);
			expect(desc.results.length, name).toBeGreaterThanOrEqual(2);
		}

		// Live registered champions in champions.json all produce complete Medium and v2 Lifelike metadata.
		const nine = REGISTRY.champions.find((c) => c.name === '9max-s2-s0-12000m');
		expect(nine).toBeDefined();
		const medNine = describeMedium(nine!, [7, 8, 9]);
		expect(medNine.report).toBe(EASY_MEDIUM_V2_REPORT);
		expect(medNine.results.map((r) => [r.opponent, r.bb_per_100])).toEqual([
			['heuristic', 45.61],
			['calling_station', 1214.48],
			['hard', -50.2]
		]);

		const hu = REGISTRY.champions.find((c) => c.seats === 2)!;
		const six = REGISTRY.champions.find((c) => c.seats === 6)!;
		// Lifelike's numbers are the published report's for the champion's own format
		// (lifelike-eval.ts, which its spec holds to docs/evaluations), never a copy kept here.
		for (const [champion, seats] of [
			[hu, [2]],
			[six, [3, 4, 5, 6]],
			[nine!, [7, 8, 9]]
		] as const) {
			const described = describeLifelike(champion, seats);
			const published = LIFELIKE_EVAL.find((f) => f.seats === champion.seats)!;
			expect(published.model).toBe(champion.name);
			expect(described.report).toBe('docs/evaluations/pikl-lifelike-v2.md');
			expect(described.seats).toEqual(seats);
			expect(described.results.map((r) => r.opponent)).toEqual([
				'heuristic',
				'calling_station',
				'medium',
				'hard'
			]);
			for (const row of described.results) {
				const cell = published.results.find((r) => r.opponent === row.opponent)!;
				expect([row.hands, row.bb_per_100, row.ci95]).toEqual([
					cell.hands,
					cell.bb_per_100,
					[...cell.ci95]
				]);
				expect(row.label).toMatch(/\S/);
			}
			// Easy's interval is clear of zero at every format, which the lobby's line states.
			expect(described.results[0].ci95[0]).toBeGreaterThan(0);
		}
	});
});
