// No seeded dealer outside tests (P7.9, D-8). The seeded generators live in
// `*.testing.ts` files, which no production module imports; the live server's
// dealer is the frozen `cryptoDealer`, and its runtime refuses any other (runtime.ts);
// a built server holds no seeded generator; a restored hand keeps its deck, and
// every new hand draws a fresh shuffle from the table's dealer.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { Random } from '../engine/random.ts';
import { Action, legalActions } from '../engine/state.ts';
import { cryptoDealer, runnerOptions } from '../table/runner.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { Table, tableConfig } from '../table/table.ts';

const WEB = resolve(import.meta.dirname, '..', '..', '..', '..');

function files(dir: string, keep: (path: string) => boolean): string[] {
	const out: string[] = [];
	for (const name of readdirSync(dir)) {
		const path = join(dir, name);
		if (statSync(path).isDirectory()) out.push(...files(path, keep));
		else if (keep(path)) out.push(path);
	}
	return out;
}

const TEST_FILE = /\.(spec|testing|test|check|measure)\.ts$/;

describe('no seeded dealer outside tests', () => {
	it('no production module names a seeded generator or imports a testing module', () => {
		const production = [
			...files(join(WEB, 'src'), (p) => /\.(ts|js|svelte)$/.test(p) && !TEST_FILE.test(p)),
			...files(join(WEB, 'server'), (p) => p.endsWith('.ts') && !TEST_FILE.test(p))
		];
		expect(production.length).toBeGreaterThan(100);
		const offenders = production.filter((path) => {
			const source = readFileSync(path, 'utf8');
			return /\bseeded(Dealer|Random)\b/.test(source) || /from\s+'[^']*\.testing\.ts'/.test(source);
		});
		expect(offenders.map((p) => relative(WEB, p))).toEqual([]);
	});

	it('the live dealer is the frozen crypto dealer, and the default', () => {
		expect(Object.isFrozen(cryptoDealer)).toBe(true);
		expect(runnerOptions().dealer()).toBe(cryptoDealer);
	});

	it.skipIf(!existsSync(join(WEB, 'build', 'start.js')))(
		'the built server holds no seeded generator',
		() => {
			const built = files(join(WEB, 'build'), (p) => p.endsWith('.js') && !p.includes('/client/'));
			const offenders = built.filter((path) =>
				/\bseeded(Dealer|Random)\b/.test(readFileSync(path, 'utf8'))
			);
			expect(offenders.map((p) => relative(WEB, p))).toEqual([]);
		}
	);
});

/** A dealer that counts its draws. */
function counting(): Random & { draws: number } {
	const dealer = {
		draws: 0,
		below(bound: number) {
			dealer.draws += 1;
			return cryptoDealer.below(bound);
		}
	};
	return dealer;
}

describe('restored hands and new hands', () => {
	it('a restored hand keeps its deck, and the next hand shuffles afresh', () => {
		const table = new Table(tableConfig({ seatCount: 6, smallBlind: 50, bigBlind: 100 }));
		for (let seat = 0; seat < 4; seat++) table.sit(seat, `p${seat}`, `Player ${seat}`, 10_000);
		const dealer = counting();
		const first = table.startHand(dealer);
		// The first hand draws the button, then 51 draws of a full Fisher–Yates shuffle.
		expect(dealer.draws).toBe(52);
		table.actSeat(legalActions(table.hand!).seat, Action.call());
		table.drainEvents();
		table.drainFinished();
		table.drainDepartures();

		const restored = tableFromDict(JSON.parse(JSON.stringify(tableToDict(table))));
		expect(restored.hand!.deck).toEqual(first.deck);
		expect(restored.hand!.holeCards).toEqual(first.holeCards);

		while (restored.handInProgress) {
			const legal = legalActions(restored.hand!);
			restored.actSeat(legal.seat, legal.canCheck ? Action.check() : Action.fold());
		}
		dealer.draws = 0;
		const next = restored.startHand(dealer);
		expect(dealer.draws).toBe(51);
		expect(next.deck).not.toEqual(first.deck);
	});
});
