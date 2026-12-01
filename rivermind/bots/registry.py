"""The model registry, read for the deploy's champion check (P5.5, ``docs/models.md``).

The registry is written and gated in Rust since P9.3c:
``crates/target/release/blueprint promote``, ``level``, ``record-lbr``,
``override`` and ``champions`` (``crates/rivermind-core/src/registry.rs``),
which write ``docs/models.json``, the generated part of ``docs/models.md`` and
``web/src/lib/champions.json`` byte for byte as this module once did. What is
left here is what ``deploy/update.sh`` runs on ubuntu-vm, which has no Rust
toolchain: ``rivermind-poker blueprint champions --verify``, each champion's
kept files checked against the registry. It goes with the rest of the Python
when the deploy's check moves (P9.3c).
"""

from __future__ import annotations

import hashlib
import json
from collections.abc import Sequence
from pathlib import Path
from typing import Any

FORMAT = 1
KIND = "rivermind-model-registry"
REGISTRY = "docs/models.json"
FORMATS = {2: "heads-up", 6: "6-max", 9: "9-max"}
"""A format is a table size; a champion is the best evaluated bot for one."""


class RegistryError(ValueError):
    """The registry is missing, damaged or not a registry."""


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 22), b""):
            digest.update(block)
    return digest.hexdigest()


def load(path: str | Path = REGISTRY) -> dict[str, Any]:
    """The registry at ``path``, or an empty one when the file does not exist yet."""
    path = Path(path)
    if not path.exists():
        return {"format": FORMAT, "kind": KIND, "decisions": []}
    try:
        registry: dict[str, Any] = json.loads(path.read_text())
    except (OSError, ValueError) as e:
        raise RegistryError(f"{path} is not a readable registry") from e
    if registry.get("kind") != KIND or registry.get("format") != FORMAT:
        raise RegistryError(f"{path} is not a format {FORMAT} model registry")
    return registry


def champion(registry: dict[str, Any], fmt: str) -> dict[str, Any] | None:
    """The newest promoted decision for a format."""
    for decision in reversed(registry["decisions"]):
        if decision["format"] == fmt and decision["outcome"] == "promoted":
            return decision
    return None


def champions(registry: dict[str, Any]) -> dict[str, dict[str, Any]]:
    found = {}
    for fmt in FORMATS.values():
        current = champion(registry, fmt)
        if current is not None:
            found[fmt] = current
    return found


def verify_kept(decision: dict[str, Any], home: str | Path) -> list[str]:
    """What is wrong with the files kept for a promoted decision in ``home``; empty when every hash matches."""
    home = Path(home)
    problems = []
    wanted: Sequence[tuple[str, dict[str, str]]] = (
        ("checkpoint", {"manifest.json": decision["checkpoint"]["manifest_sha256"], **decision["checkpoint"]["files"]}),
        ("bundle", dict(decision["bundle"]["files"])),
    )
    for part, files in wanted:
        directory = home / part
        if not directory.is_dir():
            problems.append(f"{directory} is missing")
            continue
        for name, expected in files.items():
            path = directory / name
            if not path.is_file():
                problems.append(f"{path} is missing")
            elif _sha256(path) != expected:
                problems.append(f"{path} differs from the registry")
        if part == "bundle" and not (directory / "manifest.json").is_file():
            problems.append(f"{directory / 'manifest.json'} is missing")
    return problems


__all__ = ["FORMATS", "REGISTRY", "RegistryError", "champion", "champions", "load", "verify_kept"]
