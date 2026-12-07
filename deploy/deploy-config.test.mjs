// Verification for deploy/rivermindpoker.com.caddy and deploy/rivermind-poker-web.service (P12.3).
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import test from 'node:test';

const ROOT = resolve(import.meta.dirname, '..');

test('rivermindpoker.com.caddy rate-limits Phase 10/11 endpoints and blocks /metrics', () => {
	const caddy = readFileSync(resolve(ROOT, 'deploy/rivermindpoker.com.caddy'), 'utf8');
	for (const required of [
		'/api/tournaments',
		'/api/tournaments/*',
		'/api/practice/setup',
		'/api/practice/coach',
		'/api/hands/*/coach',
		'/api/analytics',
		'/api/leaderboard',
		'/api/tournaments/leaderboard',
		'/api/players/*'
	]) {
		assert.ok(caddy.includes(required), `missing Caddy rate_limit path matcher: ${required}`);
	}
	assert.match(caddy, /handle \/metrics \{\s*respond 404\s*\}/, '/metrics must be blocked in Caddy');
	assert.ok(!caddy.includes('voice signalling v1'), 'stale voice signalling v1 comment remains');
});

test('rivermind-poker-web.service keeps update.sh invariants and updated comments', () => {
	const unit = readFileSync(resolve(ROOT, 'deploy/rivermind-poker-web.service'), 'utf8');
	const portLines = unit.split('\n').filter((line) => /\bPORT=4320\b/.test(line));
	assert.equal(portLines.length, 1, 'PORT=4320 must appear only once for update.sh sed rewrite');
	assert.match(
		portLines[0],
		/^Environment=NODE_ENV=production HOST=127\.0\.0\.1 PORT=4320 ORIGIN=https:\/\/rivermindpoker\.com$/
	);
	assert.match(unit, /^MemoryHigh=3G$/m);
	assert.match(unit, /^MemoryMax=4G$/m);
	assert.match(unit, /^TasksMax=128$/m);
	assert.ok(!unit.includes('(3 s, 0.6 s, 200)'), 'stale pre-P6A.16 pacing comment remains');
	assert.ok(!unit.includes('about 1.35 GB'), 'stale pre-D-40 bundle size comment remains');
});

test('update.sh builds rivermind.node before pnpm run test and stages it after pnpm run build', () => {
	const script = readFileSync(resolve(ROOT, 'deploy/update.sh'), 'utf8');
	const nativeIdx = script.indexOf('pnpm run native "$native_stage"');
	const testIdx = script.indexOf('RIVERMIND_NATIVE="$native_stage"; pnpm run test');
	const buildIdx = script.indexOf('\n    pnpm run build\n');
	const copyIdx = script.indexOf('cp "$native_stage" build/native/rivermind.node');
	assert.ok(nativeIdx > 0, 'update.sh must build native addon into $native_stage');
	assert.ok(testIdx > nativeIdx, 'pnpm run test must run after pnpm run native with RIVERMIND_NATIVE');
	assert.ok(buildIdx > testIdx, 'pnpm run build must run after pnpm run test');
	assert.ok(copyIdx > buildIdx, 'rivermind.node must be copied into build/native/ after pnpm run build');
});
