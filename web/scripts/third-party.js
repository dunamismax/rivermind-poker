// Third-party notices for the code the site and the app send to a browser (P7.7).
//
// The pages' scripts, and the iPhone app's voice page (voice/app/), bundle
// packages from node_modules: Svelte, mediasoup-client, ts-mls and what they
// import. Their licences ask that the notices go with every copy, so each
// client build emits licenses/browser-packages.txt as third-party-notices.txt:
// the site serves it at /third-party-notices.txt and the app carries it in
// Voice.bundle. The plugin fails a client build that bundles a package, or a
// version, the file does not list, so a new dependency cannot ship without
// its notice. `pnpm notices` writes the file again from a fresh site build.

import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, sep } from 'node:path';

const WEB = new URL('..', import.meta.url).pathname;
export const NOTICES = join(WEB, '..', 'licenses', 'browser-packages.txt');
const NAME = 'third-party-notices.txt';
const WRITE = process.env.RIVERMIND_WRITE_NOTICES === '1';

/**
 * The package a module id belongs to, by its last node_modules segment, and that package's directory.
 * @param {string} id
 * @returns {{ name: string, dir: string } | null}
 */
export function packageOf(id) {
	const path = id.split('?')[0].replaceAll('\0', '');
	const at = path.lastIndexOf(`node_modules${sep}`);
	if (at < 0) return null;
	const parts = path.slice(at + 'node_modules'.length + 1).split(sep);
	const name = parts[0].startsWith('@') ? `${parts[0]}/${parts[1]}` : parts[0];
	if (!name || name === '.pnpm' || name === '.vite') return null;
	return { name, dir: path.slice(0, at) + join('node_modules', ...name.split('/')) };
}

/** @param {string} dir */
function licenceText(dir) {
	const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)(\.(md|txt))?$/i.test(f));
	return file ? readFileSync(join(dir, file), 'utf8').trim() : null;
}

/**
 * @param {string} dir
 * @returns {{ name: string, version: string, license: string, text: string }}
 */
function describe(dir) {
	const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
	const author = typeof pkg.author === 'string' ? pkg.author : pkg.author?.name;
	return {
		name: pkg.name,
		version: pkg.version,
		license: pkg.license ?? 'see its notice',
		text:
			licenceText(dir) ??
			`${pkg.name} ships no licence file. Its package.json gives its licence as ${pkg.license}` +
				(author ? `, by ${author}.` : '.')
	};
}

/**
 * The packages a notices file lists, as name to version.
 * @param {string} text
 */
export function listed(text) {
	const out = new Map();
	for (const m of text.matchAll(/^== (\S+) (\S+) \(/gm)) out.set(m[1], m[2]);
	return out;
}

/** @param {Iterable<{ name: string, version: string, license: string, text: string }>} packages */
export function render(packages) {
	const head = [
		'Third-party notices for the code RiverMind Poker sends to a browser',
		'',
		'The site’s pages and the iPhone app’s voice page bundle the packages below,',
		'each under its own licence, reproduced here. Written by web/scripts/third-party.js',
		'(`pnpm notices`) from a build; do not edit by hand. RiverMind Poker itself is',
		'under the GNU General Public License, version 3 or later, and its other notices',
		'are in the licenses/ directory of its source.',
		''
	];
	const body = [...packages]
		.sort((a, b) => a.name.localeCompare(b.name))
		.flatMap((p) => [`== ${p.name} ${p.version} (${p.license}) ==`, '', p.text, '']);
	return [...head, ...body].join('\n');
}

/**
 * The Vite plugin: check (or, with RIVERMIND_WRITE_NOTICES=1, write) the notices, and emit them with a client build.
 * @returns {import('vite').Plugin}
 */
export function thirdPartyNotices() {
	return {
		name: 'rivermind:third-party-notices',
		apply: 'build',
		generateBundle(_options, bundle) {
			if (this.environment && this.environment.name !== 'client') return;
			const found = new Map();
			for (const chunk of Object.values(bundle)) {
				if (chunk.type !== 'chunk') continue;
				for (const id of chunk.moduleIds) {
					const p = packageOf(id);
					if (p && !found.has(p.name) && existsSync(join(p.dir, 'package.json'))) {
						found.set(p.name, describe(p.dir));
					}
				}
			}
			if (WRITE) writeFileSync(NOTICES, render(found.values()));
			const text = existsSync(NOTICES) ? readFileSync(NOTICES, 'utf8') : '';
			const have = listed(text);
			const missing = [...found.values()]
				.filter((p) => have.get(p.name) !== p.version)
				.map((p) => `${p.name}@${p.version}`);
			if (missing.length) {
				this.error(
					`licenses/browser-packages.txt does not list ${missing.join(', ')}, which this build ` +
						'bundles: run `pnpm notices` and check the new notices.'
				);
			}
			this.emitFile({ type: 'asset', fileName: NAME, source: text });
		}
	};
}
