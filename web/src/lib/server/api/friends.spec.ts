// Friends, public profiles and invites to tables (P11.4), through the API of a whole
// table server in memory: who may have friends, requests both ways, presence, blocks
// and mutes (P4.5), invites that open private tables, and the leaderboards' listing.
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { publicRef } from './auth.ts';
import { FRIENDLESS } from './api.ts';
import { MAX_FRIENDS, MemoryFriends } from './friends.ts';
import { UNLISTED } from './leaderboard.ts';
import { Player, TestServer } from './tables.testing.ts';

let server: TestServer;

beforeEach(async () => {
	server = await new TestServer({ seed: 11 }).start();
});

afterEach(async () => {
	await server.stop();
});

/** A guest who signs in and, if named, chooses a username. */
async function account(name: string | null): Promise<Player> {
	const player = await Player.create(server);
	await server.site.accounts.link(player.playerId, 'google', `sub-${player.playerId}`);
	if (name) {
		const record = (await server.site.player(player.playerId))!;
		const chosen = await server.site.setUsername(record, name);
		expect(chosen.ok, name).toBe(true);
	}
	return player;
}

const friends = (player: Player) => player.json<p.FriendsResponse>('GET', '/api/friends');

describe('friends', () => {
	it('lets only accounts with a username have friends', async () => {
		const guest = await Player.create(server);
		expect((await friends(guest)).unable).toBe(FRIENDLESS.guest);
		const asked = await guest.request('POST', '/api/friends', { username: 'Ann_A' });
		expect(asked.status).toBe(403);
		const nameless = await account(null);
		expect((await friends(nameless)).unable).toBe(FRIENDLESS.username);
		const ann = await account('Ann_A');
		expect(await friends(ann)).toEqual({ friends: [], invites: [], unable: null });
		const missing = await ann.request('POST', '/api/friends', { username: 'Nobody_Here' });
		expect(missing.status).toBe(404);
		expect((await ann.request('POST', '/api/friends', { username: 'ann_a' })).status).toBe(400);
	});

	it('sends, accepts, declines and removes, with presence for friends alone', async () => {
		const ann = await account('Ann_A');
		const bo = await account('Bo_B');
		const sent = await ann.request('POST', '/api/friends', { username: 'bo_b' });
		expect(sent.status).toBe(201);
		const asked = ((await sent.json()) as p.FriendsResponse).friends;
		expect(asked).toMatchObject([{ name: 'Bo_B', status: 'outgoing', presence: null }]);
		const waiting = (await friends(bo)).friends;
		expect(waiting).toMatchObject([{ name: 'Ann_A', status: 'incoming', presence: null }]);
		// Asking twice changes nothing.
		expect((await ann.request('POST', '/api/friends', { username: 'Bo_B' })).status).toBe(200);
		// Bo accepts by reference.
		const ref = waiting[0].ref;
		expect((await bo.request('POST', `/api/friends/${ref}/accept`)).status).toBe(200);
		expect((await friends(ann)).friends).toMatchObject([
			{ name: 'Bo_B', status: 'friends', presence: 'offline', table_name: null }
		]);
		// At a public table Bo is playing there with both table_name and table_id (P14.2).
		const boTable = await bo.newTable(6, 'calling_station');
		await server.settle();
		expect((await friends(ann)).friends[0]).toMatchObject({
			presence: 'playing',
			table_name: server.runner(boTable).name,
			table_id: boTable
		});
		// At a private table, table_name and table_id stay hidden (null).
		const boPrivate = await bo.newTable(2, 'calling_station', { private: true });
		await server.runner(boTable).leave(bo.playerId);
		await server.settle();
		expect((await friends(ann)).friends[0]).toMatchObject({
			presence: 'playing',
			table_name: null,
			table_id: null
		});
		expect(boPrivate).toBeTruthy();
		// Ann unfriends; Bo's list empties too.
		const annRef = (await friends(bo)).friends[0].ref;
		expect(
			(await ann.request('DELETE', `/api/friends/${(await friends(ann)).friends[0].ref}`)).status
		).toBe(200);
		expect((await friends(bo)).friends).toEqual([]);
		// A request to someone who already asked you accepts theirs.
		await bo.request('POST', '/api/friends', { username: 'Ann_A' });
		expect(
			(await ann.json<p.FriendsResponse>('POST', '/api/friends', { username: 'Bo_B' })).friends[0]
				.status
		).toBe('friends');
		// And a decline is a removal from the other side.
		const cy = await account('Cy_C');
		await cy.request('POST', '/api/friends', { username: 'Bo_B' });
		const cyRef = (await friends(bo)).friends.find((f) => f.name === 'Cy_C')!.ref;
		expect((await bo.request('DELETE', `/api/friends/${cyRef}`)).status).toBe(200);
		expect((await friends(cy)).friends).toEqual([]);
		expect((await bo.request('DELETE', `/api/friends/${cyRef}`)).status).toBe(404);
		expect(annRef).toBeTruthy();
	});

	it('invites a friend to a private table, which the invite then opens', async () => {
		const ann = await account('Ann_A');
		const bo = await account('Bo_B');
		await ann.request('POST', '/api/friends', { username: 'Bo_B' });
		await bo.request('POST', `/api/friends/${(await friends(bo)).friends[0].ref}/accept`);
		const boRef = (await friends(ann)).friends[0].ref;
		const tableId = await ann.newTable(6, 'calling_station', { private: true });
		await server.settle();
		// Not at the table: refused.
		const elsewhere = await bo.request('POST', `/api/friends/${boRef}/invite`, {
			table_id: tableId
		});
		expect(elsewhere.status).toBe(404);
		const sent = await ann.request('POST', `/api/friends/${boRef}/invite`, { table_id: tableId });
		expect(sent.status).toBe(204);
		const [invite] = (await friends(bo)).invites;
		expect(invite).toMatchObject({ from: 'Ann_A', table: { table_id: tableId, private: true } });
		// The code opens the private table for Bo alone.
		expect((await bo.request('GET', `/api/invites/${invite.code}`)).status).toBe(200);
		const cy = await account('Cy_C');
		expect((await cy.request('GET', `/api/invites/${invite.code}`)).status).toBe(404);
		const seated = await bo.request('POST', `/api/tables/${tableId}/seat`, {
			invite: invite.code,
			buy_in: 4000
		});
		expect(seated.status, await seated.clone().text()).toBe(200);
		// Dismissed, it is gone.
		await bo.request('DELETE', `/api/friends/invites/${invite.code}`);
		expect((await friends(bo)).invites).toEqual([]);
		// Strangers cannot be invited.
		const stranger = await cy.request('POST', `/api/friends/${boRef}/invite`, {
			table_id: tableId
		});
		expect(stranger.status).toBe(404);
	});

	it('hides a muter’s invites and ends a friendship on a block', async () => {
		const ann = await account('Ann_A');
		const bo = await account('Bo_B');
		await ann.request('POST', '/api/friends', { username: 'Bo_B' });
		await bo.request('POST', `/api/friends/${(await friends(bo)).friends[0].ref}/accept`);
		const boRef = (await friends(ann)).friends[0].ref;
		const tableId = await ann.newTable(6, null);
		const seated = await bo.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 4000 });
		expect(seated.status, await seated.clone().text()).toBe(200);
		await server.settle();
		const seats = server.runner(tableId).table.players();
		const annSeat = [...seats].find(([, pl]) => pl.playerId === ann.playerId)![0];
		const boSeat = [...seats].find(([, pl]) => pl.playerId === bo.playerId)![0];
		// Bo mutes Ann: her invite is sent as far as she knows, and Bo never sees it.
		await bo.request('PUT', '/api/relations', { table_id: tableId, seat: annSeat, kind: 'mute' });
		expect(
			(await ann.request('POST', `/api/friends/${boRef}/invite`, { table_id: tableId })).status
		).toBe(204);
		expect((await friends(bo)).invites).toEqual([]);
		// Ann blocks Bo: no longer friends, cannot ask again, and Bo cannot find her.
		await ann.request('PUT', '/api/relations', { table_id: tableId, seat: boSeat, kind: 'block' });
		expect((await friends(ann)).friends).toEqual([]);
		expect((await friends(bo)).friends).toEqual([]);
		expect((await bo.request('POST', '/api/friends', { username: 'Ann_A' })).status).toBe(404);
		expect((await bo.request('GET', '/api/players/Ann_A')).status).toBe(404);
	});

	it('sends friend requests by seat public ref alongside username (P14.2)', async () => {
		const ann = await account('Ann_A');
		const bo = await account('Bo_B');
		const guest = await Player.create(server);
		const boRef = publicRef(bo.playerId);
		const annRef = publicRef(ann.playerId);
		const guestRef = publicRef(guest.playerId);

		// Invalid ref -> 400; self ref -> 400; guest without username -> 400
		expect((await ann.request('POST', '/api/friends', { ref: 'not-hex' })).status).toBe(400);
		expect((await ann.request('POST', '/api/friends', { ref: annRef })).status).toBe(400);
		expect((await ann.request('POST', '/api/friends', { ref: guestRef })).status).toBe(400);

		// Adding a named account by ref works (even when seated at a table or via Site.playerByRef)
		await bo.newTable(2, 'calling_station');
		await server.settle();
		const sent = await ann.request('POST', '/api/friends', { ref: boRef });
		expect(sent.status).toBe(201);
		expect(((await sent.json()) as p.FriendsResponse).friends).toMatchObject([
			{ ref: boRef, name: 'Bo_B', status: 'outgoing' }
		]);
		// Bo accepting by sending ann's ref completes the friendship
		const accepted = await bo.request('POST', '/api/friends', { ref: annRef });
		expect(accepted.status).toBe(200);
		expect(((await accepted.json()) as p.FriendsResponse).friends).toMatchObject([
			{ ref: annRef, name: 'Ann_A', status: 'friends' }
		]);
	});
});

describe('public profiles', () => {
	it('shows a listed account to anyone, a hidden one only to its friends and itself', async () => {
		const ann = await account('Ann_A');
		const bo = await account('Bo_B');
		const seen = await bo.json<p.PublicProfile>('GET', '/api/players/ann_a');
		expect(seen).toMatchObject({
			name: 'Ann_A',
			listed: true,
			relation: null,
			you: false,
			stats: { hands: 0 },
			mutual_hands: 0
		});
		expect(seen.badges).toEqual([]);
		const annRecord = (await server.site.player(ann.playerId))!;
		await server.site.setListed(annRecord, false);
		expect(await bo.json<p.PublicProfile>('GET', '/api/players/Ann_A')).toMatchObject({
			listed: false,
			stats: null,
			since: null
		});
		expect(await ann.json<p.PublicProfile>('GET', '/api/players/Ann_A')).toMatchObject({
			you: true,
			stats: { hands: 0 }
		});
		await bo.request('POST', '/api/friends', { username: 'Ann_A' });
		expect((await bo.json<p.PublicProfile>('GET', '/api/players/Ann_A')).relation).toBe('outgoing');
		await ann.request('POST', `/api/friends/${(await friends(ann)).friends[0].ref}/accept`);
		expect(await bo.json<p.PublicProfile>('GET', '/api/players/Ann_A')).toMatchObject({
			relation: 'friends',
			stats: { hands: 0 }
		});
		expect((await bo.request('GET', '/api/players/Nobody_Here')).status).toBe(404);
	});
});

describe('the leaderboards through the API', () => {
	it('says why a player is not listed, and lists a listed account with enough hands', async () => {
		const guest = await Player.create(server);
		const board = await guest.json<p.LeaderboardResponse>('GET', '/api/leaderboard?period=day');
		expect(board).toMatchObject({ period: 'day', rank: 'net', entries: [], total: 0 });
		expect(board.you.unlisted).toBe(UNLISTED.guest);
		expect((await guest.request('GET', '/api/leaderboard?period=year')).status).toBe(400);
		expect((await guest.request('GET', '/api/leaderboard?rank=luck')).status).toBe(400);
		const nameless = await account(null);
		const unnamed = await nameless.json<p.LeaderboardResponse>('GET', '/api/leaderboard');
		expect(unnamed.you.unlisted).toBe(UNLISTED.username);
		const ann = await account('Ann_A');
		expect((await ann.json<p.LeaderboardResponse>('GET', '/api/leaderboard')).you.unlisted).toBe(
			UNLISTED.hands(50)
		);
		const hidden = await ann.json<p.AccountResponse>('PUT', '/api/account/listed', {
			listed: false
		});
		expect(hidden.listed).toBe(false);
		expect((await ann.json<p.LeaderboardResponse>('GET', '/api/leaderboard')).you.unlisted).toBe(
			UNLISTED.hidden
		);
		expect((await guest.request('PUT', '/api/account/listed', { listed: true })).status).toBe(403);
		const analytics = await ann.json<p.AnalyticsResponse>('GET', '/api/analytics');
		expect(analytics.stats.hands).toBe(0);
		expect(analytics.badges.every((b) => !b.earned)).toBe(true);
	});
});

describe('the friend store', () => {
	it('keeps one friendship per pair and refuses an overfull one', async () => {
		const store = new MemoryFriends();
		expect(await store.request('a', 'b', 1)).toBe('sent');
		expect(await store.request('a', 'b', 2)).toBe('already');
		expect(await store.accept('a', 'b', 3)).toBe(false);
		expect(await store.request('b', 'a', 4)).toBe('accepted');
		expect(await store.links('a')).toEqual([{ otherId: 'b', status: 'friends', since: 4 }]);
		for (let i = 0; i < MAX_FRIENDS; i++) {
			await store.request(`x${i}`, 'z', i);
			await store.accept('z', `x${i}`, i);
		}
		expect(await store.request('a', 'z', 9)).toBe('full');
		await store.erase('z');
		expect(await store.links('x1')).toEqual([]);
	});
});
