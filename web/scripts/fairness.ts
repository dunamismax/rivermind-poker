// The shuffle's proof (P7.9), docs/fairness.md:
//
//   node scripts/fairness.ts odds                     exact odds, written to src/lib/fairness-odds.json
//   node scripts/fairness.ts dealer --hands 5000000   the live dealer's tests, through Table.startHand
//   node scripts/fairness.ts dealer --generator off-by-one --hands 20000
//                                                     the same tests of a generator biased on purpose
//   DATABASE_URL=… node scripts/fairness.ts audit     the tests of every stored hand's deck, and how
//                                                     often four of a kind was dealt against the odds
//
// `audit` prints counts and p-values only, never a hand, a player or a card. `pnpm build`
// bundles this file as build/fairness.js, which runs from a release with no node_modules;
// on ubuntu-vm, as root, with the web service's environment:
//
//   set -a; . /etc/web-apps/rivermind_poker/web.env; set +a
//   /opt/node-26/bin/node /srv/rivermindpoker.com/current/build/fairness.js audit
//
// Exits 1 when a test's p-value is below --alpha (1e-6), 2 for a command it does not know.

import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { CLASS_NAMES } from '../src/lib/engine/evaluator.ts';
import { cryptoRandom } from '../src/lib/server/engine/random.ts';
import { parseCardList, poissonAtLeast } from '../src/lib/server/fairness/audit.ts';
import {
	BIASED,
	countDeck,
	dealHands,
	emptyRun,
	testRun,
	type DealerRun
} from '../src/lib/server/fairness/dealer.ts';
import {
	anyonePocketPair,
	anyoneQuads,
	anyoneQuadsOfRank,
	categoryCounts,
	choose,
	fraction,
	oneIn,
	toNumber,
	type Fraction
} from '../src/lib/server/fairness/odds.ts';
import { type TestResult } from '../src/lib/server/fairness/stats.ts';
import ODDS from '../src/lib/fairness-odds.json' with { type: 'json' };

const argv = process.argv.slice(2);
const { values, positionals } = parseArgs({
	args: argv[0] === '--' ? argv.slice(1) : argv,
	allowPositionals: true,
	options: {
		hands: { type: 'string', default: '1000000' },
		generator: { type: 'string', default: 'crypto' },
		seats: { type: 'string', default: '9,6,2' },
		alpha: { type: 'string', default: '1e-6' },
		player: { type: 'string' },
		from: { type: 'string' },
		to: { type: 'string' },
		out: { type: 'string' }
	}
});
const alpha = Number(values.alpha);

const text = (f: Fraction) => `${f.num}/${f.den}`;

function printTests(results: readonly TestResult[]): boolean {
	let passed = true;
	for (const r of results) {
		const ok = r.p >= alpha;
		passed &&= ok;
		console.log(
			`${r.name.padEnd(11)} chi-square ${r.statistic.toFixed(1)} on ${r.df} df, p = ${r.p.toPrecision(4)} ${ok ? 'pass' : 'FAIL'} (${r.samples} hands, alpha ${alpha})`
		);
	}
	return passed;
}

function odds(): void {
	const started = performance.now();
	const seven = categoryCounts(7);
	const total = choose(52, 7);
	const table: Record<string, Record<string, string>> = {};
	for (let n = 2; n <= 9; n++) {
		table[n] = {
			aces: text(anyonePocketPair(n, 1)),
			anyPair: text(anyonePocketPair(n, 13)),
			quadsOfRank: text(anyoneQuadsOfRank(n)),
			anyQuads: text(anyoneQuads(n))
		};
	}
	const doc = {
		note: 'Exact odds (P7.9), written by `node scripts/fairness.ts odds`; docs/fairness.md explains them.',
		pocketPair: {
			given: text(fraction(6n, choose(52, 2))),
			any: text(fraction(78n, choose(52, 2)))
		},
		sevenCards: {
			names: [...CLASS_NAMES],
			counts: seven.map(String),
			total: String(total)
		},
		anyone: table
	};
	const out = resolve(
		values.out ?? resolve(import.meta.dirname, '..', 'src/lib/fairness-odds.json')
	);
	writeFileSync(out, JSON.stringify(doc, null, '\t') + '\n');
	console.log(`wrote ${out} in ${((performance.now() - started) / 1000).toFixed(1)} s\n`);
	console.log(
		'| Category | Hands of seven cards | Chance | One in |\n| --- | ---: | ---: | ---: |'
	);
	seven.forEach((count, i) => {
		const f = fraction(count, total);
		console.log(
			`| ${CLASS_NAMES[i]} | ${count} | ${toNumber(f).toFixed(6)} | ${oneIn(f).toFixed(1)} |`
		);
	});
	console.log(
		'\n| Players | Anyone dealt AA | Anyone dealt a pair | Anyone shows four aces | Anyone shows four of a kind |'
	);
	console.log('| ---: | ---: | ---: | ---: | ---: |');
	for (let n = 2; n <= 9; n++) {
		const row = [
			anyonePocketPair(n, 1),
			anyonePocketPair(n, 13),
			anyoneQuadsOfRank(n),
			anyoneQuads(n)
		].map((f) => `1 in ${oneIn(f).toFixed(1)}`);
		console.log(`| ${n} | ${row.join(' | ')} |`);
	}
}

/** The seven-card odds from the recorded file. */
function categoryOdds(): number[] {
	const total = BigInt(ODDS.sevenCards.total);
	return ODDS.sevenCards.counts.map((c) => toNumber(fraction(BigInt(c), total)));
}

/**
 * How often anyone would have shown four of a kind, and four aces, with every card run
 * out, against the exact chance for each hand's number of players. Each count is a sum of
 * independent, rare yes-or-no hands, so near enough Poisson: the p-value is the chance of
 * seeing at least as many.
 */
function printQuads(run: DealerRun): void {
	let any = 0;
	let aces = 0;
	run.byPlayers.forEach((hands, n) => {
		if (!hands) return;
		any += hands * toNumber(fractionOf(ODDS.anyone[n as 2].anyQuads));
		aces += hands * toNumber(fractionOf(ODDS.anyone[n as 2].quadsOfRank));
	});
	for (const [label, seen, expected] of [
		['four of a kind, anyone, run out', run.quads.any, any],
		['four aces, anyone, run out', run.quads.aces, aces]
	] as const) {
		const p = poissonAtLeast(seen, expected);
		console.log(
			`${label}: ${seen} hands, ${expected.toFixed(2)} expected, p = ${p.toPrecision(3)}`
		);
	}
}

function dealer(): boolean {
	const hands = Number(values.hands);
	const name = values.generator;
	const generator = name === 'crypto' ? cryptoRandom : BIASED[name];
	if (generator === undefined) throw new Error(`no generator called ${name}`);
	const seats = values.seats.split(',').map(Number);
	const started = performance.now();
	const run = dealHands(hands, generator, seats);
	const seconds = (performance.now() - started) / 1000;
	console.log(
		`${name}: ${hands} hands at ${seats.join(', ')} seats through Table.startHand in ${seconds.toFixed(0)} s`
	);
	const passed = printTests(testRun(run, categoryOdds()));
	printQuads(run);
	return passed;
}

async function audit(): Promise<boolean> {
	const { createPool, databaseUrl } = await import('../src/lib/server/db/index.ts');
	const pool = createPool(databaseUrl(), { max: 1 });
	const where: string[] = [];
	const params: unknown[] = [];
	if (values.player) {
		params.push(values.player);
		where.push(`h.id IN (SELECT hand_id FROM hand_players WHERE player_id = $${params.length})`);
	}
	if (values.from) {
		params.push(values.from);
		where.push(`h.started_at >= $${params.length}`);
	}
	if (values.to) {
		params.push(values.to);
		where.push(`h.started_at < $${params.length}`);
	}
	const sql =
		'SELECT hh.record FROM hand_histories hh JOIN hands h ON h.id = hh.hand_id' +
		(where.length ? ` WHERE ${where.join(' AND ')}` : '') +
		' ORDER BY hh.hand_id';
	const run = emptyRun();
	let skipped = 0;
	const bySeats = new Map<number, number>();
	const client = await pool.connect();
	try {
		await client.query('BEGIN READ ONLY');
		const page = 5_000;
		let offset = 0;
		for (;;) {
			const { rows } = await client.query(`${sql} LIMIT ${page} OFFSET ${offset}`, params);
			if (rows.length === 0) break;
			offset += rows.length;
			for (const { record } of rows as { record: Record<string, unknown> }[]) {
				const deck = parseCardList(record.deck);
				const stacks = record.starting_stacks;
				if (deck === null || !Array.isArray(stacks)) {
					skipped += 1;
					continue;
				}
				const players = stacks.filter((s) => s !== null && s !== 0).length;
				if (players < 2 || players > 9) {
					skipped += 1;
					continue;
				}
				countDeck(run, deck, players);
				bySeats.set(players, (bySeats.get(players) ?? 0) + 1);
			}
		}
		await client.query('COMMIT');
	} finally {
		client.release();
		await pool.end();
	}
	console.log(`stored hands audited: ${run.hands} (${skipped} skipped)`);
	console.log(
		`by players dealt in: ${[...bySeats]
			.sort((a, b) => a[0] - b[0])
			.map(([n, c]) => `${n}: ${c}`)
			.join(', ')}`
	);
	const passed = printTests(testRun(run, categoryOdds()));
	printQuads(run);
	console.log('by category, first dealt player, run out:');
	run.categories.forEach((count, i) => console.log(`  ${CLASS_NAMES[i]}: ${count}`));
	return passed;
}

function fractionOf(value: string): Fraction {
	const [num, den] = value.split('/');
	return fraction(BigInt(num), BigInt(den));
}

const command = positionals[0];
if (command === 'odds') odds();
else if (command === 'dealer') process.exitCode = dealer() ? 0 : 1;
else if (command === 'audit') process.exitCode = (await audit()) ? 0 : 1;
else {
	console.error(
		'usage: fairness.ts odds | dealer [--hands N] [--generator crypto|off-by-one|modulo-byte] | audit'
	);
	process.exitCode = 2;
}
