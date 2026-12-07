// Play-money Home-Game Clubs types, validation and display helpers (P14.3).
// Strictly play money only (D-1), zero club text chat (Q-4), zero third-party tracking (Q-6).

import type { NewTableRequest, NewTournamentRequest, TableSummary } from '../protocol-v2.ts';

export const CLUB_ROLES = ['owner', 'admin', 'member'] as const;
export type ClubRole = (typeof CLUB_ROLES)[number];

export const CLUB_LEADERBOARD_PERIODS = ['season', 'all'] as const;
export type ClubLeaderboardPeriod = (typeof CLUB_LEADERBOARD_PERIODS)[number];

export const CLUB_NAME_MIN = 3;
export const CLUB_NAME_MAX = 32;
export const CLUB_TAG_MIN = 2;
export const CLUB_TAG_MAX = 5;
export const CLUB_MAX_MEMBERS = 50;

export const CLUBS_TITLE = 'Home-Game Clubs';
export const CLUBS_NOTE =
	'Invite-only play-money clubs for your regular poker group. Launch club cash tables and Sit & Go or multi-table tournaments in one hub and track season standings from hands played at your club. Play chips only, no club chat.';

export interface ClubSummary {
	id: string;
	name: string;
	tag: string;
	invite_code: string;
	role: ClubRole;
	member_count: number;
	active_games: number;
	season_started_at: number;
	created_at: number;
}

export interface ClubListResponse {
	clubs: ClubSummary[];
	unable: string | null;
}

export interface ClubMember {
	ref: string;
	name: string;
	role: ClubRole;
	joined_at: number;
	you: boolean;
}

export interface ClubDetail {
	id: string;
	name: string;
	tag: string;
	invite_code: string;
	role: ClubRole;
	member_count: number;
	season_started_at: number;
	created_at: number;
	members: ClubMember[];
	tables: TableSummary[];
	tournaments: TableSummary[];
}

export interface ClubLeaderboardEntry {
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
}

export interface ClubLeaderboardResponse {
	club_id: string;
	period: ClubLeaderboardPeriod;
	season_started_at: number;
	entries: ClubLeaderboardEntry[];
}

export interface NewTableWithClubRequest extends NewTableRequest {
	club_id?: string | null;
}

export interface NewTournamentWithClubRequest extends NewTournamentRequest {
	club_id?: string | null;
}

export function clubNameProblem(raw: string): string | null {
	const name = raw.trim().replace(/\s+/g, ' ');
	if (name.length < CLUB_NAME_MIN || name.length > CLUB_NAME_MAX) {
		return `A club name has ${CLUB_NAME_MIN} to ${CLUB_NAME_MAX} characters.`;
	}
	if (!/^[A-Za-z0-9][A-Za-z0-9 '&-]*[A-Za-z0-9]$/.test(name)) {
		return 'A club name uses letters, digits, spaces, hyphens, apostrophes or &.';
	}
	return null;
}

export function clubTagProblem(raw: string): string | null {
	const tag = raw.trim().toUpperCase();
	if (tag.length < CLUB_TAG_MIN || tag.length > CLUB_TAG_MAX) {
		return `A club tag has ${CLUB_TAG_MIN} to ${CLUB_TAG_MAX} characters.`;
	}
	if (!/^[A-Z0-9]+$/.test(tag)) {
		return 'A club tag uses only letters and digits.';
	}
	return null;
}

export function normalizeClubInviteCode(raw: string): string {
	return raw.trim().toUpperCase().replace(/\s+/g, '');
}

export function roleLabel(role: string): string {
	if (role === 'owner') return 'Owner';
	if (role === 'admin') return 'Admin';
	return 'Member';
}

export function roleBadgeClass(role: string): string {
	if (role === 'owner') return 'border-gold bg-amber-deep text-gold-light';
	if (role === 'admin') return 'border-blue-light bg-blue-deep text-blue-light';
	return 'border-slate bg-ink text-paper-shade';
}

export function canChangeRole(myRole: ClubRole, target: ClubMember): boolean {
	return myRole === 'owner' && !target.you && target.role !== 'owner';
}

export function canRemoveMember(myRole: ClubRole, target: ClubMember): boolean {
	if (target.you || target.role === 'owner') return false;
	if (myRole === 'owner') return true;
	return myRole === 'admin' && target.role === 'member';
}

export function formatClubNet(net: number): string {
	const abs = Math.abs(net).toLocaleString('en-US');
	if (net > 0) return `+${abs}`;
	if (net < 0) return `-${abs}`;
	return '0';
}

export function formatClubBb100(bbPer100: number | null): string {
	if (bbPer100 === null) return '—';
	return bbPer100 > 0 ? `+${bbPer100.toFixed(1)}` : bbPer100.toFixed(1);
}

export function seasonStartedLabel(epochSeconds: number): string {
	return new Date(epochSeconds * 1000).toLocaleDateString('en-US', {
		month: 'short',
		day: 'numeric',
		year: 'numeric'
	});
}
