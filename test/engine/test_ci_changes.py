""".github/ci-changes.py (P6A.17): which of CI's jobs a push calls for.

A job left out takes the previous push's result in deploy/ci-status.py, so a
file a job reads must never leave it out; these cases are the files each check
is known to read.
"""

from __future__ import annotations

import importlib.util
import io
import subprocess
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[2] / ".github" / "ci-changes.py"


def load():
    spec = importlib.util.spec_from_file_location("ci_changes", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ci_changes = load()
ALL = set(ci_changes.JOBS)


def runs(*files: str) -> set[str]:
    return {job for job, run in ci_changes.jobs_for(list(files)).items() if run}


def test_text_alone_runs_nothing():
    assert runs("BUILD.md", "AGENTS.md", "README.md", "docs/roadmap.md", "docs/build-history.md") == set()
    assert runs("web/AGENTS.md", "ios/AGENTS.md", "rivermind/AGENTS.md") == set()
    assert runs("licenses/Deuces.txt", "LICENSE") == set()
    assert runs() == set()


def test_the_workflow_and_this_script_run_everything():
    assert runs("BUILD.md", ".github/workflows/test.yml") == ALL
    assert runs(".github/ci-changes.py") == ALL


@pytest.mark.parametrize(
    ("path", "jobs"),
    [
        # The Rust core's registry tests hold the registry, its page, the reports
        # and the site's extract to each other (P9.3c); pytest still reads them.
        ("docs/models.md", {"test", "web", "rust"}),
        ("docs/models.json", {"test", "web", "rust"}),
        ("docs/evaluations/hu-m1-s0-128m.md", {"test", "web", "rust"}),
        ("web/src/lib/champions.json", {"test", "web", "e2e", "ios_package", "rust"}),
        ("web/src/lib/server/engine/rules.json", {"test", "web", "e2e", "ios_package", "rust"}),
        ("rivermind/engine/state.py", {"test", "web", "rust"}),
        ("test/engine/fixtures.py", {"test", "web"}),
        ("uv.lock", {"test", "web", "rust"}),
        # The Rust core (P9.3) and the Python it is held to; its engine is
        # engine:parity's reference (P9.3c).
        ("crates/rivermind-core/src/state.rs", {"web", "rust"}),
        ("crates/rivermind-core/src/bin/engine-reference.rs", {"web", "rust"}),
        ("crates/rivermind-core/src/mccfr.rs", {"rust"}),
        # Its bots write bots:parity's reference (P9.3c).
        ("crates/rivermind-core/src/multiway.rs", {"web", "rust"}),
        ("crates/rivermind-core/src/bin/bots-reference.rs", {"web", "rust"}),
        ("crates/rivermind-core/src/search.rs", {"rust"}),
        ("crates/Cargo.lock", {"web", "rust"}),
        ("crates/rivermind-core/AGENTS.md", set()),
        ("rivermind/bots/differential.py", {"test", "web", "rust"}),
        ("rivermind/bots/blueprint/bundle.py", {"test", "web", "rust"}),
        ("rivermind/bots/policies.py", {"test", "web", "rust"}),
        ("rivermind/bots/levels.py", {"test", "web", "rust"}),
        # deploy/: pytest checks ci-status.py, Vitest reads the Caddy site.
        ("deploy/ci-status.py", {"test", "web"}),
        ("deploy/rivermindpoker.com.caddy", {"test", "web"}),
        # The site.
        ("web/src/routes/learn/+page.svelte", {"web", "e2e"}),
        ("web/src/lib/nl/NlTable.svelte", {"web", "e2e"}),
        ("web/src/lib/nl/table.spec.ts", {"web"}),
        ("web/e2e/table.e2e.ts", {"web", "e2e"}),
        ("web/scripts/engine-parity.ts", {"web"}),
        ("web/scripts/champions-verify.ts", {"web"}),
        ("web/scripts/voice-files.js", {"web", "e2e", "ios_package"}),
        # The client builds check the bundled packages' notices, and Vitest reads them (P7.7).
        ("licenses/browser-packages.txt", {"web"}),
        ("web/scripts/third-party.js", {"web", "e2e", "ios_package"}),
        # What the app is tested against, or ports.
        ("web/src/lib/nl/table.ts", {"web", "e2e", "ios_package"}),
        ("web/src/lib/server/api/http.ts", {"web", "e2e", "ios_package"}),
        ("web/src/lib/protocol-v2.ts", {"web", "e2e", "ios_package"}),
        ("web/src/styles/theme.css", {"web", "e2e", "ios_package"}),
        ("web/e2e/seeded-server.ts", {"web", "e2e", "ios_package"}),
        ("web/e2e/seeded-site.ts", {"web", "e2e", "ios_package"}),
        # Voice.
        ("web/src/lib/voice/group.ts", {"web", "e2e", "voice_check", "voice_mls", "ios_package"}),
        ("web/src/lib/server/voice/service.ts", {"web", "e2e", "voice_check", "ios_package"}),
        ("web/voice/server.ts", {"web", "e2e", "voice_check", "ios_package"}),
        ("web/voice/check/room.check.ts", {"web", "voice_check"}),
        ("web/voice/app/bridge.svelte.ts", {"web", "e2e", "ios_ui"}),
        ("web/patches/ts-mls@1.6.4.patch", {"web", "e2e", "voice_check", "voice_mls", "ios_package"}),
        ("web/pnpm-lock.yaml", {"web", "e2e", "voice_check", "voice_mls", "ios_package"}),
        # The app: Vitest reads its fixtures and its generated look and protocol.
        # The screens and UI tests run the app's UI tests alone, the kit's sources
        # both of the app's jobs, its fixtures the package alone (P6A.13).
        ("ios/RiverMind/TableScreen.swift", {"ios_ui"}),
        ("ios/RiverMindUITests/UITestSupport.swift", {"ios_ui"}),
        ("ios/RiverMindKit/Sources/RiverMindKit/Display/Runout.swift", {"ios_package", "ios_ui"}),
        ("ios/RiverMindKit/Tests/RiverMindKitTests/ConfigTests.swift", {"ios_package"}),
        ("ios/RiverMindKit/Package.resolved", {"ios_package", "ios_ui"}),
        ("ios/RiverMind.xcodeproj/project.pbxproj", {"ios_package", "ios_ui"}),
        ("ios/test.sh", {"ios_package", "ios_ui"}),
        ("ios/RiverMindKit/Fixtures/display.json", {"web", "ios_package"}),
        ("ios/RiverMindKit/Sources/RiverMindKit/Look/Tokens.swift", {"web", "ios_package", "ios_ui"}),
        ("ios/RiverMindKit/Sources/RiverMindKit/Protocol/ProtocolV2.swift", {"web", "ios_package", "ios_ui"}),
        ("ios/RiverMind/Assets.xcassets/AppIcon.appiconset/Contents.json", {"web", "ios_ui"}),
        ("ios/mls/src/lib.rs", {"voice_mls", "ios_mls"}),
        ("ios/release.sh", set()),
        ("ios/AppStore/screenshots/1.png", set()),
    ],
)
def test_each_file_calls_for_the_jobs_that_read_it(path, jobs):
    assert runs(path) == jobs
    # Text beside it changes nothing.
    assert runs(path, "BUILD.md") == jobs


def test_a_diff_that_cannot_be_read_runs_everything(capsys, monkeypatch):
    assert ci_changes.changed("0" * 40, "HEAD") is None
    assert ci_changes.changed("none", "HEAD") is None
    assert ci_changes.changed("e" * 40, "HEAD") is None  # not in this history
    assert ci_changes.main(["ci-changes.py", "0" * 40, "f" * 40]) == 0
    out = capsys.readouterr().out.split()
    assert out == [f"{job}=true" for job in ci_changes.JOBS]


def test_it_reads_gits_diff_and_standard_input(capsys, monkeypatch, tmp_path):
    # A repository of its own: CI checks this one out a commit deep.
    def git(*args):
        command = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", *args]
        return subprocess.run(command, capture_output=True, text=True, cwd=tmp_path, check=True).stdout.strip()

    git("init", "-q")
    (tmp_path / "BUILD.md").write_text("a\n")
    (tmp_path / "old.py").write_text("a\n")
    git("add", ".")
    git("commit", "-q", "-m", "one")
    base = git("rev-parse", "HEAD")
    (tmp_path / "BUILD.md").write_text("b\n")
    git("mv", "old.py", "new.py")
    git("commit", "-q", "-am", "two")
    head = git("rev-parse", "HEAD")
    monkeypatch.chdir(tmp_path)
    # A rename counts as both paths.
    assert sorted(ci_changes.changed(base, head)) == ["BUILD.md", "new.py", "old.py"]
    monkeypatch.setattr("sys.stdin", io.StringIO("BUILD.md\nweb/src/routes/+page.svelte\n"))
    assert ci_changes.main(["ci-changes.py", "--files"]) == 0
    lines = capsys.readouterr().out.split()
    assert lines == [
        "test=false",
        "web=true",
        "e2e=true",
        "voice_check=false",
        "voice_mls=false",
        "ios_package=false",
        "ios_ui=false",
        "ios_mls=false",
        "rust=false",
    ]
