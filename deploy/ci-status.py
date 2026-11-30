#!/usr/bin/env python3
"""Has GitHub's CI passed for a commit? (P6A.14)

    python3 -I deploy/ci-status.py COMMIT

Prints one line saying what it found and exits 0 when CI's `test` and `web`
jobs both passed for COMMIT, pushed to `main`, in the Test workflow
(.github/workflows/test.yml): the jobs whose suites deploy/update.sh would
otherwise run again on this host (pytest; check, lint, Vitest and the parity
checks). The `ios` job tests the iPhone app, which a deploy does not build, so
its result does not decide whether the host's suites run.

Exits 1 when CI has not passed: a job failed or was cancelled, the run is
queued or still running, there is no run for the commit, or GitHub could not
be read (no network, an API error, a rate limit). update.sh then runs the
suites as before, so an answer of 1 is always the safe one.

The repository is public, so no token is needed. RIVERMIND_CI_API names
another API root (to simulate GitHub being away), RIVERMIND_CI_JOBS other
required jobs (space-separated), and RIVERMIND_CI_WAIT a number of seconds to
wait for a run that is still going before answering.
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
POLL_SECONDS = 30


class Unreadable(Exception):
    """GitHub could not be read."""


def get(api: str, path: str) -> dict:
    request = urllib.request.Request(
        f"{api}/repos/{REPOSITORY}/{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "rivermind-poker-deploy",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        raise Unreadable(f"GitHub's API answered {error.code}") from error
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise Unreadable(f"GitHub's API could not be reached ({reason})") from error
    except ValueError as error:
        raise Unreadable("GitHub's API answered with something other than JSON") from error


def status(api: str, commit: str, required: tuple[str, ...]) -> tuple[bool | None, str]:
    """(True, why) passed; (False, why) failed for good; (None, why) not decided yet."""
    runs = get(api, f"actions/runs?head_sha={commit}&branch=main&event=push&per_page=20")
    runs = [run for run in runs.get("workflow_runs", []) if run.get("path") == WORKFLOW]
    if not runs:
        return None, f"no {WORKFLOW} run on main for {commit[:12]} yet"
    # A re-run keeps its id and counts attempts; two runs for one push are rare,
    # and the newest decides.
    run = max(runs, key=lambda run: (run.get("created_at", ""), run.get("run_attempt", 0)))
    url = run.get("html_url", f"run {run.get('id')}")
    jobs = get(api, f"actions/runs/{run['id']}/jobs?filter=latest&per_page=100").get("jobs", [])
    by_name = {job.get("name"): job for job in jobs}
    waiting = []
    for name in required:
        job = by_name.get(name)
        if job is None:
            if run.get("status") == "completed":
                return False, f"{url} has no {name!r} job"
            waiting.append(name)
        elif job.get("status") != "completed":
            waiting.append(name)
        elif job.get("conclusion") != "success":
            return False, f"{url}: job {name!r} ended {job.get('conclusion')}"
    if waiting:
        return None, f"{url}: {', '.join(waiting)} still running"
    return True, f"{url}: {', '.join(required)} passed"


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
    while True:
        try:
            passed, why = status(api, commit, required)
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
