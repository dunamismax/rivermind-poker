#!/usr/bin/env node
// Which of CI's jobs does a push call for? (P6A.17)
//
//     node .github/ci-changes.mjs BASE HEAD
//
// Reads `git diff --name-only BASE HEAD` and prints one `job=true|false` line
// for each job of .github/workflows/test.yml that can be left out, for
// $GITHUB_OUTPUT. A job runs when any changed file is one it reads; text that
// no check reads (BUILD.md, AGENTS.md, the docs' prose, the licenses) runs
// nothing.
//
// Every job runs when BASE is missing (a new branch, the first push), when the
// diff cannot be read (a force-push that dropped BASE), or when the workflow or
// this script changed. So a job is left out only when this commit's files that
// it reads are exactly those of BASE, the previous push: deploy/ci-status.mjs
// then takes the job's result from BASE's run.
//
// With `--files`, the changed paths are read from standard input instead.
// Plain JavaScript with no packages, so any Node from 20 on runs it (the
// runner's own, before any setup step); ported from the Python script at
// P9.3c, its tests in ci-changes.test.mjs (`node --test`, in the `changes` job).

import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const JOBS = [
	'web',
	'e2e',
	'voice_check',
	'voice_mls',
	'ios_package',
	'ios_ui',
	'ios_mls',
	'ios_voice',
	'rust'
];

// Prose no check reads. docs/models.md is generated and checked by the Rust
// core's registry tests (P9.3c), and docs/evaluations/ holds the reports the
// registry pins by hash, so neither is here. The scoped manuals
// (web/AGENTS.md, ios/AGENTS.md, crates/AGENTS.md) are prose too (D-28).
// licenses/browser-packages.txt is not: every client build checks it (P7.7).
const TEXT =
	/^[^/]+\.md$|(^|\/)AGENTS\.md$|^docs\/(?!models\.md$)[^/]+\.md$|^licenses\/(?!browser-packages\.txt$)|^LICENSE$/;

// Anything here runs every job.
const EVERYTHING = /^\.github\/(workflows\/test\.yml|ci-changes(\.test)?\.mjs)$/;

// The scripts in web/ that neither the build nor a test server runs: the parity
// checks, the benchmarks and measurements, the voice tools, the deploy's
// champion check (whose logic, src/lib/server/bots/registry.ts, Vitest holds).
const TOOLS =
	'^web/scripts/(mls-native\\.ts|champions-verify\\.ts|voice-(load\\.ts|check-linux\\.sh|measure-linux\\.sh)' +
	'|[a-z]+-(parity|bench|measure)\\.ts|visual-compare\\.ts|sframe-vectors\\.ts)$';

// Per job: [reads, but not]. A changed file that matches `reads` and not
// `but not` (or TEXT) calls for the job.
const RULES = {
	// check, lint, Vitest, the parity checks and the build: everything but the
	// app and the Rust core, except the files Vitest reads from the app (the
	// fixtures, the generated look and protocol, the asset catalogue) and the
	// Rust engine and bots that write engine:parity's and bots:parity's
	// references (P9.3c). The deploy's CI check is tested in the `changes` job.
	web: [
		'.',
		'^crates/(?!Cargo\\.(toml|lock)$|rust-toolchain\\.toml$|rivermind-node/|rivermind-core/(Cargo\\.toml$' +
			'|src/(cards|evaluator|history|pots|seating|state|view|parity|fuzz|pyrandom|lib|reference|simple|policy' +
			'|multiway|multiway_search|levels|bundle|abstraction|export|game|tree|iso|nprandom|nine|train' +
			'|serve|coach|icm|pikl|search|session)\\.rs$' +
			'|src/bin/(engine|bots)-reference\\.rs$))' +
			'|^ios/(?!RiverMindKit/Fixtures/|RiverMindKit/Sources/RiverMindKit/(Look|Protocol)/' +
			'|RiverMind/Assets\\.xcassets/)' +
			'|^deploy/ci-status(\\.test)?\\.mjs$'
	],
	// Playwright against the built site: the site and the Rust N-API addon, but
	// not unit tests, the voice checks and prototype, or the scripts that are
	// not part of the build.
	e2e: [
		'^web/|^crates/rivermind-node/',
		'\\.spec\\.ts$|\\.md$|^web/voice/(check|prototype)/|^web/playwright\\.voice[^/]*$' +
			'|^web/e2e/[^/]*\\.(live|crossplay)\\.ts$|' +
			TOOLS
	],
	// SFrame, the voice service and its rooms in each browser.
	voice_check: [
		'^web/(src/lib/voice/|src/lib/server/voice/|src/lib/server/csp\\.ts$|voice/(?!prototype/)' +
			'|patches/|package\\.json$|pnpm-lock\\.yaml$|pnpm-workspace\\.yaml$' +
			'|playwright\\.voice-check\\.config\\.ts$|scripts/voice-check-linux\\.sh$)',
		'\\.spec\\.ts$|\\.md$'
	],
	// The app's MLS member against the site's.
	voice_mls: [
		'^ios/mls/|^web/(src/lib/voice/|patches/|scripts/mls-native\\.ts$|package\\.json$|pnpm-lock\\.yaml$)',
		'\\.md$'
	],
	// The app's package (P6A.13): RiverMindKit's tests with swift test, against the
	// Node server built from web/: everything in web/ but the pages, the page-only
	// components, unit tests, the browser tests and the voice checks. ios/test.sh
	// runs e2e/seeded-server.ts and restart-server.ts, so e2e/'s helpers count,
	// and it reads the project's build number.
	ios_package: [
		'^ios/(RiverMindKit/|RiverMind\\.xcodeproj/|test\\.sh$)|^web/',
		'\\.md$|\\.spec\\.ts$|^web/src/routes/|^web/src/lib/nl/[^/]*\\.svelte$' +
			'|^web/voice/(check|prototype)/|^web/e2e/([^/]*\\.(e2e|live)\\.ts$|visual/)|^web/playwright[^/]*$|' +
			TOOLS
	],
	// The app's UI tests in a simulator, about 30 minutes on CI's runner: only for
	// a change to the app itself, the kit's sources or its native voice (D-27). A
	// server change is the package's to catch.
	ios_ui: [
		'^ios/(RiverMind/|RiverMindUITests/|Config/|RiverMind\\.xcodeproj/|test\\.sh$|simulator\\.mjs$' +
			'|RiverMindKit/(Sources/|Package\\.(swift|resolved)$)' +
			'|voice/(bridge/|swift/(Sources/|Package\\.swift$)|(build-apple|frameworks)\\.sh$)' +
			'|mls/(src/|swift/(Sources/|Package\\.swift$)|include/|build-apple\\.sh$|Cargo\\.(toml|lock)$))',
		'\\.md$'
	],
	// The app's MLS member built for Apple's platforms, and its Swift wrapper's
	// tests: only when ios/mls/ changes (D-27).
	ios_mls: ['^ios/mls/', '\\.md$'],
	// The app's native voice (P8.2) in a simulator: its media against a mediasoup Router
	// with the site's SFrame listening, and its voice session in one room with people in
	// Chromium and Firefox. For a change to the native voice, the MLS member, the kit's
	// voice, or the site's voice and voice service the room runs.
	ios_voice: [
		'^ios/voice/|^ios/mls/(src/|swift/|include/|build-apple\\.sh$|Cargo\\.(toml|lock)$)' +
			'|^ios/RiverMindKit/(Sources/RiverMindKit/(Voice/|Protocol/VoiceSignalling)|Package\\.swift$)' +
			'|^web/(src/lib/voice/|src/lib/server/voice/|voice/(server\\.ts$|check/(native-|browsers\\.ts$|people\\.ts$|vite\\.config\\.ts$))' +
			'|playwright\\.voice-native\\.config\\.ts$|patches/|package\\.json$|pnpm-lock\\.yaml$)',
		'\\.md$|\\.spec\\.ts$'
	],
	// The Rust core (P9.3, P5.8): its tests, which read the rule hands
	// (rules.json, written from rule-hands.toml), and the model registry, its
	// page, its reports and the site's extract, which the registry's tests
	// re-render and replay (P9.3c).
	rust: [
		'^crates/|^web/src/lib/server/engine/rules\\.json$' +
			'|^docs/(models\\.(json|md)$|evaluations/)|^web/src/lib/champions\\.json$',
		'^(?!docs/(models\\.md$|evaluations/)).*\\.md$'
	]
};

const COMPILED = Object.fromEntries(
	Object.entries(RULES).map(([job, [reads, butNot]]) => [job, [new RegExp(reads), new RegExp(butNot)]])
);

const every = () => Object.fromEntries(JOBS.map((job) => [job, true]));

/** Which jobs these changed paths call for, as {job: boolean}. */
export function jobsFor(files) {
	if (files.some((path) => EVERYTHING.test(path))) return every();
	const read = files.filter((path) => !TEXT.test(path));
	return Object.fromEntries(
		JOBS.map((job) => {
			const [reads, butNot] = COMPILED[job];
			return [job, read.some((path) => reads.test(path) && !butNot.test(path))];
		})
	);
}

/** The paths changed from base to head, or null when they cannot be read. */
export function changed(base, head, cwd = process.cwd()) {
	if (!/^[0-9a-f]{40}$/.test(base) || /^0+$/.test(base)) return null;
	const result = spawnSync('git', ['diff', '--name-only', '--no-renames', base, head], {
		cwd,
		encoding: 'utf8'
	});
	if (result.status !== 0) return null;
	return result.stdout.split('\n').filter(Boolean);
}

/** The command: returns the exit code; `out` and `err` take one line each. */
export function main(argv, { stdin = () => readFileSync(0, 'utf8'), out = console.log, err = console.error } = {}) {
	let files;
	let why;
	if (argv.length === 1 && argv[0] === '--files') {
		files = stdin()
			.split('\n')
			.map((line) => line.trim())
			.filter(Boolean);
		why = 'files from standard input';
	} else if (argv.length === 2) {
		files = changed(argv[0], argv[1]);
		why = `${argv[0].slice(0, 12)}..${argv[1].slice(0, 12)}`;
	} else {
		err('usage: ci-changes.mjs BASE HEAD | --files');
		return 2;
	}
	let jobs;
	if (files === null) {
		err(`no diff to read (${why}): every job runs`);
		jobs = every();
	} else {
		jobs = jobsFor(files);
		err(`${files.length} files changed (${why})`);
	}
	for (const job of JOBS) out(`${job}=${jobs[job]}`);
	return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	process.exitCode = main(process.argv.slice(2));
}
