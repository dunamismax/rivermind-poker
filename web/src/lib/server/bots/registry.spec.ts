// The deploy's champion check (registry.ts, scripts/champions-verify.ts, P9.3c)
// on a small registry and kept files written here; the real registry against
// artifacts/models is checked when that directory is there.

import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import {
	RegistryError,
	champions,
	check,
	loadRegistry,
	verifyKept,
	type Decision,
	type Registry
} from './registry.ts';

const root = mkdtempSync(join(tmpdir(), 'rivermind-registry-'));
afterAll(() => rmSync(root, { recursive: true, force: true }));

const sha = (text: string) => createHash('sha256').update(text).digest('hex');

function decision(name: string, format: string, outcome = 'promoted'): Decision {
	return {
		name,
		format,
		outcome,
		date: '2026-12-01',
		checkpoint: {
			iteration: 1000,
			manifest_sha256: sha(`${name} manifest`),
			files: { 'strategy.npy': sha(`${name} strategy`) },
			cards: { table_set: 'tables' }
		},
		bundle: { files: { 'strategy.u8': sha(`${name} u8`) } },
		evaluations: [{ report: `evaluations/${name}.json` }]
	};
}

/** Keep a decision's files under `kept`, as they should be. */
function keep(kept: string, d: Decision) {
	const checkpoint = join(kept, d.name, 'checkpoint');
	const bundle = join(kept, d.name, 'bundle');
	mkdirSync(checkpoint, { recursive: true });
	mkdirSync(bundle, { recursive: true });
	writeFileSync(join(checkpoint, 'manifest.json'), `${d.name} manifest`);
	writeFileSync(join(checkpoint, 'strategy.npy'), `${d.name} strategy`);
	writeFileSync(join(bundle, 'strategy.u8'), `${d.name} u8`);
	writeFileSync(join(bundle, 'manifest.json'), '{}');
}

const registry: Registry = {
	kind: 'rivermind-model-registry',
	format: 1,
	decisions: [
		decision('hu-old', 'heads-up'),
		decision('six', '6-max'),
		decision('hu-new', 'heads-up'),
		decision('hu-rejected', 'heads-up', 'rejected')
	]
};

describe('the champion check', () => {
	it('takes each format’s newest promoted decision, in the formats’ order', () => {
		const found = champions(registry);
		expect([...found.keys()]).toEqual(['heads-up', '6-max']);
		expect(found.get('heads-up')?.name).toBe('hu-new');
	});

	it('passes kept files that match and names every one that does not', async () => {
		const kept = join(root, 'kept');
		keep(kept, decision('hu-new', 'heads-up'));
		keep(kept, decision('six', '6-max'));
		let result = await check(registry, kept);
		expect(result.bad).toBe(false);
		expect(result.shown.map((e) => [e.name, e.problems])).toEqual([
			['hu-new', []],
			['six', []]
		]);
		expect(result.shown[0]).toMatchObject({
			format: 'heads-up',
			iteration: 1000,
			'strategy.npy': sha('hu-new strategy'),
			'strategy.u8': sha('hu-new u8'),
			table_set: 'tables',
			evaluations: ['evaluations/hu-new.json'],
			kept: join(kept, 'hu-new')
		});

		writeFileSync(join(kept, 'six', 'checkpoint', 'strategy.npy'), 'changed');
		rmSync(join(kept, 'six', 'bundle', 'manifest.json'));
		rmSync(join(kept, 'hu-new', 'bundle'), { recursive: true });
		result = await check(registry, kept);
		expect(result.bad).toBe(true);
		expect(result.shown.map((e) => e.problems)).toEqual([
			[`${join(kept, 'hu-new', 'bundle')} is missing`],
			[
				`${join(kept, 'six', 'checkpoint', 'strategy.npy')} differs from the registry`,
				`${join(kept, 'six', 'bundle', 'manifest.json')} is missing`
			]
		]);
		expect(await verifyKept(decision('absent', '9-max'), join(kept, 'absent'))).toEqual([
			`${join(kept, 'absent', 'checkpoint')} is missing`,
			`${join(kept, 'absent', 'bundle')} is missing`
		]);
	});

	it('verifies kept PBS value-net files when a passing search level records one', async () => {
		const kept = join(root, 'kept-vnet');
		const hu = decision('hu-vnet', 'heads-up');
		keep(kept, hu);
		const vnText = '{"format":"rivermind-pbs-river-value-1"}\n';
		const vnPath = join(kept, 'hu-vnet', 'value-net.json');
		writeFileSync(vnPath, vnText);
		const regWithVn: Registry = {
			kind: 'rivermind-model-registry',
			format: 1,
			decisions: [hu],
			levels: [
				{
					champion: 'hu-vnet',
					level: 'turn-search',
					outcome: 'passed',
					value_net: { sha256: sha(vnText) }
				}
			]
		};
		let res = await check(regWithVn, kept);
		expect(res.bad).toBe(false);
		expect(res.shown[0]['value-net.json']).toBe(sha(vnText));
		expect(res.shown[0].problems).toEqual([]);

		writeFileSync(vnPath, 'tampered');
		res = await check(regWithVn, kept);
		expect(res.bad).toBe(true);
		expect(res.shown[0].problems).toEqual([`${vnPath} differs from the registry`]);

		rmSync(vnPath);
		res = await check(regWithVn, kept);
		expect(res.bad).toBe(true);
		expect(res.shown[0].problems).toEqual([`${vnPath} is missing`]);
	});

	it('lists without checking files when given no directory', async () => {
		const { shown, bad } = await check(registry);
		expect(bad).toBe(false);
		expect(shown.every((e) => !('problems' in e))).toBe(true);
	});

	it('reads a missing registry as empty and refuses one that is not a registry', () => {
		expect(loadRegistry(join(root, 'none.json')).decisions).toEqual([]);
		const wrong = join(root, 'wrong.json');
		writeFileSync(wrong, JSON.stringify({ kind: 'something', format: 1, decisions: [] }));
		expect(() => loadRegistry(wrong)).toThrow(RegistryError);
		writeFileSync(wrong, '{');
		expect(() => loadRegistry(wrong)).toThrow(RegistryError);
	});

	const models = resolve(import.meta.dirname, '../../../../../artifacts/models');
	it.runIf(existsSync(models))(
		'passes the published registry against artifacts/models',
		async () => {
			const published = loadRegistry(
				resolve(import.meta.dirname, '../../../../../docs/models.json')
			);
			const { shown, bad } = await check(published, models);
			expect(shown.length).toBe(3);
			expect(bad).toBe(false);
		},
		120_000
	);
});
