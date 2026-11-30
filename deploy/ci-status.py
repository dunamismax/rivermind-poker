#!/usr/bin/env python3
"""Has GitHub's CI passed for a commit? (P6A.14)

    python3 -I deploy/ci-status.py COMMIT

Prints one line saying what it found and exits 0 when CI's `test` and `web`
jobs both passed for COMMIT, pushed to `main`, in the Test workflow
(.github/workflows/test.yml): the jobs whose suites deploy/update.sh would
otherwise run again on this host (pytest; check, lint, Vitest and the parity
checks). `web` is the quick job (P6A.17), a few minutes; the browsers, voice
and the iPhone app are jobs of their own, and their results do not decide
whether the host's suites run.

A job the push did not call for is skipped (P6A.17: .github/ci-changes.py
leaves out a job when none of the files it reads changed since the previous
push). Its result is then the previous push's, so the check goes back to the
nearest earlier commit with a Test run and asks the same of it, as long as the
`changes` job that decided the skip passed.

Exits 1 when CI has not passed: a job failed or was cancelled, the run is
queued or still running, there is no run for the commit, or GitHub could not
be read (no network, an API error, a rate limit). update.sh then runs the
suites as before, so an answer of 1 is always the safe one.

The repository is public, so no token is needed, but GitHub allows an address
60 requests an hour without one: a check makes two, three more for each
earlier push it goes back to, and a wait asks again every 90 seconds. GITHUB_TOKEN, when set, is sent and raises
that limit. RIVERMIND_CI_API names another API root (to simulate GitHub being
away), RIVERMIND_CI_JOBS other required jobs (space-separated), and
RIVERMIND_CI_WAIT a number of seconds to wait for a run that is still going
before answering.
"""

from __future__ import annotations

import json
import os
import re
import sys
import time
import urllib.error
import urllib.request

REPOSITORY = "dunamismax/rivermind-poker"
WORKFLOW = ".github/workflows/test.yml"
REQUIRED = ("test", "web")
CHANGES = "changes"
POLL_SECONDS = 90
# How far back a skipped job's result is looked for: commits, and pushes.
EARLIER_COMMITS = 50
EARLIER_PUSHES = 10


class Unreadable(Exception):
    """GitHub could not be read."""


def get(api: str, path: str):
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "rivermind-poker-deploy",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if token := os.environ.get("GITHUB_TOKEN"):
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(f"{api}/repos/{REPOSITORY}/{path}", headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        limited = error.headers.get("X-RateLimit-Remaining") == "0"
        raise Unreadable(
            f"GitHub's API answered {error.code}" + (" (its rate limit is used up)" if limited else "")
        ) from error
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise Unreadable(f"GitHub's API could not be reached ({reason})") from error
    except ValueError as error:
        raise Unreadable("GitHub's API answered with something other than JSON") from error


def newest(runs: list[dict]) -> dict | None:
    runs = [run for run in runs if run.get("path") == WORKFLOW]
    # A re-run keeps its id and counts attempts; two runs for one push are rare,
    # and the newest decides.
    return max(runs, key=lambda run: (run.get("created_at", ""), run.get("run_attempt", 0)), default=None)


def find_run(api: str, commit: str) -> dict | None:
    """The newest Test run for `commit`'s push to main, or None."""
    runs = get(api, f"actions/runs?head_sha={commit}&branch=main&event=push&per_page=20")
    return newest(runs.get("workflow_runs", []))


def earlier_run(api: str, commit: str) -> tuple[str, dict] | None:
    """The nearest commit before `commit` with a Test run on main, and that run."""
    commits = get(api, f"commits?sha={commit}&per_page={EARLIER_COMMITS}")
    runs = get(api, "actions/runs?branch=main&event=push&per_page=100").get("workflow_runs", [])
    by_commit: dict[str, list[dict]] = {}
    for run in runs:
        by_commit.setdefault(run.get("head_sha"), []).append(run)
    for entry in commits[1:] if isinstance(commits, list) else []:
        sha = entry.get("sha")
        if sha in by_commit and (run := newest(by_commit[sha])):
            return sha, run
    return None


def status(
    api: str, commit: str, required: tuple[str, ...], run: dict | None = None, pushes: int = 0
) -> tuple[bool | None, str, dict | None]:
    """(True, why, run) passed; (False, …) failed for good; (None, …) not decided yet."""
    run = run or find_run(api, commit)
    if run is None:
        return None, f"no {WORKFLOW} run on main for {commit[:12]} yet", None
    url = run.get("html_url", f"run {run.get('id')}")
    jobs = get(api, f"actions/runs/{run['id']}/jobs?filter=latest&per_page=100").get("jobs", [])
    by_name = {job.get("name"): job for job in jobs}
    waiting, skipped = [], []
    for name in required:
        job = by_name.get(name)
        if job is None:
            if run.get("status") == "completed":
                return False, f"{url} has no {name!r} job", run
            waiting.append(name)
        elif job.get("status") != "completed":
            waiting.append(name)
        elif job.get("conclusion") == "skipped":
            skipped.append(name)
        elif job.get("conclusion") != "success":
            return False, f"{url}: job {name!r} ended {job.get('conclusion')}", run
    if waiting:
        return None, f"{url}: {', '.join(waiting)} still running", run
    passed = [name for name in required if name not in skipped]
    said = f"{url}: {', '.join(passed)} passed" if passed else url
    if not skipped:
        return True, said, run
    # A job left out has the previous push's result, but only when the job that
    # left it out read the diff; a skip for any other reason proves nothing.
    changes = by_name.get(CHANGES, {})
    if changes.get("conclusion") != "success":
        return False, f"{url}: {', '.join(skipped)} skipped, and its {CHANGES!r} job did not pass", run
    if pushes >= EARLIER_PUSHES:
        return False, f"{url}: {', '.join(skipped)} skipped for {pushes} pushes in a row", run
    earlier = earlier_run(api, commit)
    if earlier is None:
        return False, f"{url}: {', '.join(skipped)} skipped, and no earlier run on main was found", run
    sha, earlier_run_found = earlier
    result, why, _ = status(api, sha, tuple(skipped), earlier_run_found, pushes + 1)
    prefix = f"{said}; " if passed else f"{url}: "
    return result, f"{prefix}{', '.join(skipped)} unchanged since {sha[:12]}, {why}", run


def main(argv: list[str]) -> int:
    if len(argv) != 2 or not re.fullmatch(r"[0-9a-f]{40}", argv[1]):
        print("usage: ci-status.py FULL_COMMIT_SHA", file=sys.stderr)
        return 2
    commit = argv[1]
    api = os.environ.get("RIVERMIND_CI_API", "https://api.github.com").rstrip("/")
    required = tuple(os.environ.get("RIVERMIND_CI_JOBS", " ".join(REQUIRED)).split()) or REQUIRED
    try:
        wait = max(0, int(os.environ.get("RIVERMIND_CI_WAIT", "0")))
    except ValueError:
        wait = 0
    deadline = time.monotonic() + wait
    run = None
    while True:
        try:
            # Once the run is known, only its jobs are asked for again.
            passed, why, run = status(api, commit, required, run)
        except Unreadable as error:
            print(f"CI not read: {error}")
            return 1
        if passed is not None or time.monotonic() + POLL_SECONDS > deadline:
            break
        time.sleep(POLL_SECONDS)
    print(f"CI passed: {why}" if passed else f"CI not passed: {why}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
