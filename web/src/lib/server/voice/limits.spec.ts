// The voice service's limits per address (P4C.8): keyed by network (P6A.7).
import { describe, expect, it } from 'vitest';
import { ADDRESS_SOCKETS, Buckets, addressKey, addressOf } from './limits.ts';

describe('the key of an address', () => {
	it('is one for every address of an IPv6 /64, and another for the next /64', () => {
		expect(addressKey('2001:db8:0:1::1')).toBe(addressKey('2001:db8:0:1:8a3c:1f2e:44d0:9b17'));
		expect(addressKey('2001:db8:0:1::1')).not.toBe(addressKey('2001:db8:0:2::1'));
		expect(addressKey('::ffff:203.0.113.9')).toBe(addressKey('203.0.113.9'));
		expect(addressKey('203.0.113.9')).not.toBe(addressKey('203.0.113.10'));
		// The address itself is in no key.
		expect(addressKey('203.0.113.9')).not.toContain('203');
	});

	it('limits the sockets of one /64 together', () => {
		const sockets = new Buckets(ADDRESS_SOCKETS.perSecond, 2, () => 0);
		const from = (peer: string) => sockets.allow(addressKey(addressOf('127.0.0.1', peer)!));
		expect(from('2001:db8:0:1::1')).toBe(true);
		expect(from('2001:db8:0:1::2')).toBe(true);
		expect(from('2001:db8:0:1::3')).toBe(false);
		expect(from('2001:db8:0:2::1')).toBe(true);
	});
});
