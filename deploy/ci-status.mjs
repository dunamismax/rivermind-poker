#!/usr/bin/env node
// Has GitHub's CI passed for a commit? (P6A.14)
//
//     node deploy/ci-status.mjs COMMIT
//
// Prints one line saying what it found and exits 0 when CI's `web` job passed
// for COMMIT, pushed to `main`, in the Test workflow
// (.github/workflows/test.yml): the job whose suites deploy/update.sh would
// otherwise run again on this host (check, lint, Vitest and the parity
// checks). `web` is the quick job (P6A.17), a few minutes; the browsers,
// voice, the iPhone app and the Rust core are jobs of their own, and their
// results do not decide whether the host's suites run.
//
// A job the push did not call for is skipped (P6A.17: .github/ci-changes.mjs
// leaves out a job when none of the files it reads changed since the previous
// push). Its result is then the previous push's, so the check goes back to the
// nearest earlier commit with a Test run and asks the same of it, as long as
// the `changes` job that decided the skip passed.
//
// Exits 1 when CI has not passed: a job failed or was cancelled, the run is
// queued or still running, there is no run for the commit, or GitHub could not
// be read (no network, an API error, a rate limit). update.sh then runs the
// suites as before, so an answer of 1 is always the safe one.
//
// The repository is public, so no token is needed, but GitHub allows an
// address 60 requests an hour without one: a check makes two, three more for
// each earlier push it goes back to, and a wait asks again every 90 seconds.
// GITHUB_TOKEN, when set, is sent and raises that limit. RIVERMIND_CI_API names
// another API root (to simulate GitHub being away), RIVERMIND_CI_JOBS other
// required jobs (space-separated), and RIVERMIND_CI_WAIT a number of seconds
// to wait for a run that is still going before answering.
//
// Plain JavaScript with no packages (ubuntu-vm runs it with node-26); ported
// from the Python script at P9.3c, its tests in ci-status.test.mjs
// (`node --test`, in CI's `changes` job).

import { pathToFileURL } from 'node:url';

export const REPOSITORY = 'dunamismax/rivermind-poker';
export const WORKFLOW = '.github/workflows/test.yml';
export const REQUIRED = ['web'];
const CHANGES = 'changes';
export const POLL_SECONDS = 90;
// How far back a skipped job's result is looked for: commits, and pushes.
const EARLIER_COMMITS = 50;
const EARLIER_PUSHES = 10;

/** GitHub could not be read. */
export class Unreadable extends Error {}

const quote = (name) => `'${name}'`;

async function get(api, path, env) {
	const headers = {
		Accept: 'application/vnd.github+json',
		'User-Agent': 'rivermind-poker-deploy',
		'X-GitHub-Api-Version': '2022-11-28'
	};
	if (env.GITHUB_TOKEN) headers.Authorization = `Bearer ${env.GITHUB_TOKEN}`;
	let response;
	try {
		response = await fetch(`${api}/repos/${REPOSITORY}/${path}`, {
			headers,
			signal: AbortSignal.timeout(15_000)
		});
	} catch (error) {
		const reason = error?.cause?.code ?? error?.cause?.message ?? error?.message ?? error;
		throw new Unreadable(`GitHub's API could not be reached (${reason})`);
	}
	if (!response.ok) {
		const limited = response.headers.get('X-RateLimit-Remaining') === '0';
		throw new Unreadable(
			`GitHub's API answered ${response.status}` + (limited ? ' (its rate limit is used up)' : '')
		);
	}
	try {
		return await response.json();
	} catch {
		throw new Unreadable("GitHub's API answered with something other than JSON");
	}
}

/** The newest run of the Test workflow among `runs`, or null. */
function newest(runs) {
	// A re-run keeps its id and counts attempts; two runs for one push are rare,
	// and the newest decides.
	let best = null;
	for (const run of runs) {
		if (run?.path !== WORKFLOW) continue;
		const key = [run.created_at ?? '', run.run_attempt ?? 0];
		if (
			best === null ||
			key[0] > best.key[0] ||
			(key[0] === best.key[0] && key[1] > best.key[1])
		) {
			best = { key, run };
		}
	}
	return best?.run ?? null;
}

/** The newest Test run for `commit`'s push to main, or null. */
async function findRun(api, commit, env) {
	const runs = await get(api, `actions/runs?head_sha=${commit}&branch=main&event=push&per_page=20`, env);
	return newest(runs?.workflow_runs ?? []);
}

/** The nearest commit before `commit` with a Test run on main, and that run. */
async function earlierRun(api, commit, env) {
	const commits = await get(api, `commits?sha=${commit}&per_page=${EARLIER_COMMITS}`, env);
	const runs = (await get(api, 'actions/runs?branch=main&event=push&per_page=100', env))?.workflow_runs ?? [];
	const byCommit = new Map();
	for (const run of runs) {
		if (!byCommit.has(run?.head_sha)) byCommit.set(run?.head_sha, []);
		byCommit.get(run?.head_sha).push(run);
	}
	for (const entry of Array.isArray(commits) ? commits.slice(1) : []) {
		const sha = entry?.sha;
		const run = byCommit.has(sha) ? newest(byCommit.get(sha)) : null;
		if (run) return [sha, run];
	}
	return null;
}

/**
 * [true, why, run] passed; [false, …] failed for good; [null, …] not decided
 * yet.
 */
export async function status(api, commit, required, env, run = null, pushes = 0) {
	run = run ?? (await findRun(api, commit, env));
	if (run === null) return [null, `no ${WORKFLOW} run on main for ${commit.slice(0, 12)} yet`, null];
	const url = run.html_url ?? `run ${run.id}`;
	const jobs = (await get(api, `actions/runs/${run.id}/jobs?filter=latest&per_page=100`, env))?.jobs ?? [];
	const byName = new Map(jobs.map((job) => [job?.name, job]));
	const waiting = [];
	const skipped = [];
	for (const name of required) {
		const job = byName.get(name);
		if (job === undefined) {
			if (run.status === 'completed') return [false, `${url} has no ${quote(name)} job`, run];
			waiting.push(name);
		} else if (job.status !== 'completed') {
			waiting.push(name);
		} else if (job.conclusion === 'skipped') {
			skipped.push(name);
		} else if (job.conclusion !== 'success') {
			return [false, `${url}: job ${quote(name)} ended ${job.conclusion}`, run];
		}
	}
	if (waiting.length) return [null, `${url}: ${waiting.join(', ')} still running`, run];
	const passed = required.filter((name) => !skipped.includes(name));
	const said = passed.length ? `${url}: ${passed.join(', ')} passed` : url;
	if (!skipped.length) return [true, said, run];
	// A job left out has the previous push's result, but only when the job that
	// left it out read the diff; a skip for any other reason proves nothing.
	if (byName.get(CHANGES)?.conclusion !== 'success') {
		return [false, `${url}: ${skipped.join(', ')} skipped, and its ${quote(CHANGES)} job did not pass`, run];
	}
	if (pushes >= EARLIER_PUSHES) {
		return [false, `${url}: ${skipped.join(', ')} skipped for ${pushes} pushes in a row`, run];
	}
	const earlier = await earlierRun(api, commit, env);
	if (earlier === null) {
		return [false, `${url}: ${skipped.join(', ')} skipped, and no earlier run on main was found`, run];
	}
	const [sha, found] = earlier;
	const [result, why] = await status(api, sha, skipped, env, found, pushes + 1);
	const prefix = passed.length ? `${said}; ` : `${url}: `;
	return [result, `${prefix}${skipped.join(', ')} unchanged since ${sha.slice(0, 12)}, ${why}`, run];
}

const sleep = (seconds) => new Promise((resolve) => setTimeout(resolve, seconds * 1000));

/** The command: resolves to the exit code; `out` and `err` take one line each. */
export async function main(
	argv,
	{ env = process.env, out = console.log, err = console.error, pollSeconds = POLL_SECONDS } = {}
) {
	if (argv.length !== 1 || !/^[0-9a-f]{40}$/.test(argv[0])) {
		err('usage: ci-status.mjs FULL_COMMIT_SHA');
		return 2;
	}
	const commit = argv[0];
	const api = (env.RIVERMIND_CI_API ?? 'https://api.github.com').replace(/\/+$/, '');
	const named = (env.RIVERMIND_CI_JOBS ?? REQUIRED.join(' ')).split(/\s+/).filter(Boolean);
	const required = named.length ? named : REQUIRED;
	const wait = Math.max(0, Number.parseInt(env.RIVERMIND_CI_WAIT ?? '0', 10) || 0);
	const deadline = performance.now() / 1000 + wait;
	let run = null;
	let passed;
	let why;
	for (;;) {
		try {
			// Once the run is known, only its jobs are asked for again.
			[passed, why, run] = await status(api, commit, required, env, run);
		} catch (error) {
			if (!(error instanceof Unreadable)) throw error;
			out(`CI not read: ${error.message}`);
			return 1;
		}
		if (passed !== null || performance.now() / 1000 + pollSeconds > deadline) break;
		await sleep(pollSeconds);
	}
	out(passed ? `CI passed: ${why}` : `CI not passed: ${why}`);
	return passed ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	process.exitCode = await main(process.argv.slice(2));
}
