#!/usr/bin/env python3
"""Which of CI's jobs does a push call for? (P6A.17)

    python3 -I .github/ci-changes.py BASE HEAD

Reads `git diff --name-only BASE HEAD` and prints one `job=true|false` line
for each job of .github/workflows/test.yml that can be left out, for
$GITHUB_OUTPUT. A job runs when any changed file is one it reads; text that no
check reads (BUILD.md, AGENTS.md, the docs' prose, the licenses) runs nothing.

Every job runs when BASE is missing (a new branch, the first push), when the
diff cannot be read (a force-push that dropped BASE), or when the workflow or
this script changed. So a job is left out only when this commit's files that
it reads are exactly those of BASE, the previous push: deploy/ci-status.py then
takes the job's result from BASE's run.

With `--files`, the changed paths are read from standard input instead (the
tests use it).
"""

from __future__ import annotations

import re
import subprocess
import sys

JOBS = ("test", "web", "e2e", "voice_check", "voice_mls", "ios_package", "ios_ui", "ios_mls", "rust")

# Prose no check reads. docs/models.md is generated and checked by the Rust
# core's registry tests (P9.3c), and docs/evaluations/ holds the reports the
# registry pins by hash, so neither is here.
# The scoped manuals (web/AGENTS.md, ios/AGENTS.md, rivermind/AGENTS.md) are prose too (D-28).
# licenses/browser-packages.txt is not: every client build checks it (P7.7).
TEXT = r"^[^/]+\.md$|(^|/)AGENTS\.md$|^docs/(?!models\.md$)[^/]+\.md$|^licenses/(?!browser-packages\.txt$)|^LICENSE$"

# Anything here runs every job.
EVERYTHING = r"^\.github/(workflows/test\.yml|ci-changes\.py)$"

# The scripts in web/ that neither the build nor a test server runs: the parity
# checks, the benchmarks and measurements, the voice tools, the deploy's
# champion check (whose logic, src/lib/server/bots/registry.ts, Vitest holds).
TOOLS = (
    r"^web/scripts/(mls-native\.ts|champions-verify\.ts|voice-(load\.ts|check-linux\.sh|measure-linux\.sh)"
    r"|[a-z]+-(parity|bench|measure)\.ts|visual-compare\.ts|sframe-vectors\.ts)$"
)

# Per job: (reads, but not). A changed file that matches `reads` and not
# `but not` (or TEXT) calls for the job.
RULES: dict[str, tuple[str, str]] = {
    # pytest: the Python, the registry and its pages, the deploy's CI check, and
    # the two files in web/ that pytest holds to the Python (champions.json,
    # rules.json). Nothing else in ios/ or web/.
    "test": (
        r".",
        r"^crates/|^ios/|^licenses/|^web/(?!src/lib/champions\.json$|src/lib/server/engine/rules\.json$)",
    ),
    # check, lint, Vitest, the parity checks and the build: everything but the
    # app and the Rust core, except the files Vitest reads from the app (the
    # fixtures, the generated look and protocol, the asset catalogue) and the
    # Rust engine and bots that write engine:parity's and bots:parity's
    # references (P9.3c).
    "web": (
        r".",
        r"^crates/(?!Cargo\.(toml|lock)$|rust-toolchain\.toml$|rivermind-core/(Cargo\.toml$"
        r"|src/(cards|evaluator|history|pots|seating|state|view|parity|fuzz|pyrandom|lib|reference|simple|policy"
        r"|multiway|levels|bundle|abstraction|export|game|tree|iso|nprandom|nine|train)\.rs$"
        r"|src/bin/(engine|bots)-reference\.rs$))"
        r"|^ios/(?!RiverMindKit/Fixtures/|RiverMindKit/Sources/RiverMindKit/(Look|Protocol)/"
        r"|RiverMind/Assets\.xcassets/)",
    ),
    # Playwright against the built site: the site, but not unit tests, the voice
    # checks and prototype, or the scripts that are not part of the build.
    "e2e": (
        r"^web/",
        r"\.spec\.ts$|\.md$|^web/voice/(check|prototype)/|^web/playwright\.voice[^/]*$"
        r"|^web/e2e/[^/]*\.(live|crossplay)\.ts$|" + TOOLS,
    ),
    # SFrame, the voice service and its rooms in each browser.
    "voice_check": (
        r"^web/(src/lib/voice/|src/lib/server/voice/|src/lib/server/csp\.ts$|voice/(?!prototype/|app/)"
        r"|patches/|package\.json$|pnpm-lock\.yaml$|pnpm-workspace\.yaml$"
        r"|playwright\.voice-check\.config\.ts$|scripts/voice-check-linux\.sh$)",
        r"\.spec\.ts$|\.md$",
    ),
    # The app's MLS member against the site's.
    "voice_mls": (
        r"^ios/mls/|^web/(src/lib/voice/|patches/|scripts/mls-native\.ts$|package\.json$|pnpm-lock\.yaml$)",
        r"\.md$",
    ),
    # The app's package (P6A.13): RiverMindKit's tests with swift test, against the
    # Node server built from web/: everything in web/ but the pages, the page-only
    # components, unit tests, the browser tests, the voice checks and the app's
    # voice page. ios/test.sh runs e2e/seeded-server.ts and restart-server.ts, so
    # e2e/'s helpers count, and it reads the project's build number.
    "ios_package": (
        r"^ios/(RiverMindKit/|RiverMind\.xcodeproj/|test\.sh$)|^web/",
        r"\.md$|\.spec\.ts$|^web/src/routes/|^web/src/lib/nl/[^/]*\.svelte$"
        r"|^web/voice/(check|prototype|app)/|^web/e2e/([^/]*\.(e2e|live)\.ts$|visual/)|^web/playwright[^/]*$|"
        + TOOLS,
    ),
    # The app's UI tests in a simulator, about 30 minutes on CI's runner: only for
    # a change to the app itself, the kit's sources, or the voice page it carries
    # (D-27). A server change is the package's to catch.
    "ios_ui": (
        r"^ios/(RiverMind/|RiverMindUITests/|Config/|RiverMind\.xcodeproj/|test\.sh$"
        r"|RiverMindKit/(Sources/|Package\.(swift|resolved)$))|^web/voice/app/",
        r"\.md$",
    ),
    # The app's MLS member built for Apple's platforms, and its Swift wrapper's
    # tests: only when ios/mls/ changes (D-27).
    "ios_mls": (r"^ios/mls/", r"\.md$"),
    # The Rust core (P9.3, P5.8): its tests, and its engine, bundle reader and
    # heads-up policy against the Python references, which it runs (the engine,
    # the bots' differential commands and the bots they play, Medium among
    # them, the card tables, bundles and policy, the blueprint command, the
    # rule hands and uv's lock), and the model
    # registry, its page, its reports and the site's extract, which the
    # registry's tests re-render and replay (P9.3c).
    "rust": (
        r"^crates/|^rivermind/(engine/|bots/(differential\.py$|policies\.py$|levels\.py$|cli\.py$|cards/|blueprint/))"
        r"|^web/src/lib/server/engine/rules\.json$|^(pyproject\.toml|uv\.lock|\.python-version)$"
        r"|^docs/(models\.(json|md)$|evaluations/)|^web/src/lib/champions\.json$",
        r"^(?!docs/(models\.md$|evaluations/)).*\.md$",
    ),
}


def jobs_for(files: list[str]) -> dict[str, bool]:
    if any(re.search(EVERYTHING, path) for path in files):
        return dict.fromkeys(JOBS, True)
    files = [path for path in files if not re.search(TEXT, path)]
    out = {}
    for job in JOBS:
        reads, but_not = RULES[job]
        out[job] = any(re.search(reads, path) and not re.search(but_not, path) for path in files)
    return out


def changed(base: str, head: str) -> list[str] | None:
    """The paths changed from base to head, or None when they cannot be read."""
    if not re.fullmatch(r"[0-9a-f]{40}", base) or set(base) == {"0"}:
        return None
    result = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", base, head],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        return None
    return [line for line in result.stdout.splitlines() if line]


def main(argv: list[str]) -> int:
    if argv[1:] == ["--files"]:
        files: list[str] | None = [line.strip() for line in sys.stdin if line.strip()]
        why = "files from standard input"
    elif len(argv) == 3:
        files = changed(argv[1], argv[2])
        why = f"{argv[1][:12]}..{argv[2][:12]}"
    else:
        print("usage: ci-changes.py BASE HEAD | --files", file=sys.stderr)
        return 2
    if files is None:
        print(f"no diff to read ({why}): every job runs", file=sys.stderr)
        jobs = dict.fromkeys(JOBS, True)
    else:
        jobs = jobs_for(files)
        print(f"{len(files)} files changed ({why})", file=sys.stderr)
    for job, runs in jobs.items():
        print(f"{job}={'true' if runs else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
