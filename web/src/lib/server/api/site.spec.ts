// Site memory bounds and cache invalidation (P12.3): LRU/TTL eviction for
// `Site.known`, `Site.addresses` and `Site.related`, plus `Site.forget` on
// moderation rename.
import { describe, expect, it } from 'vitest';
import { MemoryPlayers } from './players.ts';
import { BoundedMap, Site } from './site.ts';

describe('BoundedMap (P12.3)', () => {
	it('evicts the least recently used entry when full and refreshes order on read', () => {
		const now = 1000;
		const map = new BoundedMap<string, number>(2, 60, () => now);
		map.set('a', 1);
		map.set('b', 2);
		// Touch 'a' so 'b' becomes least recently used.
		expect(map.get('a')).toBe(1);
		map.set('c', 3);
		expect(map.has('b')).toBe(false);
		expect(map.get('a')).toBe(1);
		expect(map.get('c')).toBe(3);
		expect(map.size).toBe(2);
	});

	it('expires entries by absolute write TTL even when read frequently', () => {
		let now = 1000;
		const map = new BoundedMap<string, string>(10, 30, () => now);
		map.set('k', 'v1');
		now = 1020;
		expect(map.get('k')).toBe('v1');
		now = 1030;
		expect(map.has('k')).toBe(false);
		expect(map.get('k')).toBeUndefined();
		expect(map.size).toBe(0);
	});

	it('prunes expired entries ahead of LRU eviction on new writes', () => {
		let now = 1000;
		const map = new BoundedMap<string, number>(2, 10, () => now);
		map.set('old', 1);
		now = 1005;
		map.set('fresh', 2);
		now = 1011; // 'old' expired; 'fresh' still valid
		map.set('newest', 3);
		expect(map.has('old')).toBe(false);
		expect(map.get('fresh')).toBe(2);
		expect(map.get('newest')).toBe(3);
	});
});

describe('Site cache bounds and invalidation (P12.3)', () => {
	it('bounds known, addresses and related maps by LRU and TTL', async () => {
		let now = 2000;
		const players = new MemoryPlayers();
		const site = new Site({
			secret: Buffer.from('test-secret-for-bounds'),
			players,
			clock: () => now,
			cache: {
				knownMax: 2,
				knownTtlSeconds: 60,
				addressesMax: 2,
				addressesTtlSeconds: 60,
				relatedMax: 2,
				relatedTtlSeconds: 60
			}
		});
		const p1 = await players.create();
		const p2 = await players.create();
		const p3 = await players.create();

		await site.player(p1.playerId);
		await site.player(p2.playerId);
		await site.player(p3.playerId);
		site.noteAddress(p1.playerId, '198.51.100.1');
		site.noteAddress(p2.playerId, '198.51.100.2');
		site.noteAddress(p3.playerId, '198.51.100.3');
		await site.relationsOf(p1.playerId);
		await site.relationsOf(p2.playerId);
		await site.relationsOf(p3.playerId);

		expect(site.cacheSizes()).toEqual({ known: 2, addresses: 2, related: 2 });
		expect(site.addresses.has(p1.playerId)).toBe(false);
		expect(site.addresses.has(p2.playerId)).toBe(true);
		expect(site.addresses.has(p3.playerId)).toBe(true);
		expect(site.loadedRelations(p1.playerId)).toBeUndefined();
		expect(site.loadedRelations(p3.playerId)).toBeDefined();

		// Advancing past TTL clears all three caches.
		now += 61;
		expect(site.cacheSizes()).toEqual({ known: 0, addresses: 0, related: 0 });
	});

	it('reloads a renamed player immediately after Site.forget', async () => {
		const players = new MemoryPlayers();
		const site = new Site({ secret: Buffer.from('test-secret-for-forget'), players });
		const alice = await players.create();
		expect((await site.player(alice.playerId))?.handle).toBe(alice.handle);

		const renamed = await players.rename(alice.playerId);
		expect(renamed.handle).not.toBe(alice.handle);
		// Before forget, cached handle stays warm.
		expect((await site.player(alice.playerId))?.handle).toBe(alice.handle);

		// After forget, next lookup reloads the new handle from the store.
		site.forget(alice.playerId);
		expect((await site.player(alice.playerId))?.handle).toBe(renamed.handle);
	});
});
