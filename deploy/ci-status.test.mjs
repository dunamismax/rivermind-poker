// deploy/ci-status.mjs (P6A.14): a deploy skips the suites only on a clear pass.
//
// A fake GitHub API on loopback answers the requests the script makes: a
// commit's runs, a run's jobs, and, for a job the push left out (P6A.17), the
// commit's ancestors and main's runs. Run with `node --test` (CI's `changes`
// job does).

import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { afterEach, beforeEach, test } from 'node:test';

import { WORKFLOW, main } from './ci-status.mjs';

const COMMIT = 'a'.repeat(40);
const EARLIER = 'b'.repeat(40);
const UNPUSHED = 'c'.repeat(40);
const OLDEST = 'd'.repeat(40);
const PREFIX = '/repos/dunamismax/rivermind-poker/actions/runs';

/** Serves `runs` and each run's `jobs`; `status` other than 200 fails every request. */
class FakeGitHub {
	runs = [];
	jobs = new Map();
	commits = [COMMIT];
	status = 200;
	queries = [];
	onRequest = null;

	async start() {
		this.server = createServer((request, response) => {
			const url = new URL(request.url, 'http://x');
			this.queries.push({ path: url.pathname, query: url.searchParams });
			if (this.status !== 200) {
				response.writeHead(this.status, { 'X-RateLimit-Remaining': '0' });
				response.end();
				return;
			}
			this.onRequest?.(this);
			let body;
			if (url.pathname === '/repos/dunamismax/rivermind-poker/commits') {
				const start = this.commits.indexOf(url.searchParams.get('sha'));
				body = this.commits.slice(start).map((sha) => ({ sha }));
			} else if (url.pathname === PREFIX) {
				const sha = url.searchParams.get('head_sha');
				body = { workflow_runs: this.runs.filter((run) => sha === null || run.head_sha === sha) };
			} else {
				const id = Number(url.pathname.slice(PREFIX.length + 1).replace(/\/jobs$/, ''));
				body = { jobs: this.jobs.get(id) ?? [] };
			}
			response.writeHead(200, { 'Content-Type': 'application/json' });
			response.end(JSON.stringify(body));
		});
		await new Promise((resolve) => this.server.listen(0, '127.0.0.1', resolve));
		this.api = `http://127.0.0.1:${this.server.address().port}`;
	}

	async stop() {
		this.server.closeAllConnections();
		await new Promise((resolve) => this.server.close(resolve));
	}

	run(id, { status = 'completed', jobs = [], path = WORKFLOW, created = '2026-11-30T10:00:00Z', commit = COMMIT } = {}) {
		this.runs.push({
			id,
			head_sha: commit,
			path,
			status,
			created_at: created,
			run_attempt: 1,
			html_url: `https://github.com/run/${id}`
		});
		this.jobs.set(
			id,
			jobs.map(([name, conclusion]) => ({
				name,
				status: conclusion ? 'completed' : 'in_progress',
				conclusion
			}))
		);
	}
}

let github;
beforeEach(async () => {
	github = new FakeGitHub();
	await github.start();
});
afterEach(async () => {
	if (github.server.listening) await github.stop();
});

/** [exit code, the line printed] for COMMIT; `jobs` names required jobs. */
async function check({ jobs, commit = COMMIT, wait, pollSeconds } = {}) {
	const lines = [];
	const env = { RIVERMIND_CI_API: github.api };
	if (jobs !== undefined) env.RIVERMIND_CI_JOBS = jobs;
	if (wait !== undefined) env.RIVERMIND_CI_WAIT = String(wait);
	const code = await main([commit], { env, out: (line) => lines.push(line), err: () => {}, pollSeconds });
	return [code, lines.join('\n')];
}

test('a pass of web skips the suites whatever the other jobs did', async () => {
	github.run(7, { jobs: [['web', 'success'], ['ios', 'failure'], ['rust', 'failure']] });
	assert.deepEqual(await check(), [0, 'CI passed: https://github.com/run/7: web passed']);
	// The runs asked for are this commit's pushes to main.
	const { query } = github.queries[0];
	assert.equal(query.get('head_sha'), COMMIT);
	assert.equal(query.get('branch'), 'main');
	assert.equal(query.get('event'), 'push');
	assert.equal(github.queries[1].query.get('filter'), 'latest');
});

for (const [jobs, runStatus, said] of [
	[[['rust', 'success'], ['web', 'failure']], 'completed', "job 'web' ended failure"],
	[[['rust', 'cancelled'], ['web', 'success']], 'completed', "job 'rust' ended cancelled"],
	[[['rust', 'success'], ['web', null]], 'in_progress', 'web still running'],
	[[['rust', 'success']], 'in_progress', 'web still running'],
	[[['rust', 'success']], 'completed', "has no 'web' job"]
]) {
	test(`anything but a clear pass runs them: ${said}`, async () => {
		github.run(7, { status: runStatus, jobs });
		const [code, out] = await check({ jobs: 'rust web' });
		assert.equal(code, 1);
		assert.ok(out.startsWith('CI not passed: ') && out.includes(said), out);
	});
}

test("no run for the commit, or only another workflow's", async () => {
	assert.deepEqual(await check(), [1, `CI not passed: no ${WORKFLOW} run on main for ${COMMIT.slice(0, 12)} yet`]);
	github.run(8, { jobs: [['web', 'success']], path: '.github/workflows/other.yml' });
	const [code, out] = await check();
	assert.equal(code, 1);
	assert.ok(out.includes('no .github/workflows/test.yml run'), out);
});

test('the newest run decides', async () => {
	github.run(1, { jobs: [['web', 'success']], created: '2026-11-30T10:00:00Z' });
	github.run(2, { jobs: [['web', 'failure']], created: '2026-11-30T11:00:00Z' });
	const [code, out] = await check();
	assert.equal(code, 1);
	assert.ok(out.includes('run/2'), out);
});

test('GitHub away or refusing runs them', async () => {
	github.status = 403;
	assert.deepEqual(await check(), [1, "CI not read: GitHub's API answered 403 (its rate limit is used up)"]);
	await github.stop();
	const [code, out] = await check();
	assert.equal(code, 1);
	assert.ok(out.startsWith("CI not read: GitHub's API could not be reached"), out);
});

test('other required jobs and a bad commit', async () => {
	github.run(7, { jobs: [['rust', 'success'], ['web', 'failure'], ['ios', 'success']] });
	const [code, out] = await check({ jobs: 'rust ios' });
	assert.equal(code, 0);
	assert.ok(out.endsWith('rust, ios passed'), out);
	assert.equal(await main(['abc123'], { err: () => {} }), 2);
});

test('a wait asks for the run once and then only its jobs', async () => {
	github.run(7, { status: 'in_progress', jobs: [['rust', 'success'], ['web', null]] });
	github.onRequest = (fake) => {
		if (fake.queries.length === 4) {
			fake.jobs.set(7, [
				{ name: 'rust', status: 'completed', conclusion: 'success' },
				{ name: 'web', status: 'completed', conclusion: 'success' }
			]);
		}
	};
	const [code, out] = await check({ jobs: 'rust web', wait: 30, pollSeconds: 0.01 });
	assert.equal(code, 0);
	assert.ok(out.endsWith('rust, web passed'), out);
	const paths = github.queries.map((q) => q.path);
	assert.ok(paths[0].endsWith('/actions/runs'));
	assert.equal(paths.length, 4);
	assert.ok(paths.slice(1).every((path) => path.endsWith('/runs/7/jobs')));
});

// P6A.17: a job the push left out (.github/ci-changes.mjs) has the previous push's result.

test("a job left out takes the previous push's result", async () => {
	// This commit changed BUILD.md alone: the run left `rust` and `web` out. The
	// commit before it was pushed with it, so the push before that decides.
	github.commits = [COMMIT, UNPUSHED, EARLIER, OLDEST];
	github.run(9, { jobs: [['changes', 'success'], ['rust', 'skipped'], ['web', 'skipped'], ['ios', 'skipped']] });
	github.run(8, { commit: EARLIER, jobs: [['changes', 'success'], ['rust', 'success'], ['web', 'success']] });
	github.run(5, { commit: OLDEST, jobs: [['rust', 'failure'], ['web', 'failure']] });
	assert.deepEqual(await check({ jobs: 'rust web' }), [
		0,
		'CI passed: https://github.com/run/9: rust, web unchanged since bbbbbbbbbbbb, ' +
			'https://github.com/run/8: rust, web passed'
	]);
});

test('one job left out and one run', async () => {
	github.commits = [COMMIT, EARLIER];
	github.run(9, { jobs: [['changes', 'success'], ['rust', 'skipped'], ['web', 'success']] });
	github.run(8, { commit: EARLIER, jobs: [['changes', 'success'], ['rust', 'success'], ['web', 'failure']] });
	assert.deepEqual(await check({ jobs: 'rust web' }), [
		0,
		'CI passed: https://github.com/run/9: web passed; rust unchanged since bbbbbbbbbbbb, ' +
			'https://github.com/run/8: rust passed'
	]);
});

test('a job left out goes back as far as it was left out', async () => {
	github.commits = [COMMIT, EARLIER, OLDEST];
	github.run(9, { jobs: [['changes', 'success'], ['web', 'skipped']] });
	github.run(8, { commit: EARLIER, jobs: [['changes', 'success'], ['web', 'skipped']] });
	github.run(5, { commit: OLDEST, jobs: [['changes', 'success'], ['web', 'failure']] });
	const [code, out] = await check();
	assert.equal(code, 1);
	assert.ok(
		out.endsWith("web unchanged since dddddddddddd, https://github.com/run/5: job 'web' ended failure"),
		out
	);
});

for (const [earlier, said] of [
	[[['changes', 'success'], ['web', null]], 'web still running'],
	[null, 'no earlier run on main was found']
]) {
	test(`a job left out with no earlier pass runs them: ${said}`, async () => {
		github.commits = [COMMIT, EARLIER];
		github.run(9, { jobs: [['changes', 'success'], ['web', 'skipped']] });
		if (earlier) github.run(8, { commit: EARLIER, status: 'in_progress', jobs: earlier });
		const [code, out] = await check();
		assert.equal(code, 1);
		assert.ok(out.includes(said), out);
	});
}

for (const changes of [null, 'failure', 'skipped']) {
	test(`a skip the changes job did not decide proves nothing (${changes})`, async () => {
		github.commits = [COMMIT, EARLIER];
		const jobs = [['rust', 'skipped'], ['web', 'skipped'], ...(changes ? [['changes', changes]] : [])];
		github.run(9, { jobs });
		github.run(8, { commit: EARLIER, jobs: [['changes', 'success'], ['rust', 'success'], ['web', 'success']] });
		assert.deepEqual(await check({ jobs: 'rust web' }), [
			1,
			"CI not passed: https://github.com/run/9: rust, web skipped, and its 'changes' job did not pass"
		]);
	});
}
