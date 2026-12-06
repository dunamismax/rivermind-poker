// Hand History Studio server slice (P15.1): query filters, private bookmarks with tags
// & notes, personal PokerStars/PHH/JSON exports (strictly D-2 safe, never leaking hidden
// opponent cards), and clean erasure on player deletion.
import { describe, expect, it } from 'vitest';
import { card, cardStr } from '../../engine/cards.ts';
import { Action, apply, handConfig, startHand } from '../engine/state.ts';
import { createApi } from './api.ts';
import { formatPhh, formatPokerStars } from './hand-export.ts';
import type { FinishedHand, HandSummaryItem } from './hands.ts';
import { Site } from './site.ts';
import { UNLIMITED } from './safety.ts';
import { issueSession, COOKIE_NAME } from './auth.ts';

function deckWith(cards: string[]): number[] {
	const prefix = cards.map(card);
	const used = new Set(prefix);
	const rest: number[] = [];
	for (let c = 0; c < 52; c++) if (!used.has(c)) rest.push(c);
	return [...prefix, ...rest];
}

/** Play a heads-up showdown hand where seat 0 (BTN/SB) wins a big pot (all-in) with AA vs KK. */
function makeBigShowdownHand(handNo: number, smallBlind = 50, bigBlind = 100): FinishedHand {
	// Deal order starts left of button (seat 1 = BB, then seat 0 = BTN/SB):
	// seat 1 gets [0,2] = Kd,Kc; seat 0 gets [1,3] = As,Ah; board = [4..8] = 2c,7d,9s,Jh,3c.
	const deck = deckWith(['Kd', 'As', 'Kc', 'Ah', '2c', '7d', '9s', 'Jh', '3c']);
	let state = startHand(handConfig(smallBlind, bigBlind), [2000, 2000], 0, { deck });
	state = apply(state, Action.of('raise', 2000));
	state = apply(state, Action.call());
	return {
		handNo,
		state,
		seats: [
			{ playerId: 'alice', name: 'Alice', bot: null },
			{ playerId: 'bob', name: 'Bob', bot: null }
		]
	};
}

/** Play a heads-up uncontested hand where seat 0 (BTN/SB) folds preflop to seat 1 (BB), keeping Bob's cards hidden. */
function makeUncontestedFoldHand(handNo: number, smallBlind = 25, bigBlind = 50): FinishedHand {
	// seat 1 (BobBot) gets Qs,Qc; seat 0 (Alice) gets 7h,2d.
	const deck = deckWith(['Qs', '7h', 'Qc', '2d', 'Ac', 'Kd', '9h', '5s', '3d']);
	let state = startHand(handConfig(smallBlind, bigBlind), [1000, 1000], 0, { deck });
	state = apply(state, Action.fold());
	return {
		handNo,
		state,
		seats: [
			{ playerId: 'alice', name: 'Alice', bot: null },
			{ playerId: 'bob', name: 'BobBot', bot: 'heuristic' }
		]
	};
}

/** Play a 6-seat hand where Alice (seat 0, BTN) wins a small showdown pot against Carol (seat 2, BB). */
function makeSixSeatHand(handNo: number): FinishedHand {
	// Deal order left of button=0: seats [1,2,3,4,5,0]. Seat 0 gets indices 5 & 11 (Ks, Kh); seat 2 gets 1 & 7 (8s, 8h).
	const deck = deckWith([
		'9c',
		'8s',
		'7h',
		'6d',
		'5c',
		'Ks',
		'9d',
		'8h',
		'7c',
		'6s',
		'5h',
		'Kh',
		'Ad',
		'Td',
		'4c',
		'2s',
		'3h'
	]);
	let state = startHand(handConfig(100, 200), [5000, 5000, 5000, 5000, 5000, 5000], 0, { deck });
	// Fold UTG(3), MP(4), CO(5), BTN(0) raises, SB(1) folds, BB(2) calls, check down.
	state = apply(state, Action.fold());
	state = apply(state, Action.fold());
	state = apply(state, Action.fold());
	state = apply(state, Action.of('raise', 400));
	state = apply(state, Action.fold());
	state = apply(state, Action.call());
	while (state.result === null) state = apply(state, Action.check());
	return {
		handNo,
		state,
		seats: [
			{ playerId: 'alice', name: 'Alice', bot: null },
			{ playerId: 'b1', name: 'Bot One', bot: 'heuristic' },
			{ playerId: 'carol', name: 'Carol Shark', bot: null },
			{ playerId: 'b3', name: 'Bot Three', bot: 'heuristic' },
			{ playerId: 'b4', name: 'Bot Four', bot: 'heuristic' },
			{ playerId: 'b5', name: 'Bot Five', bot: 'heuristic' }
		]
	};
}

async function setup() {
	let now = 1_795_000_000;
	const site = new Site({
		secret: Buffer.from('hands-studio-secret'),
		limits: UNLIMITED,
		clock: () => now
	});
	const api = createApi(site);
	const alice = await site.players.create();
	const bob = await site.players.create();
	const cookieFor = (id: string) => `${COOKIE_NAME}=${issueSession(site.secret, id, now)}`;
	const call = (playerId: string, method: string, path: string, body?: unknown) =>
		api(
			new Request(`http://localhost${path}`, {
				method,
				headers: {
					cookie: cookieFor(playerId),
					...(body !== undefined ? { 'content-type': 'application/json' } : {})
				},
				body: body !== undefined ? JSON.stringify(body) : undefined
			}),
			{ peer: '127.0.0.1' }
		);

	const h1 = makeBigShowdownHand(1, 50, 100);
	site.memoryHands!.add(
		't_cash',
		'Cash Table',
		{
			...h1,
			seats: [
				{ playerId: alice.playerId, name: alice.handle, bot: null },
				{ playerId: bob.playerId, name: 'Rival Bob', bot: null }
			]
		},
		false,
		1_795_000_100,
		false
	);

	const h2 = makeUncontestedFoldHand(2, 25, 50);
	site.memoryHands!.add(
		't_prac',
		'Practice Table',
		{
			...h2,
			seats: [{ playerId: alice.playerId, name: alice.handle, bot: null }, h2.seats[1]]
		},
		true,
		1_795_000_200,
		false
	);

	const h3 = makeSixSeatHand(3);
	const h3Seats = [...h3.seats];
	h3Seats[0] = { playerId: alice.playerId, name: alice.handle, bot: null };
	h3Seats[2] = { playerId: bob.playerId, name: 'Carol Shark', bot: null };
	site.memoryHands!.add(
		't_tourney',
		'Tourney Table',
		{ ...h3, seats: h3Seats },
		false,
		1_795_000_300,
		true
	);

	return { site, api, alice, bob, call, advance: (s: number) => (now += s) };
}

describe('P15.1 Hand History Studio (memory + API)', () => {
	it('filters GET /api/hands by kind, stakes, seats, result, showdown, position, opponent, time, bookmarks and tags', async () => {
		const { alice, call } = await setup();

		const listIds = async (qs: string) => {
			const res = await call(alice.playerId, 'GET', `/api/hands${qs}`);
			expect(res.status, await res.clone().text()).toBe(200);
			const data = (await res.json()) as { hands: HandSummaryItem[]; more: boolean };
			return data.hands.map((h) => h.hand_id);
		};

		expect(await listIds('')).toEqual(['3', '2', '1']);
		expect(await listIds('?kind=cash')).toEqual(['1']);
		expect(await listIds('?kind=practice')).toEqual(['2']);
		expect(await listIds('?kind=tournament')).toEqual(['3']);
		expect(await listIds('?stakes=100')).toEqual(['1']);
		expect(await listIds('?stakes=50/100')).toEqual(['1']);
		expect(await listIds('?stakes=25/50')).toEqual(['2']);
		expect(await listIds('?stakes=100/200')).toEqual(['3']);
		expect(await listIds('?seats=6')).toEqual(['3']);
		expect(await listIds('?seats=2')).toEqual(['2', '1']);
		expect(await listIds('?result=won')).toEqual(['3', '1']);
		expect(await listIds('?result=lost')).toEqual(['2']);
		expect(await listIds('?result=big')).toEqual(['1']);
		expect(await listIds('?showdown=true')).toEqual(['3', '1']);
		expect(await listIds('?showdown=false')).toEqual(['2']);
		expect(await listIds('?position=BTN')).toEqual(['3', '2', '1']);
		expect(await listIds('?position=BB')).toEqual([]);
		expect(await listIds('?opponent=rival')).toEqual(['1']);
		expect(await listIds('?opponent=SHARK')).toEqual(['3']);
		expect(await listIds('?from=1795000150&to=1795000250')).toEqual(['2']);
		expect(await listIds('?from=2026-11-18T11:00:00Z')).toEqual(['3', '2', '1']);
		expect(await listIds('?bookmarked=true')).toEqual([]);
		expect(await listIds('?bookmarked=false')).toEqual(['3', '2', '1']);

		// Invalid query filters return 400 cleanly.
		for (const bad of [
			'?kind=plo',
			'?stakes=abc',
			'?stakes=50/100/200',
			'?seats=10',
			'?result=chop',
			'?position=UTG9',
			'?from=notadate',
			'?from=2000&to=1000'
		]) {
			expect((await call(alice.playerId, 'GET', `/api/hands${bad}`)).status, bad).toBe(400);
		}
	});

	it('creates, updates, filters, deletes and erases private hand bookmarks', async () => {
		const { site, alice, bob, call } = await setup();

		// Bookmark hand #1 with tags + note (deduplicating case-insensitively).
		const saved = await call(alice.playerId, 'POST', '/api/hands/1/bookmark', {
			tags: ['Bluff', 'Review', 'bluff'],
			note: 'All-in preflop cooler with aces.'
		});
		expect(saved.status, await saved.clone().text()).toBe(200);
		expect(await saved.json()).toMatchObject({
			hand_id: '1',
			tags: ['Bluff', 'Review'],
			note: 'All-in preflop cooler with aces.'
		});

		// Bookmark appears on GET /api/hands and GET /api/hands/:id, and filters work.
		const filtered = await call(alice.playerId, 'GET', '/api/hands?bookmarked=true&tag=review');
		const list = (await filtered.json()) as { hands: HandSummaryItem[] };
		expect(list.hands).toHaveLength(1);
		expect(list.hands[0]).toMatchObject({
			hand_id: '1',
			bookmark: { tags: ['Bluff', 'Review'], note: 'All-in preflop cooler with aces.' }
		});

		const detailRes = await call(alice.playerId, 'GET', '/api/hands/1');
		expect(await detailRes.json()).toMatchObject({
			bookmark: { tags: ['Bluff', 'Review'], note: 'All-in preflop cooler with aces.' }
		});
		// Unbookmarked hand #2 omits the bookmark property (backwards-compatible).
		const detail2 = (await (await call(alice.playerId, 'GET', '/api/hands/2')).json()) as Record<
			string,
			unknown
		>;
		expect('bookmark' in detail2).toBe(false);

		// Bob cannot bookmark hand #2 (Alice's practice hand); gets 404.
		expect(
			(await call(bob.playerId, 'POST', '/api/hands/2/bookmark', { tags: ['Review'] })).status
		).toBe(404);
		// Validation: note > 500 chars and > 10 tags rejected.
		expect(
			(await call(alice.playerId, 'POST', '/api/hands/1/bookmark', { note: 'x'.repeat(501) }))
				.status
		).toBe(400);
		expect(
			(
				await call(alice.playerId, 'POST', '/api/hands/1/bookmark', {
					tags: Array.from({ length: 11 }, (_, i) => `tag${i}`)
				})
			).status
		).toBe(400);

		// Delete bookmark returns 204 and clears it.
		expect((await call(alice.playerId, 'DELETE', '/api/hands/1/bookmark')).status).toBe(204);
		expect(await site.hands.getBookmark(alice.playerId, '1')).toBeNull();

		// Site.erase removes bookmarks cleanly.
		await call(alice.playerId, 'POST', '/api/hands/1/bookmark', { tags: ['Cooler'] });
		expect(await site.hands.getBookmark(alice.playerId, '1')).not.toBeNull();
		await site.markDeleted(alice.playerId);
		await site.erase(alice.playerId);
		expect(await site.hands.getBookmark(alice.playerId, '1')).toBeNull();
	});

	it('exports PokerStars, PHH and JSON personally with zero hidden-card leakage (D-2)', async () => {
		const { site, alice, bob, call } = await setup();
		await call(alice.playerId, 'POST', '/api/hands/1/bookmark', {
			tags: ['Cooler'],
			note: 'AA vs KK'
		});

		// Hand #2 is Alice folding 7h 2d preflop against BobBot holding Qs Qc (never shown!).
		const played2 = (await site.hands.get('2'))!;
		const ps2 = formatPokerStars(played2, 0);
		expect(ps2).toContain(`Dealt to ${alice.handle} [7h 2d]`);
		expect(ps2).not.toContain('Qs');
		expect(ps2).not.toContain('Qc');

		const phh2 = formatPhh(played2, 0);
		expect(phh2).toContain('variant = "NT"');
		expect(phh2).toContain('7h2d');
		expect(phh2).toContain('????');
		expect(phh2).not.toContain('Qs');
		expect(phh2).not.toContain('Qc');

		// Single-hand endpoints check ownership, format validation, headers and content.
		expect((await call(alice.playerId, 'GET', '/api/hands/2/export?format=csv')).status).toBe(400);
		expect((await call(bob.playerId, 'GET', '/api/hands/2/export?format=pokerstars')).status).toBe(
			404
		);

		const singlePs = await call(alice.playerId, 'GET', '/api/hands/1/export?format=pokerstars');
		expect(singlePs.status).toBe(200);
		expect(singlePs.headers.get('cache-control')).toBe('no-store');
		expect(singlePs.headers.get('content-disposition')).toBe(
			'attachment; filename="rivermind-hand-1.txt"'
		);
		const ps1Text = await singlePs.text();
		expect(ps1Text).toContain('PokerStars Hand #1:');
		expect(ps1Text).toContain('*** SHOW DOWN ***');
		expect(ps1Text).toContain('shows [As Ah]');
		expect(ps1Text).toContain('shows [Kd Kc]');

		const singleJson = await call(alice.playerId, 'GET', '/api/hands/1/export?format=json');
		expect(singleJson.status).toBe(200);
		const parsedSingle = (await singleJson.json()) as Record<string, unknown>;
		expect(parsedSingle.bookmark).toEqual({ tags: ['Cooler'], note: 'AA vs KK' });

		// Batch export respects filters (kind=practice exports only hand #2, never leaking Qs/Qc).
		const batchPhh = await call(
			alice.playerId,
			'GET',
			'/api/hands/export?format=phh&kind=practice'
		);
		expect(batchPhh.status).toBe(200);
		expect(batchPhh.headers.get('content-disposition')).toBe(
			'attachment; filename="rivermind-hands.phhs"'
		);
		const batchText = await batchPhh.text();
		expect(batchText).toContain('[hand_2]');
		expect(batchText).not.toContain('[hand_1]');
		expect(batchText).not.toContain(cardStr(card('Qs')));

		const batchJson = await call(
			alice.playerId,
			'GET',
			'/api/hands/export?format=json&bookmarked=true'
		);
		expect(batchJson.status).toBe(200);
		const parsedBatch = (await batchJson.json()) as {
			format: string;
			count: number;
			hands: { hand: { hand_id: string }; bookmark?: { tags: string[] } }[];
		};
		expect(parsedBatch.format).toBe('rivermind-hands-v1');
		expect(parsedBatch.count).toBe(1);
		expect(parsedBatch.hands[0].hand.hand_id).toBe('1');
		expect(parsedBatch.hands[0].bookmark?.tags).toEqual(['Cooler']);
	});
});
