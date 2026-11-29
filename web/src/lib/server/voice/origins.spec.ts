import { describe, expect, it } from 'vitest';
import { originOf, originsOf } from './origins.ts';

describe('the origins voice signalling admits', () => {
	it('writes a web origin as a handshake sends it', () => {
		expect(originOf('https://rivermindpoker.com')).toBe('https://rivermindpoker.com');
		expect(originOf('https://rivermindpoker.com/')).toBe('https://rivermindpoker.com');
		expect(originOf('http://127.0.0.1:4391')).toBe('http://127.0.0.1:4391');
		expect(originOf('HTTPS://RiverMindPoker.com:443')).toBe('https://rivermindpoker.com');
	});

	it("keeps the app's own scheme as WebKit sends it, never as null", () => {
		expect(new URL('rivermind-voice://app').origin).toBe('null');
		expect(originOf('rivermind-voice://app')).toBe('rivermind-voice://app');
		expect(originOf('rivermind-voice://app/')).toBe('rivermind-voice://app');
		expect([...originsOf(['https://rivermindpoker.com', 'rivermind-voice://app'])]).toEqual([
			'https://rivermindpoker.com',
			'rivermind-voice://app'
		]);
	});

	it('refuses what is not an origin', () => {
		expect(() => originOf('https://rivermindpoker.com/voice')).toThrow();
		expect(() => originOf('https://rivermindpoker.com/?a=1')).toThrow();
		expect(() => originOf('rivermind-voice://app/index.html')).toThrow();
		expect(() => originOf('rivermind-voice://app:4000')).toThrow();
		expect(() => originOf('null')).toThrow();
		expect(() => originOf('data:text/html,hi')).toThrow();
	});
});
