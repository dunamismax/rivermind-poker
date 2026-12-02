// A live table's deals, checked as a player checks them (P7.9): deal.spec.ts runs it
// in memory and deal.db.spec.ts with every hand stored in PostgreSQL.
import { expect } from 'vitest';
import { checkDeal, shownCards } from '../../deal.ts';
import type * as p from '../../protocol-v2.ts';
import { Player, type TestServer } from './tables.testing.ts';

/**
 * Play three hands against the calling bot, then check each one's hand history:
 * its proof's commitment is the one the table showed from the hand's first view
 * to its last, it opens exactly the cards the viewer saw, and they check.
 */
export async function checkLiveDeals(server: TestServer): Promise<void> {
	const alice = await Player.create(server);
	const tableId = await alice.newTable(2, 'calling_station');
	const socket = await alice.socket();
	await socket.join(tableId);
	const seen = new Map<number, string>();
	const done: number[] = [];
	await socket.playUntil(tableId, (m) => {
		const hand = m.view.hand;
		if (hand?.commitment) {
			const before = seen.get(hand.hand_no);
			if (before !== undefined) expect(hand.commitment).toBe(before);
			seen.set(hand.hand_no, hand.commitment);
		}
		if (hand?.result && !done.includes(hand.hand_no)) done.push(hand.hand_no);
		return done.length >= 3;
	});
	await server.settle();
	const list = await alice.json<p.HandListResponse>('GET', '/api/hands');
	expect(list.hands.length).toBeGreaterThanOrEqual(3);
	for (const summary of list.hands) {
		const detail = await alice.json<p.HandDetail>('GET', `/api/hands/${summary.hand_id}`);
		const proof = detail.deal as p.DealProof;
		expect(proof.commitment).toBe(seen.get(summary.hand_no));
		const cards = shownCards(detail);
		expect(proof.opened.map((o) => o.card).sort()).toEqual([...cards].sort());
		expect(await checkDeal(proof, cards)).toMatchObject({ ok: true, mismatched: [], unproved: [] });
		const bot = detail.seats.find((s) => !s.you)!;
		if (!bot.shown) expect(proof.opened.length).toBe(2 + detail.hand.board.length);
	}
}
