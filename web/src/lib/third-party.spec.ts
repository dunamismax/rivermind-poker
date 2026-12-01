import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { NOTICES, listed, packageOf } from '../../scripts/third-party.js';

// The notices of every package the pages and the app's voice page bundle (P7.7).
describe('third-party notices', () => {
	it('finds a module’s package by its last node_modules segment', () => {
		const pnpm = join('/w', 'node_modules', '.pnpm', 'ts-mls@1.6.4', 'node_modules');
		expect(packageOf(join(pnpm, 'ts-mls', 'dist', 'index.js'))).toEqual({
			name: 'ts-mls',
			dir: join(pnpm, 'ts-mls')
		});
		expect(packageOf(join(pnpm, '@hpke', 'core', 'esm', 'mod.js') + '?commonjs')?.name).toBe(
			'@hpke/core'
		);
		expect(packageOf(join('/w', 'src', 'lib', 'voice', 'sframe.ts'))).toBeNull();
	});

	it('lists each package once, with its licence text, at the version installed', () => {
		const text = readFileSync(NOTICES, 'utf8');
		const packages = listed(text);
		expect(packages.size).toBeGreaterThan(10);
		expect(text.match(/^== /gm)?.length).toBe(packages.size);
		for (const name of ['svelte', 'mediasoup-client', 'ts-mls'])
			expect(packages.has(name), name).toBe(true);
		// A package the site depends on directly must not have moved since the file was written.
		for (const name of [
			'svelte',
			'mediasoup-client',
			'ts-mls',
			'@sapphi-red/web-noise-suppressor'
		]) {
			const file = join(import.meta.dirname, '..', '..', 'node_modules', name, 'package.json');
			const pkg = JSON.parse(readFileSync(file, 'utf8')) as { version: string };
			expect(packages.get(name), name).toBe(pkg.version);
		}
		for (const block of text.split(/^== /m).slice(1))
			expect(block.split('\n').slice(2).join('\n').trim().length).toBeGreaterThan(100);
	});
});
