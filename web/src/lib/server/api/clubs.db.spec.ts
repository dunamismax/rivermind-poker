// PostgreSQL persistence, club leaderboard SQL aggregation (excluding reloads & non-club hands),
// and player-deletion cascade/ownership-transfer tests for Home-Game Clubs (P14.3).
import { eq } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import {
	clubMembers,
	clubs,
	handPlayers,
	hands,
	players,
	pokerTables,
	tournamentResults
} from '../db/schema.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { DatabaseClubs } from './clubs.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('DatabaseClubs on PostgreSQL (P14.3)', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;

	beforeAll(() => {
		pool = createPool(database, { max: 2 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool.end();
	});

	beforeEach(async () => {
		await resetDatabase(database);
		await migrate(database);
	});

	it('persists clubs, roles, club-scoped leaderboards (cash + tournaments), and transfers/erases cleanly', async () => {
		await db.insert(players).values([
			{ id: 'p_owner', handle: 'OwnerOne', username: 'OwnerOne' },
			{ id: 'p_admin', handle: 'AdminTwo', username: 'AdminTwo' },
			{ id: 'p_member', handle: 'MemberThree', username: 'MemberThree' }
		]);
		const store = new DatabaseClubs(db);
		const t0 = 1_700_000_000;

		const created = await store.create('p_owner', 'Sunday Home Game', 'SHG', t0);
		expect(created.ok).toBe(true);
		if (!created.ok) return;
		const club = created.club;

		const joinedAdmin = await store.joinByCode('p_admin', club.inviteCode, t0 + 10);
		expect(joinedAdmin.ok).toBe(true);
		const joinedMember = await store.joinByCode('p_member', club.inviteCode, t0 + 20);
		expect(joinedMember.ok).toBe(true);
		expect((await store.setRole(club.id, 'p_owner', 'p_admin', 'admin')).ok).toBe(true);

		// Insert one club cash table, one public cash table, and one club practice table
		await db.insert(pokerTables).values([
			{
				id: 't_club',
				name: '[SHG] Cash',
				seatCount: 6,
				smallBlind: 50,
				bigBlind: 100,
				minBuyIn: 2000,
				maxBuyIn: 10000,
				practice: false,
				tournament: false,
				clubId: club.id
			},
			{
				id: 't_public',
				name: 'Public Cash',
				seatCount: 6,
				smallBlind: 50,
				bigBlind: 100,
				minBuyIn: 2000,
				maxBuyIn: 10000,
				practice: false,
				tournament: false,
				clubId: null
			}
		]);

		// Insert 2 hands: 1 at the club table (+500 for owner, -500 for admin) and 1 at the public table (+9999 for admin)
		const [hClub] = await db
			.insert(hands)
			.values({
				tableId: 't_club',
				handNo: 1,
				button: 0,
				startedAt: new Date((t0 + 60) * 1000),
				endedAt: new Date((t0 + 65) * 1000)
			})
			.returning({ id: hands.id });
		const [hPub] = await db
			.insert(hands)
			.values({
				tableId: 't_public',
				handNo: 1,
				button: 0,
				startedAt: new Date((t0 + 60) * 1000),
				endedAt: new Date((t0 + 65) * 1000)
			})
			.returning({ id: hands.id });

		await db.insert(handPlayers).values([
			{
				handId: hClub.id,
				seatNo: 0,
				playerId: 'p_owner',
				displayName: 'OwnerOne',
				botKind: null,
				net: 500,
				bigBlind: 100
			},
			{
				handId: hClub.id,
				seatNo: 1,
				playerId: 'p_admin',
				displayName: 'AdminTwo',
				botKind: null,
				net: -500,
				bigBlind: 100
			},
			{
				handId: hPub.id,
				seatNo: 0,
				playerId: 'p_admin',
				displayName: 'AdminTwo',
				botKind: null,
				net: 9999,
				bigBlind: 100
			}
		]);

		// Insert a club tournament finish + a non-club tournament finish
		await db.insert(tournamentResults).values([
			{
				tableId: 't_club_sng',
				playerId: 'p_member',
				place: 1,
				prize: 2000,
				entrants: 4,
				buyIn: 500,
				finishedAt: new Date((t0 + 120) * 1000),
				clubId: club.id
			},
			{
				tableId: 't_pub_sng',
				playerId: 'p_admin',
				place: 1,
				prize: 5000,
				entrants: 6,
				buyIn: 500,
				finishedAt: new Date((t0 + 120) * 1000),
				clubId: null
			}
		]);

		const board = await store.leaderboard(club.id, 'season');
		expect(board).not.toBeNull();
		const byId = new Map(board!.map((r) => [r.playerId, r]));
		// Public cash hand (+9999) and public SNG win MUST be excluded!
		expect(byId.get('p_owner')).toMatchObject({
			hands: 1,
			cashNet: 500,
			bbWon: 5,
			tournamentWins: 0
		});
		expect(byId.get('p_admin')).toMatchObject({
			hands: 1,
			cashNet: -500,
			bbWon: -5,
			tournamentWins: 0
		});
		expect(byId.get('p_member')).toMatchObject({
			hands: 0,
			cashNet: 0,
			tournamentsPlayed: 1,
			tournamentWins: 1,
			tournamentNet: 1500,
			tournamentPoints: 14
		});

		// Erasing the club owner transfers ownership to admin cleanly without deleting the club
		await store.erase('p_owner');
		const afterOwnerErase = await store.get(club.id);
		expect(afterOwnerErase?.ownerId).toBe('p_admin');
		expect(afterOwnerErase?.members.find((m) => m.playerId === 'p_admin')?.role).toBe('owner');
		expect(afterOwnerErase?.members).toHaveLength(2);

		// Erasing remaining members deletes the club cleanly
		await store.erase('p_admin');
		await store.erase('p_member');
		expect(await db.select().from(clubs)).toEqual([]);
		expect(await db.select().from(clubMembers)).toEqual([]);
		// Club table row survives with club_id set to NULL (ON DELETE SET NULL)
		const [tRow] = await db.select().from(pokerTables).where(eq(pokerTables.id, 't_club'));
		expect(tRow.clubId).toBeNull();
	});
});
