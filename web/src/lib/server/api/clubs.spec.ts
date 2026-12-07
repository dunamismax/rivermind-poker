// Play-money Home-Game Clubs, club-scoped cash tables & SNG/MTT tournaments,
// opt-in club push alerts, club leaderboards & deletion cleanup (P14.3).
import { createECDH, randomBytes } from 'node:crypto';
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { CLUB_MAX_MEMBERS } from './clubs.ts';
import { newVapidKeys } from './push-crypto.ts';
import { WebPushSender } from './push.ts';
import { Player, TestServer, type TableMessage } from './tables.testing.ts';

interface ClubMemberView {
	ref: string;
	name: string;
	role: 'owner' | 'admin' | 'member';
	joined_at: number;
	you: boolean;
}

interface ClubDetailView {
	id: string;
	name: string;
	tag: string;
	invite_code: string;
	role: 'owner' | 'admin' | 'member';
	member_count: number;
	season_started_at: number;
	created_at: number;
	members: ClubMemberView[];
	tables: p.TableSummary[];
	tournaments: p.TableSummary[];
}

interface ClubLeaderboardView {
	club_id: string;
	period: 'season' | 'all';
	season_started_at: number;
	entries: {
		rank: number;
		ref: string;
		name: string;
		role: string;
		hands: number;
		cash_net: number;
		bb_per_100: number | null;
		tournaments_played: number;
		tournament_wins: number;
		tournament_cashes: number;
		tournament_net: number;
		tournament_points: number;
		you: boolean;
	}[];
}

const servers: TestServer[] = [];
afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

async function signedInUser(server: TestServer, username: string): Promise<Player> {
	const player = await Player.create(server);
	await server.site.accounts.link(player.playerId, 'google', `sub_${username}_${Math.random()}`);
	const res = await player.request('PUT', '/api/account/username', { username });
	expect(res.status, await res.clone().text()).toBe(200);
	(player as { name: string }).name = username;
	return player;
}

function browserKeys() {
	const ecdh = createECDH('prime256v1');
	ecdh.generateKeys();
	return {
		p256dh: ecdh.getPublicKey().toString('base64url'),
		auth: randomBytes(16).toString('base64url')
	};
}

describe('Home-Game Clubs HTTP API (P14.3)', () => {
	it('restricts clubs to signed-in username accounts, filters profanity, and manages roles, kicks & owner transfer', async () => {
		const server = await new TestServer({ seed: 41 }).start();
		servers.push(server);

		// Guest cannot create a club
		const guest = await Player.create(server);
		expect(
			(await guest.request('POST', '/api/clubs', { name: 'Friday Night', tag: 'FNP' })).status
		).toBe(403);

		// Signed-in without username cannot create a club
		const nameless = await Player.create(server);
		await server.site.accounts.link(nameless.playerId, 'google', 'sub_nameless');
		expect(
			(await nameless.request('POST', '/api/clubs', { name: 'Friday Night', tag: 'FNP' })).status
		).toBe(403);

		const alice = await signedInUser(server, 'AliceClub');
		const bob = await signedInUser(server, 'BobClub');
		const carol = await signedInUser(server, 'CarolClub');
		const outsider = await signedInUser(server, 'OutsiderClub');

		// Profanity-filtered club name & invalid tag rejected
		expect(
			(await alice.request('POST', '/api/clubs', { name: 'Fuckers Club', tag: 'FCK' })).status
		).toBe(400);
		expect(
			(await alice.request('POST', '/api/clubs', { name: 'Good Club', tag: 'X' })).status
		).toBe(400);

		// Create club
		const created = await alice.json<ClubDetailView>('POST', '/api/clubs', {
			name: 'Friday Night Felt',
			tag: 'fnf'
		});
		expect(created.name).toBe('Friday Night Felt');
		expect(created.tag).toBe('FNF');
		expect(created.role).toBe('owner');
		expect(created.member_count).toBe(1);
		expect(created.invite_code.length).toBeGreaterThanOrEqual(8);

		// Non-member cannot view club or leaderboard
		expect((await outsider.request('GET', `/api/clubs/${created.id}`)).status).toBe(404);
		expect((await outsider.request('GET', `/api/clubs/${created.id}/leaderboard`)).status).toBe(
			404
		);

		// Bob and Carol join by invite code
		const bobJoined = await bob.json<ClubDetailView>('POST', '/api/clubs/join', {
			invite_code: created.invite_code.toLowerCase()
		});
		expect(bobJoined.id).toBe(created.id);
		expect(bobJoined.role).toBe('member');
		expect(bobJoined.member_count).toBe(2);

		await carol.json<ClubDetailView>('POST', '/api/clubs/join', {
			invite_code: created.invite_code
		});

		const detail = await alice.json<ClubDetailView>('GET', `/api/clubs/${created.id}`);
		expect(detail.member_count).toBe(3);
		const bobRef = detail.members.find((m) => m.name === 'BobClub')!.ref;
		const carolRef = detail.members.find((m) => m.name === 'CarolClub')!.ref;

		// Non-owner cannot promote
		expect(
			(
				await bob.request('POST', `/api/clubs/${created.id}/members/${carolRef}/role`, {
					role: 'admin'
				})
			).status
		).toBe(403);

		// Owner promotes Bob to admin
		const promoted = await alice.json<ClubDetailView>(
			'POST',
			`/api/clubs/${created.id}/members/${bobRef}/role`,
			{ role: 'admin' }
		);
		expect(promoted.members.find((m) => m.ref === bobRef)?.role).toBe('admin');

		// Admin can kick regular member Carol, cannot kick owner Alice
		const aliceRef = promoted.members.find((m) => m.name === 'AliceClub')!.ref;
		expect(
			(await bob.request('DELETE', `/api/clubs/${created.id}/members/${aliceRef}`)).status
		).toBe(403);
		expect(
			(await bob.request('DELETE', `/api/clubs/${created.id}/members/${carolRef}`)).status
		).toBe(204);

		// Owner leaves -> ownership transfers cleanly to admin Bob
		expect((await alice.request('POST', `/api/clubs/${created.id}/leave`)).status).toBe(204);
		const afterLeave = await bob.json<ClubDetailView>('GET', `/api/clubs/${created.id}`);
		expect(afterLeave.role).toBe('owner');
		expect(afterLeave.member_count).toBe(1);

		// Last member leaves -> club deleted
		expect((await bob.request('POST', `/api/clubs/${created.id}/leave`)).status).toBe(204);
		expect((await bob.request('GET', `/api/clubs/${created.id}`)).status).toBe(404);
	});

	it('enforces max roster cap of 50 members', async () => {
		const server = await new TestServer({ seed: 42 }).start();
		servers.push(server);
		const owner = await signedInUser(server, 'CapOwner');
		const club = await owner.json<ClubDetailView>('POST', '/api/clubs', {
			name: 'Roster Cap Club',
			tag: 'CAP'
		});
		for (let i = 1; i < CLUB_MAX_MEMBERS; i++) {
			const res = await server.site.clubs.joinByCode(
				`p_synthetic_${i}`,
				club.invite_code,
				1000 + i
			);
			expect(res.ok).toBe(true);
		}
		const overflow = await signedInUser(server, 'OverflowUser');
		const denied = await overflow.request('POST', '/api/clubs/join', {
			invite_code: club.invite_code
		});
		expect(denied.status).toBe(409);
	});

	it('launches club cash tables & SNG/MTT visible to members without invite links, sends opt-in push alerts, and tracks club-only leaderboards', async () => {
		const sentPushes: string[] = [];
		const web = new WebPushSender(newVapidKeys(), 'https://rivermindpoker.com', {
			extraHosts: [/^push\.test$/],
			fetcher: (async (url: string | URL) => {
				sentPushes.push(String(url));
				return new Response(null, { status: 201 });
			}) as typeof fetch
		});
		const server = await new TestServer({
			seed: 43,
			site: { push: { web } }
		}).start();
		servers.push(server);

		const alice = await signedInUser(server, 'ClubHost');
		const bob = await signedInUser(server, 'ClubOptIn');
		const carol = await signedInUser(server, 'ClubOptOut');
		const stranger = await signedInUser(server, 'StrangerUser');

		const club = await alice.json<ClubDetailView>('POST', '/api/clubs', {
			name: 'Home Game Crew',
			tag: 'HGC'
		});
		await bob.json('POST', '/api/clubs/join', { invite_code: club.invite_code });
		await carol.json('POST', '/api/clubs/join', { invite_code: club.invite_code });

		// Bob subscribes AND opts in to `club: true`; Carol subscribes with default `club: false`.
		await bob.json('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://push.test/bob',
			...browserKeys()
		});
		await bob.json('PUT', '/api/push/preferences', {
			turn: true,
			friends: true,
			invites: true,
			club: true
		});
		await carol.json('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://push.test/carol',
			...browserKeys()
		});

		// Stranger cannot launch a club table
		expect(
			(
				await stranger.request('POST', '/api/tables', {
					seats: 2,
					bots: 'heuristic',
					big_blind: 100,
					buy_in: 10_000,
					club_id: club.id
				})
			).status
		).toBe(403);

		// Alice launches a club cash table
		const cash = await alice.json<p.NewTableResponse>('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 10_000,
			club_id: club.id
		});
		await server.settle();

		// Push delivered ONLY to opted-in Bob, NEVER to opt-out Carol or creator Alice
		expect(sentPushes).toEqual(['https://push.test/bob']);

		// Hidden from public lobby for stranger, visible in GET /api/clubs/:id for Bob
		const publicTables = await stranger.json<p.TableListResponse>('GET', '/api/tables');
		expect(publicTables.tables.some((t) => t.table_id === cash.table_id)).toBe(false);

		const bobClub = await bob.json<ClubDetailView>('GET', `/api/clubs/${club.id}`);
		expect(bobClub.tables.some((t) => t.table_id === cash.table_id)).toBe(true);

		// Stranger cannot sit or join without invite
		expect((await stranger.request('POST', `/api/tables/${cash.table_id}/seat`, {})).status).toBe(
			404
		);

		// Bob sits at the club cash table WITHOUT pasting an invite code!
		const bobSat = await bob.request('POST', `/api/tables/${cash.table_id}/seat`, {
			buy_in: 10_000
		});
		expect(bobSat.status, await bobSat.clone().text()).toBe(200);

		// Play 1 hand at the club cash table so club cash_net & hands populate
		const [wsA, wsB] = await Promise.all([alice.socket(), bob.socket()]);
		await Promise.all([wsA.join(cash.table_id), wsB.join(cash.table_id)]);
		await Promise.all([
			wsA.playUntil(cash.table_id, (m: TableMessage) =>
				m.events.some((e) => e.kind === 'hand_ended')
			),
			wsB.playUntil(cash.table_id, (m: TableMessage) =>
				m.events.some((e) => e.kind === 'hand_ended')
			)
		]);
		await server.settle();

		// Alice also plays a non-club public cash hand — must NOT count on the club leaderboard!
		const pub = await alice.json<p.NewTableResponse>('POST', '/api/tables', {
			seats: 2,
			bots: 'heuristic',
			big_blind: 100,
			buy_in: 10_000,
			private: false
		});
		const wsPub = await alice.socket();
		await wsPub.join(pub.table_id);
		await wsPub.playUntil(pub.table_id, (m: TableMessage) =>
			m.events.some((e) => e.kind === 'hand_ended')
		);
		await server.settle();

		// Launch a club SNG & a club MTT; both show up in GET /api/clubs/:id and let Bob register with no invite
		const sng = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 0,
			level_seconds: 180,
			bots: null,
			kind: 'sng',
			club_id: club.id
		});
		const mtt = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 6,
			buy_in: 0,
			level_seconds: 180,
			bots: 'heuristic',
			kind: 'mtt',
			field: 12,
			club_id: club.id
		});
		const bobHub = await bob.json<ClubDetailView>('GET', `/api/clubs/${club.id}`);
		expect(bobHub.tournaments.map((t) => t.table_id)).toEqual(
			expect.arrayContaining([sng.table_id, mtt.table_id])
		);
		expect(
			(await stranger.request('POST', `/api/tournaments/${sng.table_id}/register`, {})).status
		).toBe(404);
		expect(
			(await bob.request('POST', `/api/tournaments/${sng.table_id}/register`, {})).status
		).toBe(200);
		expect(
			(await bob.request('POST', `/api/tournaments/${mtt.table_id}/register`, {})).status
		).toBe(200);

		// Check club leaderboard (season & all): strictly 1 club hand each for Alice & Bob (zero public hands!)
		const board = await alice.json<ClubLeaderboardView>(
			'GET',
			`/api/clubs/${club.id}/leaderboard?period=season`
		);
		expect(board.period).toBe('season');
		const aliceRow = board.entries.find((e) => e.name === 'ClubHost')!;
		const bobRow = board.entries.find((e) => e.name === 'ClubOptIn')!;
		expect(aliceRow.hands).toBe(1);
		expect(bobRow.hands).toBe(1);
		expect(aliceRow.cash_net + bobRow.cash_net).toBe(0);

		const allBoard = await alice.json<ClubLeaderboardView>(
			'GET',
			`/api/clubs/${club.id}/leaderboard?period=all`
		);
		expect(allBoard.entries.find((e) => e.name === 'ClubHost')!.hands).toBe(1);

		// Deleting Carol cleanly removes her from the club
		await carol.request('DELETE', '/api/guest', { confirm: true });
		const afterErase = await alice.json<ClubDetailView>('GET', `/api/clubs/${club.id}`);
		expect(afterErase.members.some((m) => m.name === 'ClubOptOut')).toBe(false);
	});
});
