// The deploy's champion check (P9.3c; once Python's `rivermind-poker blueprint
// champions --verify`): each format's champion in the model registry
// (docs/models.json), and, given a directory such as
// /srv/rivermind-poker/models/champions or artifacts/models, every file kept
// for it under <directory>/<name>/{checkpoint,bundle} checked against the
// SHA-256 the registry records. Prints the champions as JSON and exits 1 when a
// file is missing or differs, 2 for a registry it cannot read.
//
//   node scripts/champions-verify.ts [--registry ../docs/models.json] [DIRECTORY]
//
// deploy/update.sh runs it on ubuntu-vm, which has Node but no Rust; the Rust
// core's `blueprint champions --verify` is the same check where the crates are
// built. It reads only the registry and the kept files, with Node's own modules,
// so it runs before `pnpm install`. The check itself is
// src/lib/server/bots/registry.ts, held by its Vitest spec.

import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { check, loadRegistry, type Registry } from '../src/lib/server/bots/registry.ts';

async function main(): Promise<number> {
	const argv = process.argv.slice(2);
	const { values, positionals } = parseArgs({
		args: argv[0] === '--' ? argv.slice(1) : argv,
		options: {
			registry: {
				type: 'string',
				default: resolve(fileURLToPath(import.meta.url), '../../../docs/models.json')
			}
		},
		allowPositionals: true
	});
	if (positionals.length > 1) {
		console.error('usage: champions-verify.ts [--registry PATH] [DIRECTORY]');
		return 2;
	}
	let registry: Registry;
	try {
		registry = loadRegistry(values.registry);
	} catch (error) {
		console.error(`champions-verify: ${(error as Error).message}`);
		return 2;
	}
	const { shown, bad } = await check(registry, positionals[0]);
	console.log(JSON.stringify(shown, null, 2));
	return bad ? 1 : 0;
}

process.exitCode = await main();
