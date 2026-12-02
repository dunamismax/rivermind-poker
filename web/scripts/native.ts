// `pnpm native [out]` (P9.3a): build the Rust addon that maps serving-bundle
// files and plays the searching heads-up bot (P5.8, `crates/rivermind-node`)
// and copy it to `out`, by default
// build/native/rivermind.node, where the live server's RIVERMIND_NATIVE finds
// it. Run it after `pnpm build`, which empties build/. It needs cargo (Rust from
// crates/rust-toolchain.toml, every crate from Cargo.lock): CARGO names it, or
// it is found on PATH or in ~/.cargo/bin.

import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

const WEB = resolve(import.meta.dirname, '..');
const CRATES = resolve(WEB, '..', 'crates');
const out = resolve(process.argv[2] ?? join(WEB, 'build', 'native', 'rivermind.node'));

const home = join(homedir(), '.cargo', 'bin', 'cargo');
const cargo = process.env.CARGO ?? (existsSync(home) ? home : 'cargo');
execFileSync(cargo, ['build', '--release', '--locked', '-p', 'rivermind-node'], {
	cwd: CRATES,
	stdio: 'inherit',
	env: { ...process.env, PATH: `${dirname(home)}:${process.env.PATH ?? ''}` }
});

const library = { darwin: 'librivermind_node.dylib', linux: 'librivermind_node.so' }[
	process.platform as 'darwin' | 'linux'
];
if (library === undefined) throw new Error(`no addon build for ${process.platform}`);
const target = process.env.CARGO_TARGET_DIR ?? join(CRATES, 'target');
mkdirSync(dirname(out), { recursive: true });
copyFileSync(join(target, 'release', library), out);

// Load it once here, so a build that Node cannot load fails now, not at start-up.
const module = { exports: {} as { map?: unknown } };
process.dlopen(module, out);
if (typeof module.exports.map !== 'function') throw new Error(`${out} has no map()`);
console.log(`The addon is ${out}`);
