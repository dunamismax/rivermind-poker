// Decision time of the unified Rust (`rivermind-node`) bots (P4B.6, P5.7, P17.1):
// loads serving bundles through `ServedBot` and plays hands against RiverMind Easy,
// the calling station, the random bot and itself across 2, 6, and 9 seats, reporting
// decision latency (p50, p95, p99, max), load time, and process memory.
//
//   node scripts/bots-bench.ts --bundle <dir> [--bundle <dir> …] [--nine <dir>] [--decisions 20000] [--seed 0]

import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { NativeTournamentBot } from '../src/lib/server/bots/champions.ts';
import { requireNativeBot } from '../src/lib/server/bots/native.ts';
import { asTrainedPolicy, simpleBots } from '../src/lib/server/bots/parity.ts';
import { PythonRandom, type Policy } from '../src/lib/server/bots/rng.ts';
import { shuffle } from '../src/lib/server/engine/random.ts';
import { apply, handConfig, isOver, startHand } from '../src/lib/server/engine/state.ts';
import { seatView } from '../src/lib/server/engine/view.ts';

const argv = process.argv.slice(2);
const { values } = parseArgs({
	args: argv[0] === '--' ? argv.slice(1) : argv,
	options: {
		bundle: { type: 'string', multiple: true },
		nine: { type: 'string' },
		decisions: { type: 'string', default: '20000' },
		seed: { type: 'string', default: '0' }
	}
});
if (!values.bundle?.length) {
	console.error(
		'usage: node scripts/bots-bench.ts --bundle <dir> [--bundle <dir> …] [--decisions 20000]'
	);
	process.exit(2);
}

interface ManifestSummary {
	abstraction: string;
	seats?: number;
	checkpoint: { path?: string };
}

function readManifest(dir: string): ManifestSummary {
	return JSON.parse(readFileSync(join(dir, 'manifest.json'), 'utf8')) as ManifestSummary;
}

function seatsFor(manifest: ManifestSummary): number {
	if (manifest.seats) return manifest.seats;
	if (manifest.abstraction.startsWith('hu-')) return 2;
	if (manifest.abstraction.startsWith('6max-')) return 6;
	if (manifest.abstraction.startsWith('9max-')) return 9;
	return 6;
}

const addon = requireNativeBot();
const loaded = values.bundle.map((path) => {
	const full = resolve(path);
	const manifest = readManifest(full);
	const seats = seatsFor(manifest);
	const slot = seats === 2 ? 'heads' : seats === 6 ? 'multi' : 'nine';
	const started = performance.now();
	const bot = new NativeTournamentBot({ kind: 'hard', [slot]: full }, { addon });
	bot.describe();
	return {
		path: full,
		manifest,
		seats,
		bot,
		seconds: (performance.now() - started) / 1000
	};
});

const target = Number(values.decisions);
const opponents = ['heuristic', 'calling_station', 'random', 'blueprint'];
const rng = new PythonRandom(BigInt(values.seed));
const mb = (bytes: number) => Math.round(bytes / 2 ** 20);

async function bench(
	label: string,
	abstraction: string,
	checkpoint: string,
	table: number,
	fewest: number,
	seconds: number,
	rawBot: NativeTournamentBot
) {
	const blueprint = asTrainedPolicy('blueprint', rawBot);
	const bots: Record<string, Policy> = { ...simpleBots(addon), blueprint };
	const times: number[] = [];
	let hands = 0;
	while (times.length < target) {
		const dealt = table > 2 ? rng.randint(fewest, table) : 2;
		const seats = Array.from({ length: table }, (_, s) =>
			s < dealt ? opponents[(hands + s) % opponents.length] : 'heuristic'
		);
		seats[hands % dealt] = 'blueprint';
		const stack = rng.randint(20, 200) * 100;
		const stacks = Array.from({ length: table }, (_, s) => (s < dealt ? stack : null));
		const deck = shuffle(
			Array.from({ length: 52 }, (_, c) => c),
			rng
		);
		let state = startHand(handConfig(50, 100), stacks, hands % dealt, { deck });
		blueprint.newHand();
		while (!isOver(state)) {
			const seat = state.toAct as number;
			const policy = bots[seats[seat]];
			const view = seatView(state, seat);
			const started = performance.now();
			const action = await policy.act(view, rng);
			if (policy === blueprint) times.push(performance.now() - started);
			state = apply(state, action);
		}
		hands++;
	}
	times.sort((a, b) => a - b);
	const at = (q: number) =>
		Math.round(times[Math.min(times.length - 1, Math.floor(q * times.length))] * 1000) / 1000;
	return {
		bundle: label,
		abstraction,
		checkpoint,
		load_seconds: Math.round(seconds * 10) / 10,
		hands,
		decisions: times.length,
		decision_ms: { p50: at(0.5), p95: at(0.95), p99: at(0.99), max: at(1) },
		stats: blueprint.stats
	};
}

const results = [];
for (const item of loaded) {
	results.push(
		await bench(
			item.path,
			item.manifest.abstraction,
			item.manifest.checkpoint.path ?? 'synthetic',
			item.seats,
			item.seats === 2 ? 2 : 3,
			item.seconds,
			item.bot
		)
	);
}
if (values.nine !== undefined) {
	const six = loaded.find((l) => l.seats === 6);
	if (six === undefined)
		throw new Error('--nine needs the six-seat bundle it builds on as a --bundle');
	const ninePath = resolve(values.nine);
	const started = performance.now();
	const nineBot = new NativeTournamentBot(
		{ kind: 'hard', nine: ninePath, nineBase: six.path },
		{ addon }
	);
	nineBot.describe();
	results.push(
		await bench(
			`${ninePath} on ${six.path}`,
			'9max-o1',
			six.manifest.checkpoint.path ?? 'synthetic',
			9,
			7,
			(performance.now() - started) / 1000,
			nineBot
		)
	);
}
const memory = process.memoryUsage();
console.log(
	JSON.stringify(
		{
			results,
			memory_mb: {
				rss: mb(memory.rss),
				array_buffers: mb(memory.arrayBuffers),
				heap: mb(memory.heapUsed)
			},
			node: process.version
		},
		null,
		2
	)
);
