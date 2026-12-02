// A deal anyone can verify (P7.9): every live hand is dealt with a commitment the
// table shows while it is played, and a player's hand history opens exactly the
// cards they saw, which check against it with Web Crypto as the page checks them.
import { afterEach, describe, expect, it } from 'vitest';
import { cardStr } from '../../engine/cards.ts';
import { cardText, checkDeal } from '../../deal.ts';
import { cryptoDealer } from '../table/runner.ts';
import {
	cryptoSalts,
	dealCommitment,
	dealProof,
	parseSalts,
	recordSalts,
	withDeal
} from '../table/deal.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { Table, tableConfig } from '../table/table.ts';
import { checkLiveDeals } from './deal.testing.ts';
import { TestServer } from './tables.testing.ts';

const servers: TestServer[] = [];
afterEach(async () => {
	for (const server of servers.splice(0)) await server.stop();
});

function dealt(): { deck: number[]; salts: string[] } {
	const table = new Table(tableConfig({ seatCount: 3, smallBlind: 50, bigBlind: 100 }));
	for (let seat = 0; seat < 3; seat++) table.sit(seat, `p${seat}`, `P${seat}`, 10_000);
	const salts = cryptoSalts();
	const state = table.startHand(cryptoDealer, salts);
	expect(table.deal?.commitment).toBe(dealCommitment(state.deck, salts));
	return { deck: [...state.deck], salts };
}

describe('the deal proof', () => {
	it('opens the cards asked for and checks against the commitment', async () => {
		const { deck, salts } = dealt();
		const proof = dealProof(deck, salts, [deck[0], deck[3], deck[7]]);
		expect(proof.opened.map((o) => o.place)).toEqual([0, 3, 7]);
		const cards = [deck[0], deck[3], deck[7]].map(cardStr);
		expect(await checkDeal(proof, cards)).toMatchObject({ commitment: true, ok: true });
		// A card it did not open is not proved.
		expect((await checkDeal(proof, [...cards, cardStr(deck[9])])).ok).toBe(false);
	});

	it('fails a changed card, salt, leaf or commitment', async () => {
		const { deck, salts } = dealt();
		const proof = dealProof(deck, salts, [deck[0], deck[1]]);
		const cards = [deck[0], deck[1]].map(cardStr);
		const swapped = {
			...proof,
			opened: [{ ...proof.opened[0], card: cardStr(deck[5]) }, proof.opened[1]]
		};
		expect((await checkDeal(swapped, [cardStr(deck[5]), cards[1]])).mismatched).toEqual([0]);
		const salted = { ...proof, opened: [{ ...proof.opened[0], salt: salts[1] }, proof.opened[1]] };
		expect((await checkDeal(salted, cards)).ok).toBe(false);
		const leaves = [...proof.leaves];
		leaves[30] = leaves[31];
		expect(await checkDeal({ ...proof, leaves }, cards)).toMatchObject({
			commitment: false,
			ok: false
		});
		expect((await checkDeal({ ...proof, commitment: '0'.repeat(64) }, cards)).ok).toBe(false);
	});

	it('is kept by a saved hand in progress and by the hand record', () => {
		const table = new Table(tableConfig({ seatCount: 2, smallBlind: 50, bigBlind: 100 }));
		table.sit(0, 'a', 'A', 10_000);
		table.sit(1, 'b', 'B', 10_000);
		table.startHand(cryptoDealer, cryptoSalts());
		table.drainEvents();
		const restored = tableFromDict(JSON.parse(JSON.stringify(tableToDict(table))));
		expect(restored.deal).toEqual(table.deal);
		// Without salts, a hand is dealt and saved as before.
		const plain = new Table(tableConfig({ seatCount: 2, smallBlind: 50, bigBlind: 100 }));
		plain.sit(0, 'a', 'A', 10_000);
		plain.sit(1, 'b', 'B', 10_000);
		plain.startHand(cryptoDealer);
		plain.drainEvents();
		expect(plain.deal).toBeNull();
		expect(tableToDict(plain)).not.toHaveProperty('deal_salts');
		const salts = cryptoSalts();
		expect(recordSalts(withDeal({}, salts))).toEqual(salts);
		expect(recordSalts(withDeal({}, null))).toBeNull();
		expect(parseSalts(salts.slice(1))).toBeNull();
	});
});

describe('a live hand, committed and opened', () => {
	it('shows the commitment while the hand is played, and proves what the viewer saw', async () => {
		const server = await new TestServer().start();
		servers.push(server);
		await checkLiveDeals(server);
		expect(cardText({ rank: 14, suit: 'spades' })).toBe('As');
	});
});
