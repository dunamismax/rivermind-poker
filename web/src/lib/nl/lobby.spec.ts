import { describe, expect, it } from 'vitest';
import type { TableSummary, TournamentInfo } from '../protocol-v2.ts';
import {
	buyInLabel,
	inviteLine,
	inviteShort,
	inviteShortWeb,
	tableDetail,
	WALLET_RELOAD_HINT
} from './lobby.ts';

const table = {
	name: 'Ann’s table',
	small_blind: 500,
	big_blind: 1000,
	min_buy_in: 4000,
	max_buy_in: 10000,
	people: 1
} as TableSummary;

describe('inviteShort', () => {
	it('says nothing while the wallet covers the smallest buy-in, or is unknown', () => {
		expect(inviteShort(table, null)).toBeNull();
		expect(inviteShort(table, 4000)).toBeNull();
		expect(inviteShort(table, 20_000)).toBeNull();
	});

	it('names the buy-in, the balance and the way back to chips when short', () => {
		expect(inviteShort(table, 3999)).toBe(
			'Its smallest buy-in is 4,000 play chips, and you have 3,999. Below 10,000, a visit ' +
				'tops you up once a day; practice needs no chips.'
		);
		expect(inviteShort(table, 0)).toContain('you have 0.');
	});

	it('mentions daily bonuses and reloads in web lobby hints and formats comma blinds', () => {
		expect(WALLET_RELOAD_HINT).toContain('daily bonuses');
		expect(inviteShortWeb(table, 3999)).toContain('Claim a free daily bonus or reload');
		expect(inviteShortWeb({ ...table, tournament: { buy_in: 0 } as TournamentInfo }, 0)).toBeNull();
		expect(
			inviteShortWeb({ ...table, tournament: { buy_in: 5000 } as TournamentInfo }, 1000)
		).toContain('Its buy-in is 5,000 play chips');
		const commas = (n: number) => n.toLocaleString('en-US');
		expect(buyInLabel(40, 100, commas)).toBe('4,000 (40 big blinds)');
		expect(tableDetail(table, commas)).toBe('Blinds 500/1,000 · buy-in 4,000 to 10,000');
		expect(inviteLine(table, commas)).toBe('Ann’s table: blinds 500/1,000, 1 person seated.');
	});
});
