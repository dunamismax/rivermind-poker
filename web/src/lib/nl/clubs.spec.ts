import { describe, expect, it } from 'vitest';
import {
	canChangeRole,
	canRemoveMember,
	clubNameProblem,
	clubTagProblem,
	formatClubBb100,
	formatClubNet,
	normalizeClubInviteCode,
	roleBadgeClass,
	roleLabel,
	seasonStartedLabel,
	type ClubMember
} from './clubs.ts';

describe('Home-Game Clubs client helpers (P14.3)', () => {
	it('validates club names, tags and invite codes', () => {
		expect(clubNameProblem('Friday Night Felt')).toBeNull();
		expect(clubNameProblem('AB')).toContain('3 to 32');
		expect(clubNameProblem('Bad!Name')).toContain('letters');

		expect(clubTagProblem('fnf')).toBeNull();
		expect(clubTagProblem('X')).toContain('2 to 5');
		expect(clubTagProblem('A-B')).toContain('only letters');

		expect(normalizeClubInviteCode(' abcd 2345 ')).toBe('ABCD2345');
	});

	it('enforces owner/admin/member permission rules', () => {
		const owner: ClubMember = { ref: 'o', name: 'Owner', role: 'owner', joined_at: 1, you: false };
		const admin: ClubMember = { ref: 'a', name: 'Admin', role: 'admin', joined_at: 2, you: false };
		const member: ClubMember = {
			ref: 'm',
			name: 'Member',
			role: 'member',
			joined_at: 3,
			you: false
		};
		const self: ClubMember = { ref: 'me', name: 'Me', role: 'owner', joined_at: 1, you: true };

		expect(canChangeRole('owner', admin)).toBe(true);
		expect(canChangeRole('owner', member)).toBe(true);
		expect(canChangeRole('owner', owner)).toBe(false);
		expect(canChangeRole('owner', self)).toBe(false);
		expect(canChangeRole('admin', member)).toBe(false);

		expect(canRemoveMember('owner', admin)).toBe(true);
		expect(canRemoveMember('owner', member)).toBe(true);
		expect(canRemoveMember('owner', self)).toBe(false);
		expect(canRemoveMember('admin', member)).toBe(true);
		expect(canRemoveMember('admin', admin)).toBe(false);
		expect(canRemoveMember('admin', owner)).toBe(false);
		expect(canRemoveMember('member', member)).toBe(false);
	});

	it('formats standings figures and role badges with WCAG AA classes', () => {
		expect(formatClubNet(1500)).toBe('+1,500');
		expect(formatClubNet(-420)).toBe('-420');
		expect(formatClubNet(0)).toBe('0');
		expect(formatClubBb100(12.34)).toBe('+12.3');
		expect(formatClubBb100(-5.67)).toBe('-5.7');
		expect(formatClubBb100(null)).toBe('—');
		expect(roleLabel('owner')).toBe('Owner');
		expect(roleLabel('admin')).toBe('Admin');
		expect(roleLabel('member')).toBe('Member');
		expect(roleBadgeClass('owner')).toContain('bg-amber-deep');
		expect(roleBadgeClass('admin')).toContain('bg-blue-deep');
		expect(seasonStartedLabel(1704067200)).toMatch(/2024|2023/);
	});
});
