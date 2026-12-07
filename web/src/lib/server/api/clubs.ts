/**
 * Play-money Home-Game Clubs and recurring club leaderboards (P14.3).
 *
 * Strictly preserves:
 * - D-1: Play money only, forever — club standings track play-chip net & points only.
 * - Q-4: Zero club text chat — no club messages, chat feeds or free-text posts.
 * - Q-6: Zero third-party tracking.
 * - Full cascade & ownership-transfer cleanup in `Site.erase` on player deletion.
 */
import { randomBytes } from 'node:crypto';
import { and, asc, eq, gte, isNotNull, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import {
	CLUB_ROLES,
	clubMembers,
	clubs,
	handPlayers,
	hands,
	pokerTables,
	tournamentResults,
	type ClubRole
} from '../db/schema.ts';
import type { MemoryHands } from './hands.ts';
import { handleAllowed } from './safety.ts';
import { epochOf } from './time.ts';
import type { MemoryTournaments } from './tournaments.ts';

export { CLUB_ROLES, type ClubRole };

export const CLUB_NAME_MIN = 3;
export const CLUB_NAME_MAX = 32;
export const CLUB_TAG_MIN = 2;
export const CLUB_TAG_MAX = 5;
export const CLUB_MAX_MEMBERS = 50;
export const MAX_CLUBS_PER_PLAYER = 10;

export const CLUB_LEADERBOARD_PERIODS = ['season', 'all'] as const;
export type ClubLeaderboardPeriod = (typeof CLUB_LEADERBOARD_PERIODS)[number];

/** Why a player cannot create or join a club yet (same account+username gate as Friends). */
export const CLUB_UNABLE = {
	guest: 'Sign in to create or join clubs: guests cannot.',
	username: 'Choose a username on your profile to create or join clubs.'
};

const INVITE_ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';

function newClubId(): string {
	return `club_${randomBytes(9).toString('base64url')}`;
}

function newInviteCode(): string {
	const bytes = randomBytes(10);
	let out = '';
	for (let i = 0; i < 10; i++) out += INVITE_ALPHABET[bytes[i] % INVITE_ALPHABET.length];
	return out;
}

/** Validate a Home-Game Club name (3..32 chars, clean characters, profanity-filtered). */
export function clubNameProblem(raw: string): string | null {
	const name = raw.trim().replace(/\s+/g, ' ');
	if (name.length < CLUB_NAME_MIN || name.length > CLUB_NAME_MAX) {
		return `A club name has ${CLUB_NAME_MIN} to ${CLUB_NAME_MAX} characters.`;
	}
	if (!/^[A-Za-z0-9][A-Za-z0-9 '&-]*[A-Za-z0-9]$/.test(name)) {
		return 'A club name uses letters, digits, spaces, hyphens, apostrophes or &.';
	}
	if (!handleAllowed(name)) {
		return 'That club name is not allowed. Try another.';
	}
	return null;
}

/** Normalize a club name before persisting. */
export function normalizeClubName(raw: string): string {
	return raw.trim().replace(/\s+/g, ' ');
}

/** Validate a 2..5 character club tag (alphanumeric, profanity-filtered). */
export function clubTagProblem(raw: string): string | null {
	const tag = raw.trim().toUpperCase();
	if (tag.length < CLUB_TAG_MIN || tag.length > CLUB_TAG_MAX) {
		return `A club tag has ${CLUB_TAG_MIN} to ${CLUB_TAG_MAX} characters.`;
	}
	if (!/^[A-Z0-9]+$/.test(tag)) {
		return 'A club tag uses only letters and digits.';
	}
	if (!handleAllowed(tag)) {
		return 'That club tag is not allowed. Try another.';
	}
	return null;
}

export function normalizeClubTag(raw: string): string {
	return raw.trim().toUpperCase();
}

export function isClubRole(value: unknown): value is ClubRole {
	return typeof value === 'string' && (CLUB_ROLES as readonly string[]).includes(value);
}

/** Deterministic play-money tournament points for club standings. */
export function clubTournamentPoints(place: number, entrants: number, prize: number): number {
	if (place === 1) return 10 + Math.max(2, entrants);
	if (place === 2) return 6 + Math.ceil(Math.max(2, entrants) / 2);
	if (place === 3) return 4;
	if (prize > 0) return 2;
	return 1;
}

export interface ClubMemberRecord {
	playerId: string;
	role: ClubRole;
	joinedAt: number;
}

export interface ClubRecord {
	id: string;
	name: string;
	tag: string;
	inviteCode: string;
	ownerId: string;
	seasonStartedAt: number;
	createdAt: number;
	memberCount: number;
	role: ClubRole;
}

export interface ClubWithMembers {
	id: string;
	name: string;
	tag: string;
	inviteCode: string;
	ownerId: string;
	seasonStartedAt: number;
	createdAt: number;
	members: ClubMemberRecord[];
}

export interface ClubLeaderboardRow {
	playerId: string;
	role: ClubRole;
	hands: number;
	cashNet: number;
	bbWon: number;
	tournamentsPlayed: number;
	tournamentWins: number;
	tournamentCashes: number;
	tournamentNet: number;
	tournamentPoints: number;
}

export type JoinClubResult =
	| { ok: true; club: ClubWithMembers; joined: boolean }
	| { ok: false; reason: 'not_found' | 'club_full' | 'player_full' };

export type RoleChangeResult =
	{ ok: true } | { ok: false; reason: 'not_found' | 'forbidden' | 'not_member' | 'self' };

export type RemoveMemberResult =
	{ ok: true } | { ok: false; reason: 'not_found' | 'forbidden' | 'not_member' | 'self' };

export interface ClubStore {
	listForPlayer(playerId: string): Promise<ClubRecord[]>;
	get(clubId: string): Promise<ClubWithMembers | null>;
	memberRole(clubId: string, playerId: string): Promise<ClubRole | null>;
	isMember(clubId: string, playerId: string): Promise<boolean>;
	create(
		ownerId: string,
		name: string,
		tag: string,
		now: number
	): Promise<{ ok: true; club: ClubWithMembers } | { ok: false; reason: 'player_full' }>;
	joinByCode(playerId: string, inviteCode: string, now: number): Promise<JoinClubResult>;
	leave(
		clubId: string,
		playerId: string
	): Promise<
		{ ok: true; deleted: boolean; newOwnerId: string | null } | { ok: false; reason: 'not_member' }
	>;
	setRole(
		clubId: string,
		actorId: string,
		targetId: string,
		role: ClubRole
	): Promise<RoleChangeResult>;
	removeMember(clubId: string, actorId: string, targetId: string): Promise<RemoveMemberResult>;
	leaderboard(
		clubId: string,
		period: ClubLeaderboardPeriod,
		sources?: { memoryHands?: MemoryHands | null; memoryTournaments?: MemoryTournaments | null }
	): Promise<ClubLeaderboardRow[] | null>;
	erase(playerId: string): Promise<void>;
}

function pickSuccessor(
	members: readonly ClubMemberRecord[],
	leavingId: string
): ClubMemberRecord | null {
	const rest = members.filter((m) => m.playerId !== leavingId);
	if (!rest.length) return null;
	rest.sort((a, b) => {
		const rank = (r: ClubRole) => (r === 'admin' ? 0 : 1);
		return (
			rank(a.role) - rank(b.role) || a.joinedAt - b.joinedAt || (a.playerId < b.playerId ? -1 : 1)
		);
	});
	return rest[0];
}

function sortLeaderboard(rows: ClubLeaderboardRow[]): ClubLeaderboardRow[] {
	return rows.sort(
		(a, b) =>
			b.cashNet + b.tournamentNet - (a.cashNet + a.tournamentNet) ||
			b.tournamentPoints - a.tournamentPoints ||
			b.hands - a.hands ||
			(a.playerId < b.playerId ? -1 : a.playerId > b.playerId ? 1 : 0)
	);
}

/** In-memory clubs for a server without a database. */
export class MemoryClubs implements ClubStore {
	private readonly clubs = new Map<string, ClubWithMembers>();

	private memberCountFor(playerId: string): number {
		let count = 0;
		for (const club of this.clubs.values()) {
			if (club.members.some((m) => m.playerId === playerId)) count += 1;
		}
		return count;
	}

	async listForPlayer(playerId: string): Promise<ClubRecord[]> {
		const out: ClubRecord[] = [];
		for (const club of this.clubs.values()) {
			const mine = club.members.find((m) => m.playerId === playerId);
			if (!mine) continue;
			out.push({
				id: club.id,
				name: club.name,
				tag: club.tag,
				inviteCode: club.inviteCode,
				ownerId: club.ownerId,
				seasonStartedAt: club.seasonStartedAt,
				createdAt: club.createdAt,
				memberCount: club.members.length,
				role: mine.role
			});
		}
		return out.sort((a, b) => b.createdAt - a.createdAt || (a.id < b.id ? -1 : 1));
	}

	async get(clubId: string): Promise<ClubWithMembers | null> {
		const found = this.clubs.get(clubId);
		return found ? { ...found, members: found.members.map((m) => ({ ...m })) } : null;
	}

	async memberRole(clubId: string, playerId: string): Promise<ClubRole | null> {
		return this.clubs.get(clubId)?.members.find((m) => m.playerId === playerId)?.role ?? null;
	}

	async isMember(clubId: string, playerId: string): Promise<boolean> {
		return (await this.memberRole(clubId, playerId)) !== null;
	}

	async create(
		ownerId: string,
		name: string,
		tag: string,
		now: number
	): Promise<{ ok: true; club: ClubWithMembers } | { ok: false; reason: 'player_full' }> {
		if (this.memberCountFor(ownerId) >= MAX_CLUBS_PER_PLAYER) {
			return { ok: false, reason: 'player_full' };
		}
		let inviteCode = newInviteCode();
		while ([...this.clubs.values()].some((c) => c.inviteCode === inviteCode)) {
			inviteCode = newInviteCode();
		}
		const club: ClubWithMembers = {
			id: newClubId(),
			name,
			tag,
			inviteCode,
			ownerId,
			seasonStartedAt: now,
			createdAt: now,
			members: [{ playerId: ownerId, role: 'owner', joinedAt: now }]
		};
		this.clubs.set(club.id, club);
		return { ok: true, club: (await this.get(club.id))! };
	}

	async joinByCode(playerId: string, inviteCode: string, now: number): Promise<JoinClubResult> {
		const code = inviteCode.trim().toUpperCase();
		const club = [...this.clubs.values()].find((c) => c.inviteCode === code);
		if (!club) return { ok: false, reason: 'not_found' };
		if (club.members.some((m) => m.playerId === playerId)) {
			return { ok: true, club: (await this.get(club.id))!, joined: false };
		}
		if (club.members.length >= CLUB_MAX_MEMBERS) return { ok: false, reason: 'club_full' };
		if (this.memberCountFor(playerId) >= MAX_CLUBS_PER_PLAYER) {
			return { ok: false, reason: 'player_full' };
		}
		club.members.push({ playerId, role: 'member', joinedAt: now });
		return { ok: true, club: (await this.get(club.id))!, joined: true };
	}

	async leave(
		clubId: string,
		playerId: string
	): Promise<
		{ ok: true; deleted: boolean; newOwnerId: string | null } | { ok: false; reason: 'not_member' }
	> {
		const club = this.clubs.get(clubId);
		if (!club) return { ok: false, reason: 'not_member' };
		const idx = club.members.findIndex((m) => m.playerId === playerId);
		if (idx < 0) return { ok: false, reason: 'not_member' };
		const wasOwner = club.ownerId === playerId;
		club.members.splice(idx, 1);
		if (!club.members.length) {
			this.clubs.delete(clubId);
			return { ok: true, deleted: true, newOwnerId: null };
		}
		let newOwnerId: string | null = null;
		if (wasOwner) {
			const next = pickSuccessor(club.members, playerId)!;
			next.role = 'owner';
			club.ownerId = next.playerId;
			newOwnerId = next.playerId;
		}
		return { ok: true, deleted: false, newOwnerId };
	}

	async setRole(
		clubId: string,
		actorId: string,
		targetId: string,
		role: ClubRole
	): Promise<RoleChangeResult> {
		const club = this.clubs.get(clubId);
		if (!club) return { ok: false, reason: 'not_found' };
		if (club.ownerId !== actorId) return { ok: false, reason: 'forbidden' };
		if (actorId === targetId) return { ok: false, reason: 'self' };
		const target = club.members.find((m) => m.playerId === targetId);
		if (!target) return { ok: false, reason: 'not_member' };
		if (role === 'owner') {
			const actor = club.members.find((m) => m.playerId === actorId)!;
			actor.role = 'admin';
			target.role = 'owner';
			club.ownerId = targetId;
		} else {
			target.role = role;
		}
		return { ok: true };
	}

	async removeMember(
		clubId: string,
		actorId: string,
		targetId: string
	): Promise<RemoveMemberResult> {
		const club = this.clubs.get(clubId);
		if (!club) return { ok: false, reason: 'not_found' };
		if (actorId === targetId) return { ok: false, reason: 'self' };
		const actor = club.members.find((m) => m.playerId === actorId);
		const targetIdx = club.members.findIndex((m) => m.playerId === targetId);
		if (!actor || (actor.role !== 'owner' && actor.role !== 'admin')) {
			return { ok: false, reason: 'forbidden' };
		}
		if (targetIdx < 0) return { ok: false, reason: 'not_member' };
		const target = club.members[targetIdx];
		if (target.role === 'owner' || (actor.role === 'admin' && target.role === 'admin')) {
			return { ok: false, reason: 'forbidden' };
		}
		club.members.splice(targetIdx, 1);
		return { ok: true };
	}

	async leaderboard(
		clubId: string,
		period: ClubLeaderboardPeriod,
		sources?: { memoryHands?: MemoryHands | null; memoryTournaments?: MemoryTournaments | null }
	): Promise<ClubLeaderboardRow[] | null> {
		const club = this.clubs.get(clubId);
		if (!club) return null;
		const since = period === 'season' ? club.seasonStartedAt : null;
		const rows = new Map<string, ClubLeaderboardRow>();
		for (const member of club.members) {
			rows.set(member.playerId, {
				playerId: member.playerId,
				role: member.role,
				hands: 0,
				cashNet: 0,
				bbWon: 0,
				tournamentsPlayed: 0,
				tournamentWins: 0,
				tournamentCashes: 0,
				tournamentNet: 0,
				tournamentPoints: 0
			});
		}

		// Cash hands played strictly at this club's non-practice, non-tournament tables.
		const handArchive = sources?.memoryHands;
		if (handArchive) {
			for (const hand of handArchive.all()) {
				if (hand.clubId !== clubId || hand.practice || hand.tournament) continue;
				if (since !== null && hand.at < since) continue;
				const bb =
					typeof (hand.record.config as Record<string, unknown> | undefined)?.big_blind === 'number'
						? Number((hand.record.config as Record<string, unknown>).big_blind)
						: 100;
				for (const seat of hand.seats) {
					if (seat.playerId === null) continue;
					const row = rows.get(seat.playerId);
					if (!row) continue;
					const seatBb = seat.stats?.bigBlind ?? bb;
					row.hands += 1;
					row.cashNet += seat.net;
					row.bbWon += seat.net / Math.max(1, seatBb);
				}
			}
		}

		// Club SNG and MTT finishes.
		const tourneyArchive = sources?.memoryTournaments;
		if (tourneyArchive) {
			for (const r of tourneyArchive.rows) {
				if (r.clubId !== clubId) continue;
				if (since !== null && r.finishedAt < since) continue;
				const row = rows.get(r.playerId);
				if (!row) continue;
				row.tournamentsPlayed += 1;
				if (r.place === 1) row.tournamentWins += 1;
				if (r.prize > 0) row.tournamentCashes += 1;
				row.tournamentNet += r.prize - r.buyIn;
				row.tournamentPoints += clubTournamentPoints(r.place, r.entrants, r.prize);
			}
		}

		return sortLeaderboard([...rows.values()]);
	}

	async erase(playerId: string): Promise<void> {
		for (const clubId of [...this.clubs.keys()]) {
			await this.leave(clubId, playerId);
		}
	}
}

/** Play-money Home-Game Clubs persisted in PostgreSQL (`clubs`, `club_members`). */
export class DatabaseClubs implements ClubStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async listForPlayer(playerId: string): Promise<ClubRecord[]> {
		const rows = await this.db
			.select({
				id: clubs.id,
				name: clubs.name,
				tag: clubs.tag,
				inviteCode: clubs.inviteCode,
				ownerId: clubs.ownerId,
				seasonStartedAt: epochOf(clubs.seasonStartedAt),
				createdAt: epochOf(clubs.createdAt),
				role: clubMembers.role,
				memberCount: sql<number>`(SELECT count(*)::int FROM club_members cm2 WHERE cm2.club_id = ${clubs.id})`
			})
			.from(clubMembers)
			.innerJoin(clubs, eq(clubs.id, clubMembers.clubId))
			.where(eq(clubMembers.playerId, playerId))
			.orderBy(sql`${clubs.createdAt} DESC`, asc(clubs.id));

		return rows.map((r) => ({
			id: r.id,
			name: r.name,
			tag: r.tag,
			inviteCode: r.inviteCode,
			ownerId: r.ownerId,
			seasonStartedAt: r.seasonStartedAt ?? 0,
			createdAt: r.createdAt ?? 0,
			memberCount: Number(r.memberCount),
			role: r.role
		}));
	}

	async get(clubId: string): Promise<ClubWithMembers | null> {
		const [club] = await this.db
			.select({
				id: clubs.id,
				name: clubs.name,
				tag: clubs.tag,
				inviteCode: clubs.inviteCode,
				ownerId: clubs.ownerId,
				seasonStartedAt: epochOf(clubs.seasonStartedAt),
				createdAt: epochOf(clubs.createdAt)
			})
			.from(clubs)
			.where(eq(clubs.id, clubId));
		if (!club) return null;
		const members = await this.db
			.select({
				playerId: clubMembers.playerId,
				role: clubMembers.role,
				joinedAt: epochOf(clubMembers.joinedAt)
			})
			.from(clubMembers)
			.where(eq(clubMembers.clubId, clubId))
			.orderBy(asc(clubMembers.joinedAt), asc(clubMembers.playerId));
		return {
			id: club.id,
			name: club.name,
			tag: club.tag,
			inviteCode: club.inviteCode,
			ownerId: club.ownerId,
			seasonStartedAt: club.seasonStartedAt ?? 0,
			createdAt: club.createdAt ?? 0,
			members: members.map((m) => ({
				playerId: m.playerId,
				role: m.role,
				joinedAt: m.joinedAt ?? 0
			}))
		};
	}

	async memberRole(clubId: string, playerId: string): Promise<ClubRole | null> {
		const [row] = await this.db
			.select({ role: clubMembers.role })
			.from(clubMembers)
			.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, playerId)));
		return row?.role ?? null;
	}

	async isMember(clubId: string, playerId: string): Promise<boolean> {
		return (await this.memberRole(clubId, playerId)) !== null;
	}

	async create(
		ownerId: string,
		name: string,
		tag: string,
		now: number
	): Promise<{ ok: true; club: ClubWithMembers } | { ok: false; reason: 'player_full' }> {
		const existing = await this.db.execute<{ n: number }>(
			sql`SELECT count(*)::int AS n FROM club_members WHERE player_id = ${ownerId}`
		);
		if ((existing.rows[0]?.n ?? 0) >= MAX_CLUBS_PER_PLAYER) {
			return { ok: false, reason: 'player_full' };
		}
		const id = newClubId();
		const inviteCode = newInviteCode();
		const stamp = new Date(now * 1000);
		await this.db.transaction(async (tx) => {
			await tx.insert(clubs).values({
				id,
				name,
				tag,
				inviteCode,
				ownerId,
				seasonStartedAt: stamp,
				createdAt: stamp,
				updatedAt: stamp
			});
			await tx.insert(clubMembers).values({
				clubId: id,
				playerId: ownerId,
				role: 'owner',
				joinedAt: stamp
			});
		});
		return { ok: true, club: (await this.get(id))! };
	}

	async joinByCode(playerId: string, inviteCode: string, now: number): Promise<JoinClubResult> {
		const code = inviteCode.trim().toUpperCase();
		const [clubRow] = await this.db
			.select({ id: clubs.id })
			.from(clubs)
			.where(eq(clubs.inviteCode, code));
		if (!clubRow) return { ok: false, reason: 'not_found' };
		const already = await this.memberRole(clubRow.id, playerId);
		if (already !== null) {
			return { ok: true, club: (await this.get(clubRow.id))!, joined: false };
		}
		const clubCount = await this.db.execute<{ n: number }>(
			sql`SELECT count(*)::int AS n FROM club_members WHERE club_id = ${clubRow.id}`
		);
		if ((clubCount.rows[0]?.n ?? 0) >= CLUB_MAX_MEMBERS) {
			return { ok: false, reason: 'club_full' };
		}
		const playerCount = await this.db.execute<{ n: number }>(
			sql`SELECT count(*)::int AS n FROM club_members WHERE player_id = ${playerId}`
		);
		if ((playerCount.rows[0]?.n ?? 0) >= MAX_CLUBS_PER_PLAYER) {
			return { ok: false, reason: 'player_full' };
		}
		await this.db
			.insert(clubMembers)
			.values({
				clubId: clubRow.id,
				playerId,
				role: 'member',
				joinedAt: new Date(now * 1000)
			})
			.onConflictDoNothing();
		return { ok: true, club: (await this.get(clubRow.id))!, joined: true };
	}

	async leave(
		clubId: string,
		playerId: string
	): Promise<
		{ ok: true; deleted: boolean; newOwnerId: string | null } | { ok: false; reason: 'not_member' }
	> {
		const club = await this.get(clubId);
		if (!club || !club.members.some((m) => m.playerId === playerId)) {
			return { ok: false, reason: 'not_member' };
		}
		const wasOwner = club.ownerId === playerId;
		const successor = pickSuccessor(club.members, playerId);
		if (!successor) {
			await this.db.delete(clubs).where(eq(clubs.id, clubId));
			return { ok: true, deleted: true, newOwnerId: null };
		}
		await this.db.transaction(async (tx) => {
			await tx
				.delete(clubMembers)
				.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, playerId)));
			if (wasOwner) {
				await tx
					.update(clubMembers)
					.set({ role: 'owner' })
					.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, successor.playerId)));
				await tx
					.update(clubs)
					.set({ ownerId: successor.playerId, updatedAt: sql`now()` })
					.where(eq(clubs.id, clubId));
			}
		});
		return { ok: true, deleted: false, newOwnerId: wasOwner ? successor.playerId : null };
	}

	async setRole(
		clubId: string,
		actorId: string,
		targetId: string,
		role: ClubRole
	): Promise<RoleChangeResult> {
		const club = await this.get(clubId);
		if (!club) return { ok: false, reason: 'not_found' };
		if (club.ownerId !== actorId) return { ok: false, reason: 'forbidden' };
		if (actorId === targetId) return { ok: false, reason: 'self' };
		if (!club.members.some((m) => m.playerId === targetId)) {
			return { ok: false, reason: 'not_member' };
		}
		await this.db.transaction(async (tx) => {
			if (role === 'owner') {
				await tx
					.update(clubMembers)
					.set({ role: 'admin' })
					.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, actorId)));
				await tx
					.update(clubMembers)
					.set({ role: 'owner' })
					.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, targetId)));
				await tx
					.update(clubs)
					.set({ ownerId: targetId, updatedAt: sql`now()` })
					.where(eq(clubs.id, clubId));
			} else {
				await tx
					.update(clubMembers)
					.set({ role })
					.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, targetId)));
			}
		});
		return { ok: true };
	}

	async removeMember(
		clubId: string,
		actorId: string,
		targetId: string
	): Promise<RemoveMemberResult> {
		const club = await this.get(clubId);
		if (!club) return { ok: false, reason: 'not_found' };
		if (actorId === targetId) return { ok: false, reason: 'self' };
		const actor = club.members.find((m) => m.playerId === actorId);
		const target = club.members.find((m) => m.playerId === targetId);
		if (!actor || (actor.role !== 'owner' && actor.role !== 'admin')) {
			return { ok: false, reason: 'forbidden' };
		}
		if (!target) return { ok: false, reason: 'not_member' };
		if (target.role === 'owner' || (actor.role === 'admin' && target.role === 'admin')) {
			return { ok: false, reason: 'forbidden' };
		}
		await this.db
			.delete(clubMembers)
			.where(and(eq(clubMembers.clubId, clubId), eq(clubMembers.playerId, targetId)));
		return { ok: true };
	}

	async leaderboard(
		clubId: string,
		period: ClubLeaderboardPeriod
	): Promise<ClubLeaderboardRow[] | null> {
		const club = await this.get(clubId);
		if (!club) return null;
		const since = period === 'season' ? club.seasonStartedAt : null;

		const rows = new Map<string, ClubLeaderboardRow>();
		for (const member of club.members) {
			rows.set(member.playerId, {
				playerId: member.playerId,
				role: member.role,
				hands: 0,
				cashNet: 0,
				bbWon: 0,
				tournamentsPlayed: 0,
				tournamentWins: 0,
				tournamentCashes: 0,
				tournamentNet: 0,
				tournamentPoints: 0
			});
		}

		// Cash hands at this club's non-practice, non-tournament tables (`net` only, reloads excluded).
		const cashConditions = [
			eq(pokerTables.clubId, clubId),
			eq(pokerTables.practice, false),
			eq(pokerTables.tournament, false),
			isNotNull(handPlayers.playerId),
			isNotNull(hands.endedAt)
		];
		if (since !== null) {
			cashConditions.push(gte(hands.endedAt, sql`to_timestamp(${since})`));
		}
		const cashRows = await this.db
			.select({
				playerId: handPlayers.playerId,
				hands: sql<number>`count(*)::int`,
				cashNet: sql<string>`coalesce(sum(${handPlayers.net}), 0)::bigint`,
				bbWon: sql<number>`coalesce(sum(${handPlayers.net}::double precision / greatest(coalesce(${handPlayers.bigBlind}, ${pokerTables.bigBlind}), 1)), 0)::double precision`
			})
			.from(handPlayers)
			.innerJoin(hands, eq(hands.id, handPlayers.handId))
			.innerJoin(pokerTables, eq(pokerTables.id, hands.tableId))
			.where(and(...cashConditions))
			.groupBy(handPlayers.playerId);

		for (const r of cashRows) {
			if (!r.playerId) continue;
			const entry = rows.get(r.playerId);
			if (!entry) continue;
			entry.hands = Number(r.hands);
			entry.cashNet = Number(r.cashNet);
			entry.bbWon = Number(r.bbWon);
		}

		// Club SNG and MTT finishes from `tournament_results`.
		const tourneyConditions = [eq(tournamentResults.clubId, clubId)];
		if (since !== null) {
			tourneyConditions.push(gte(tournamentResults.finishedAt, sql`to_timestamp(${since})`));
		}
		const tourneyRows = await this.db
			.select({
				playerId: tournamentResults.playerId,
				place: tournamentResults.place,
				entrants: tournamentResults.entrants,
				buyIn: tournamentResults.buyIn,
				prize: tournamentResults.prize
			})
			.from(tournamentResults)
			.where(and(...tourneyConditions));

		for (const r of tourneyRows) {
			const entry = rows.get(r.playerId);
			if (!entry) continue;
			entry.tournamentsPlayed += 1;
			if (r.place === 1) entry.tournamentWins += 1;
			if (Number(r.prize) > 0) entry.tournamentCashes += 1;
			entry.tournamentNet += Number(r.prize) - Number(r.buyIn);
			entry.tournamentPoints += clubTournamentPoints(r.place, r.entrants, Number(r.prize));
		}

		return sortLeaderboard([...rows.values()]);
	}

	async erase(playerId: string): Promise<void> {
		const mine = await this.listForPlayer(playerId);
		for (const club of mine) {
			await this.leave(club.id, playerId);
		}
	}
}
