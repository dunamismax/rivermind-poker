// The network an address belongs to (P6A.7): one key for limits and tags.
import { describe, expect, it } from 'vitest';
import { networkOf } from './network.ts';

describe('the network of an address', () => {
	it('is an IPv4 address whole, a mapped one as IPv4', () => {
		expect(networkOf('203.0.113.9')).toBe('203.0.113.9');
		expect(networkOf('::ffff:203.0.113.9')).toBe('203.0.113.9');
		expect(networkOf('::FFFF:203.0.113.9')).toBe('203.0.113.9');
		expect(networkOf('::ffff:cb00:7109')).toBe('203.0.113.9');
		expect(networkOf('0:0:0:0:0:ffff:cb00:7109')).toBe('203.0.113.9');
	});

	it('is an IPv6 address’s /64, however it is written', () => {
		const net = '2001:db8:0:1::/64';
		for (const one of [
			'2001:db8:0:1::1',
			'2001:db8:0:1:1c2d:3e4f:5a6b:7c8d',
			'2001:0DB8:0000:0001:0000:0000:0000:0001',
			'[2001:db8:0:1::abcd]',
			'2001:db8:0:1::ffff:1.2.3.4',
			'2001:db8:0:1::5%en0'
		]) {
			expect(networkOf(one), one).toBe(net);
		}
		expect(networkOf('2001:db8::1')).toBe('2001:db8:0:0::/64');
		expect(networkOf('::1')).toBe('0:0:0:0::/64');
		expect(networkOf('fe80::1%eth0')).toBe('fe80:0:0:0::/64');
		// Another /64 is another network.
		expect(networkOf('2001:db8:0:2::1')).not.toBe(net);
		expect(networkOf('2001:db8:1:1::1')).not.toBe(net);
	});

	it('leaves what is not an address as it is', () => {
		for (const one of ['unknown', 'testclient', '', '2001:db8::1::2', '1.2.3.4.5']) {
			expect(networkOf(one)).toBe(one);
		}
	});
});
