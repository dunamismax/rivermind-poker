// The network an address belongs to, for limits and tags kept per address
// (P6A.7): an IPv4 address whole, an IPv4-mapped IPv6 address as its IPv4
// address, and any other IPv6 address as its /64.
//
// A phone or a home on IPv6 holds a whole /64 and changes its address inside
// it at will (privacy addresses), so keyed by the whole address it could pass
// the limit on new guests, the same-address collusion signal and the
// addresses a voice suspension counts from one network. The media port's
// firewall counts IPv6 by /64 too (deploy/voice-firewall.nft).
//
// The table server and the voice service both import this file, so it follows
// the engine files' rule: relative imports and only erasable TypeScript.
import { isIPv4, isIPv6 } from 'node:net';

/** The key an address is limited and tagged under: `1.2.3.4`, or `2001:db8:0:1::/64`. */
export function networkOf(address: string): string {
	let host = address.trim();
	if (host.startsWith('[') && host.endsWith(']')) host = host.slice(1, -1);
	// A zone (`fe80::1%eth0`) names the interface, not the network.
	const zone = host.indexOf('%');
	if (zone !== -1) host = host.slice(0, zone);
	if (isIPv4(host)) return host;
	if (!isIPv6(host)) return address;
	const groups = expand(host.toLowerCase());
	if (groups === null) return address;
	if (groups.slice(0, 5).every((one) => one === 0) && groups[5] === 0xffff) {
		return [groups[6] >> 8, groups[6] & 0xff, groups[7] >> 8, groups[7] & 0xff].join('.');
	}
	return `${groups
		.slice(0, 4)
		.map((one) => one.toString(16))
		.join(':')}::/64`;
}

// The eight groups of a valid IPv6 address, a dotted IPv4 tail included.
function expand(host: string): number[] | null {
	let text = host;
	const dotted = /(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(text);
	if (dotted) {
		const [a, b, c, d] = dotted.slice(1).map(Number);
		text = `${text.slice(0, dotted.index)}${((a << 8) | b).toString(16)}:${((c << 8) | d).toString(16)}`;
	}
	const [head, tail] = text.includes('::') ? text.split('::') : [text, null];
	const left = head ? head.split(':') : [];
	const right = tail ? tail.split(':') : [];
	const missing = 8 - left.length - right.length;
	if (tail === null ? missing !== 0 : missing < 1) return null;
	const groups = [...left, ...Array<string>(tail === null ? 0 : missing).fill('0'), ...right];
	const numbers = groups.map((one) => parseInt(one, 16));
	return numbers.every((one) => Number.isInteger(one) && one >= 0 && one <= 0xffff)
		? numbers
		: null;
}
