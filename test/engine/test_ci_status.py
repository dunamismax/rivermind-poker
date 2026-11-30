"""deploy/ci-status.py (P6A.14): a deploy skips the suites only on a clear pass.

A fake GitHub API on loopback answers the requests the script makes: a
commit's runs, a run's jobs, and, for a job the push left out (P6A.17), the
commit's ancestors and main's runs.
"""

from __future__ import annotations

import importlib.util
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

import pytest

SCRIPT = Path(__file__).resolve().parents[2] / "deploy" / "ci-status.py"
COMMIT = "a" * 40
WORKFLOW = ".github/workflows/test.yml"


def load():
    spec = importlib.util.spec_from_file_location("ci_status", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ci_status = load()


class FakeGitHub:
    """Serves `runs` and each run's `jobs`; `status` other than 200 fails every request."""

    def __init__(self):
        self.runs: list[dict] = []
        self.jobs: dict[int, list[dict]] = {}
        self.commits: list[str] = [COMMIT]
        self.status = 200
        self.queries: list[dict] = []
        self.on_request = None
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802
                url = urlparse(self.path)
                fake.queries.append({"path": url.path, **parse_qs(url.query)})
                if fake.status != 200:
                    self.send_response(fake.status)
                    self.send_header("X-RateLimit-Remaining", "0")
                    self.end_headers()
                    return
                if fake.on_request:
                    fake.on_request(fake)
                prefix = "/repos/dunamismax/rivermind-poker/actions/runs"
                query = parse_qs(url.query)
                if url.path == "/repos/dunamismax/rivermind-poker/commits":
                    start = fake.commits.index(query["sha"][0])
                    body = [{"sha": sha} for sha in fake.commits[start:]]
                elif url.path == prefix:
                    sha = query.get("head_sha", [None])[0]
                    body = {"workflow_runs": [run for run in fake.runs if sha in (None, run["head_sha"])]}
                else:
                    run = int(url.path.removeprefix(prefix + "/").removesuffix("/jobs"))
                    body = {"jobs": fake.jobs.get(run, [])}
                data = json.dumps(body).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.api = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def run(self, id, status="completed", jobs=(), path=WORKFLOW, created="2026-11-30T10:00:00Z", commit=COMMIT):
        self.runs.append(
            {
                "id": id,
                "head_sha": commit,
                "path": path,
                "status": status,
                "created_at": created,
                "run_attempt": 1,
                "html_url": f"https://github.com/run/{id}",
            }
        )
        self.jobs[id] = [
            {"name": name, "status": "completed" if conclusion else "in_progress", "conclusion": conclusion}
            for name, conclusion in jobs
        ]


@pytest.fixture
def github():
    fake = FakeGitHub()
    yield fake
    fake.server.shutdown()


def check(github, *, monkeypatch, capsys, jobs=None):
    monkeypatch.setenv("RIVERMIND_CI_API", github.api)
    monkeypatch.delenv("RIVERMIND_CI_WAIT", raising=False)
    if jobs is None:
        monkeypatch.delenv("RIVERMIND_CI_JOBS", raising=False)
    else:
        monkeypatch.setenv("RIVERMIND_CI_JOBS", jobs)
    code = ci_status.main(["ci-status.py", COMMIT])
    return code, capsys.readouterr().out.strip()


def test_a_pass_of_test_and_web_skips_the_suites_whatever_ios_did(github, monkeypatch, capsys):
    github.run(7, jobs=[("test", "success"), ("web", "success"), ("ios", "failure")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 0
    assert out == "CI passed: https://github.com/run/7: test, web passed"
    # The runs asked for are this commit's pushes to main.
    query = github.queries[0]
    assert query["head_sha"] == [COMMIT] and query["branch"] == ["main"] and query["event"] == ["push"]
    assert github.queries[1]["filter"] == ["latest"]


@pytest.mark.parametrize(
    ("jobs", "run_status", "said"),
    [
        ([("test", "success"), ("web", "failure")], "completed", "job 'web' ended failure"),
        ([("test", "cancelled"), ("web", "success")], "completed", "job 'test' ended cancelled"),
        ([("test", "success"), ("web", None)], "in_progress", "web still running"),
        ([("test", "success")], "in_progress", "web still running"),
        ([("test", "success")], "completed", "has no 'web' job"),
    ],
)
def test_anything_but_a_clear_pass_runs_them(github, monkeypatch, capsys, jobs, run_status, said):
    github.run(7, status=run_status, jobs=jobs)
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1
    assert out.startswith("CI not passed: ") and said in out


def test_no_run_for_the_commit_or_only_another_workflows(github, monkeypatch, capsys):
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert (code, out) == (1, f"CI not passed: no {WORKFLOW} run on main for {COMMIT[:12]} yet")
    github.run(8, jobs=[("test", "success"), ("web", "success")], path=".github/workflows/other.yml")
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1 and "no .github/workflows/test.yml run" in out


def test_the_newest_run_decides(github, monkeypatch, capsys):
    github.run(1, jobs=[("test", "success"), ("web", "success")], created="2026-11-30T10:00:00Z")
    github.run(2, jobs=[("test", "success"), ("web", "failure")], created="2026-11-30T11:00:00Z")
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1 and "run/2" in out


def test_github_away_or_refusing_runs_them(github, monkeypatch, capsys):
    github.status = 403
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert (code, out) == (1, "CI not read: GitHub's API answered 403 (its rate limit is used up)")
    github.server.shutdown()
    github.server.server_close()
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1 and out.startswith("CI not read: GitHub's API could not be reached")


def test_other_required_jobs_and_a_bad_commit(github, monkeypatch, capsys):
    github.run(7, jobs=[("test", "success"), ("web", "failure"), ("ios", "success")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys, jobs="test ios")
    assert code == 0 and out.endswith("test, ios passed")
    assert ci_status.main(["ci-status.py", "abc123"]) == 2


def test_a_wait_asks_for_the_run_once_and_then_only_its_jobs(github, monkeypatch, capsys):
    github.run(7, status="in_progress", jobs=[("test", "success"), ("web", None)])

    def finish_on_the_fourth_request(fake):
        if len(fake.queries) == 4:
            fake.jobs[7] = [
                {"name": "test", "status": "completed", "conclusion": "success"},
                {"name": "web", "status": "completed", "conclusion": "success"},
            ]

    github.on_request = finish_on_the_fourth_request
    monkeypatch.setattr(ci_status, "POLL_SECONDS", 0.01)
    monkeypatch.setenv("RIVERMIND_CI_API", github.api)
    monkeypatch.setenv("RIVERMIND_CI_WAIT", "30")
    monkeypatch.delenv("RIVERMIND_CI_JOBS", raising=False)
    assert ci_status.main(["ci-status.py", COMMIT]) == 0
    assert capsys.readouterr().out.strip().endswith("test, web passed")
    paths = [query["path"] for query in github.queries]
    assert paths[0].endswith("/actions/runs")
    assert all(path.endswith("/runs/7/jobs") for path in paths[1:]) and len(paths) == 4


# P6A.17: a job the push left out (.github/ci-changes.py) has the previous push's result.
EARLIER = "b" * 40
UNPUSHED = "c" * 40
OLDEST = "d" * 40


def test_a_job_left_out_takes_the_previous_pushs_result(github, monkeypatch, capsys):
    # This commit changed BUILD.md alone: the run left `test` and `web` out. The
    # commit before it was pushed with it, so the push before that decides.
    github.commits = [COMMIT, UNPUSHED, EARLIER, OLDEST]
    github.run(9, jobs=[("changes", "success"), ("test", "skipped"), ("web", "skipped"), ("ios", "skipped")])
    github.run(8, commit=EARLIER, jobs=[("changes", "success"), ("test", "success"), ("web", "success")])
    github.run(5, commit=OLDEST, jobs=[("test", "failure"), ("web", "failure")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 0
    assert out == (
        "CI passed: https://github.com/run/9: test, web unchanged since bbbbbbbbbbbb, "
        "https://github.com/run/8: test, web passed"
    )


def test_one_job_left_out_and_one_run(github, monkeypatch, capsys):
    github.commits = [COMMIT, EARLIER]
    github.run(9, jobs=[("changes", "success"), ("test", "skipped"), ("web", "success")])
    github.run(8, commit=EARLIER, jobs=[("changes", "success"), ("test", "success"), ("web", "failure")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 0
    assert out == (
        "CI passed: https://github.com/run/9: web passed; test unchanged since bbbbbbbbbbbb, "
        "https://github.com/run/8: test passed"
    )


def test_a_job_left_out_goes_back_as_far_as_it_was_left_out(github, monkeypatch, capsys):
    github.commits = [COMMIT, EARLIER, OLDEST]
    github.run(9, jobs=[("changes", "success"), ("test", "success"), ("web", "skipped")])
    github.run(8, commit=EARLIER, jobs=[("changes", "success"), ("test", "success"), ("web", "skipped")])
    github.run(5, commit=OLDEST, jobs=[("changes", "success"), ("test", "success"), ("web", "failure")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1
    assert out.endswith("web unchanged since dddddddddddd, https://github.com/run/5: job 'web' ended failure")


@pytest.mark.parametrize(
    ("earlier", "said"),
    [
        ([("changes", "success"), ("test", "success"), ("web", None)], "web still running"),
        (None, "no earlier run on main was found"),
    ],
)
def test_a_job_left_out_with_no_earlier_pass_runs_them(github, monkeypatch, capsys, earlier, said):
    github.commits = [COMMIT, EARLIER]
    github.run(9, jobs=[("changes", "success"), ("test", "success"), ("web", "skipped")])
    if earlier:
        github.run(8, commit=EARLIER, status="in_progress", jobs=earlier)
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1 and said in out


@pytest.mark.parametrize("changes", [None, "failure", "skipped"])
def test_a_skip_the_changes_job_did_not_decide_proves_nothing(github, monkeypatch, capsys, changes):
    github.commits = [COMMIT, EARLIER]
    jobs = [("test", "skipped"), ("web", "skipped")] + ([("changes", changes)] if changes else [])
    github.run(9, jobs=jobs)
    github.run(8, commit=EARLIER, jobs=[("changes", "success"), ("test", "success"), ("web", "success")])
    code, out = check(github, monkeypatch=monkeypatch, capsys=capsys)
    assert code == 1
    assert out == "CI not passed: https://github.com/run/9: test, web skipped, and its 'changes' job did not pass"
