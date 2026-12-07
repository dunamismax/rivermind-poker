// .github/ci-changes.mjs (P6A.17): which of CI's jobs a push calls for.
//
// A job left out takes the previous push's result in deploy/ci-status.mjs, so a
// file a job reads must never leave it out; these cases are the files each
// check is known to read. Run with `node --test` (CI's `changes` job does).

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { JOBS, changed, jobsFor, main } from './ci-changes.mjs';

const ALL = [...JOBS].sort();
const runs = (...files) =>
	Object.entries(jobsFor(files))
		.filter(([, run]) => run)
		.map(([job]) => job)
		.sort();

test('text alone runs nothing', () => {
	assert.deepEqual(runs('BUILD.md', 'AGENTS.md', 'README.md', 'docs/roadmap.md', 'docs/build-history.md'), []);
	assert.deepEqual(runs('web/AGENTS.md', 'ios/AGENTS.md', 'crates/AGENTS.md'), []);
	assert.deepEqual(runs('licenses/Deuces.txt', 'LICENSE'), []);
	assert.deepEqual(runs(), []);
});

test('the workflow and this script run everything', () => {
	assert.deepEqual(runs('BUILD.md', '.github/workflows/test.yml'), ALL);
	assert.deepEqual(runs('.github/ci-changes.mjs'), ALL);
	assert.deepEqual(runs('.github/ci-changes.test.mjs'), ALL);
});

const CASES = [
	// The Rust core's registry tests hold the registry, its page, the reports
	// and the site's extract to each other (P9.3c).
	['docs/models.md', ['web', 'rust']],
	['docs/models.json', ['web', 'rust']],
	['docs/evaluations/hu-m1-s0-128m.md', ['web', 'rust']],
	['web/src/lib/champions.json', ['web', 'e2e', 'ios_package', 'rust']],
	// The rule hands: written by hand in the Rust core, exported to rules.json,
	// which both engines' tests read (P9.3c).
	['crates/rivermind-core/rule-hands.toml', ['rust']],
	['web/src/lib/server/engine/rules.json', ['web', 'e2e', 'ios_package', 'rust']],
	// The Rust core (P9.3); its engine is engine:parity's reference (P9.3c).
	['crates/rivermind-core/src/state.rs', ['web', 'rust']],
	['crates/rivermind-core/src/bin/engine-reference.rs', ['web', 'rust']],
	['crates/rivermind-core/src/mccfr.rs', ['rust']],
	['crates/rivermind-core/src/rules.rs', ['rust']],
	// Its bots and unified serving write bots:parity's reference and power rivermind-node (P9.3c, P17.1).
	['crates/rivermind-core/src/multiway.rs', ['web', 'rust']],
	['crates/rivermind-core/src/bin/bots-reference.rs', ['web', 'rust']],
	['crates/rivermind-core/src/search.rs', ['web', 'rust']],
	['crates/rivermind-core/src/serve.rs', ['web', 'rust']],
	['crates/rivermind-core/src/coach.rs', ['web', 'rust']],
	['crates/rivermind-node/src/lib.rs', ['web', 'e2e', 'rust']],
	['crates/rivermind-benchmark/src/lib.rs', ['rust']],
	['crates/rivermind-benchmark/Cargo.toml', ['rust']],
	['crates/Cargo.lock', ['web', 'rust']],
	['crates/rivermind-core/AGENTS.md', []],
	// deploy/: the CI check is tested in the `changes` job, and Vitest reads
	// the Caddy site.
	['deploy/ci-status.mjs', []],
	['deploy/ci-status.test.mjs', []],
	['deploy/rivermindpoker.com.caddy', ['web']],
	// The site.
	['web/src/routes/learn/+page.svelte', ['web', 'e2e']],
	['web/src/lib/nl/NlTable.svelte', ['web', 'e2e']],
	['web/src/lib/nl/table.spec.ts', ['web']],
	['web/e2e/table.e2e.ts', ['web', 'e2e']],
	['web/scripts/engine-parity.ts', ['web']],
	['web/scripts/champions-verify.ts', ['web']],
	['web/scripts/voice-files.js', ['web', 'e2e', 'ios_package']],
	// The client builds check the bundled packages' notices, and Vitest reads them (P7.7).
	['licenses/browser-packages.txt', ['web']],
	['web/scripts/third-party.js', ['web', 'e2e', 'ios_package']],
	// What the app is tested against, or ports.
	['web/src/lib/nl/table.ts', ['web', 'e2e', 'ios_package']],
	['web/src/lib/server/api/http.ts', ['web', 'e2e', 'ios_package']],
	['web/src/lib/protocol-v2.ts', ['web', 'e2e', 'ios_package']],
	['web/src/styles/theme.css', ['web', 'e2e', 'ios_package']],
	['web/e2e/seeded-server.ts', ['web', 'e2e', 'ios_package']],
	['web/e2e/seeded-site.ts', ['web', 'e2e', 'ios_package']],
	// Voice.
	['web/src/lib/voice/group.ts', ['web', 'e2e', 'voice_check', 'voice_mls', 'ios_package', 'ios_voice']],
	['web/src/lib/server/voice/service.ts', ['web', 'e2e', 'voice_check', 'ios_package', 'ios_voice']],
	['web/voice/server.ts', ['web', 'e2e', 'voice_check', 'ios_package', 'ios_voice']],
	['web/voice/check/native-room.native.ts', ['web', 'voice_check', 'ios_voice']],
	['web/voice/check/room.check.ts', ['web', 'voice_check']],
	['web/patches/ts-mls@1.6.4.patch', ['web', 'e2e', 'voice_check', 'voice_mls', 'ios_package', 'ios_voice']],
	['web/pnpm-lock.yaml', ['web', 'e2e', 'voice_check', 'voice_mls', 'ios_package', 'ios_voice']],
	// The app: Vitest reads its fixtures and its generated look and protocol.
	// The screens and UI tests run the app's UI tests alone, the kit's sources
	// both of the app's jobs, its fixtures the package alone (P6A.13).
	['ios/RiverMind/TableScreen.swift', ['ios_ui']],
	['ios/RiverMindUITests/UITestSupport.swift', ['ios_ui']],
	['ios/RiverMindKit/Sources/RiverMindKit/Display/Runout.swift', ['ios_package', 'ios_ui']],
	['ios/RiverMindKit/Tests/RiverMindKitTests/ConfigTests.swift', ['ios_package']],
	['ios/RiverMindKit/Package.resolved', ['ios_package', 'ios_ui']],
	['ios/RiverMind.xcodeproj/project.pbxproj', ['ios_package', 'ios_ui']],
	['ios/test.sh', ['ios_package', 'ios_ui']],
	['ios/simulator.mjs', ['ios_ui']],
	['ios/appstore.mjs', []],
	['ios/appstore.test.mjs', []],
	['ios/RiverMindKit/Fixtures/display.json', ['web', 'ios_package']],
	['ios/RiverMindKit/Sources/RiverMindKit/Look/Tokens.swift', ['web', 'ios_package', 'ios_ui']],
	['ios/RiverMindKit/Sources/RiverMindKit/Protocol/ProtocolV2.swift', ['web', 'ios_package', 'ios_ui']],
	['ios/RiverMind/Assets.xcassets/AppIcon.appiconset/Contents.json', ['web', 'ios_ui']],
	['ios/mls/src/lib.rs', ['voice_mls', 'ios_mls', 'ios_ui', 'ios_voice']],
	['ios/mls/README.md', []],
	// The app's native voice (P8.2): the app links it, and its own job checks it.
	['ios/voice/bridge/RiverMindMedia.mm', ['ios_ui', 'ios_voice']],
	['ios/voice/swift/Sources/RiverMindVoice/VoiceRoom.swift', ['ios_ui', 'ios_voice']],
	['ios/voice/test.sh', ['ios_voice']],
	['ios/voice/notices.sh', ['ios_voice']],
	['ios/RiverMindKit/Sources/RiverMindKit/Voice/NativeTableVoice.swift', ['ios_package', 'ios_ui', 'ios_voice']],
	['ios/RiverMindKit/Sources/RiverMindKit/Protocol/VoiceSignalling.swift', ['web', 'ios_package', 'ios_ui', 'ios_voice']],
	['ios/release.sh', []],
	['ios/AppStore/screenshots/1.png', []]
];

for (const [path, jobs] of CASES) {
	test(`${path} calls for the jobs that read it`, () => {
		assert.deepEqual(runs(path), [...jobs].sort());
		// Text beside it changes nothing.
		assert.deepEqual(runs(path, 'BUILD.md'), [...jobs].sort());
	});
}

const capture = () => {
	const lines = [];
	return { lines, out: (line) => lines.push(line), err: () => {} };
};

test('a diff that cannot be read runs everything', () => {
	assert.equal(changed('0'.repeat(40), 'HEAD'), null);
	assert.equal(changed('none', 'HEAD'), null);
	assert.equal(changed('e'.repeat(40), 'HEAD'), null); // not in this history
	const io = capture();
	assert.equal(main(['0'.repeat(40), 'f'.repeat(40)], io), 0);
	assert.deepEqual(
		io.lines,
		JOBS.map((job) => `${job}=true`)
	);
	assert.equal(main([], capture()), 2);
});

test("it reads git's diff and standard input", () => {
	// A repository of its own: CI checks this one out a commit deep.
	const dir = mkdtempSync(join(tmpdir(), 'ci-changes-'));
	try {
		const git = (...args) => {
			const result = spawnSync(
				'git',
				['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args],
				{ cwd: dir, encoding: 'utf8' }
			);
			assert.equal(result.status, 0, result.stderr);
			return result.stdout.trim();
		};
		git('init', '-q');
		writeFileSync(join(dir, 'BUILD.md'), 'a\n');
		writeFileSync(join(dir, 'old.txt'), 'a\n');
		git('add', '.');
		git('commit', '-q', '-m', 'one');
		const base = git('rev-parse', 'HEAD');
		writeFileSync(join(dir, 'BUILD.md'), 'b\n');
		git('mv', 'old.txt', 'new.txt');
		git('commit', '-q', '-am', 'two');
		const head = git('rev-parse', 'HEAD');
		// A rename counts as both paths.
		assert.deepEqual(changed(base, head, dir).sort(), ['BUILD.md', 'new.txt', 'old.txt']);
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
	const io = capture();
	const stdin = () => 'BUILD.md\nweb/src/routes/+page.svelte\n';
	assert.equal(main(['--files'], { ...io, stdin }), 0);
	assert.deepEqual(io.lines, [
		'web=true',
		'e2e=true',
		'voice_check=false',
		'voice_mls=false',
		'ios_package=false',
		'ios_ui=false',
		'ios_mls=false',
		'ios_voice=false',
		'rust=false'
	]);
});
