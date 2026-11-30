import { describe, expect, it } from 'vitest';
import type { TableSummary } from '../protocol-v2.ts';
import { inviteShort } from './lobby.ts';

const table = { min_buy_in: 4000 } as TableSummary;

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
});
