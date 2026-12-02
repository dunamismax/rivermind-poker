"""Python references for the Rust trainer's checks, until Python's trainer is deleted (P9.3b, P9.3c).

The bots' differential hands and synthetic bundles are written by the Rust
core's ``bots-reference``, and the bundle reader's and heads-up policy's
digests were recorded in ``crates/rivermind-core`` before Python's bots and
reader were deleted (P9.3c). What is left here is read by the Rust trainer's
checks:

``chunks``
    The heads-up game as the Rust trainer reads it (``Game.training_document``),
    written to a file, then one line for each MCCFR chunk run from the given
    regrets: SHA-256s of its regret and strategy changes, which the Rust
    trainer's chunks must match byte for byte (P9.3b).
``train``
    A heads-up run trained by the Python trainer on one worker, then one line
    for each of its checkpoints with its files' SHA-256s, which the Rust
    trainer's checkpoints must match (P9.3b).
``synthetic-tables``
    A synthetic card table set for the Rust trainer's checks.

``chunk-parity`` and ``train-parity`` in ``crates/`` run ``chunks`` and
``train``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any, TextIO

import numpy as np


def chunk_digests(result: Any) -> dict[str, Any]:
    """A chunk's changes as SHA-256s of their little-endian bytes, slots as int64 and deltas as int64 or float64."""

    def digest(array: np.ndarray, dtype: str) -> str:
        return hashlib.sha256(np.ascontiguousarray(array, dtype=dtype).tobytes()).hexdigest()

    return {
        "index": result.index,
        "nodes": result.nodes,
        "regret_slots": [len(result.regret_slots), digest(result.regret_slots, "<i8")],
        "regret_deltas": digest(result.regret_deltas, "<i8"),
        "strategy_slots": [len(result.strategy_slots), digest(result.strategy_slots, "<i8")],
        "strategy_deltas": digest(result.strategy_deltas, "<f8"),
    }


def write_chunks(out: TextIO, tables: Path, game_out: Path, regrets: Path | None, first: int, chunks: int, size: int, seed: int, prune_after: int) -> None:
    """Heads-up MCCFR chunks as the trainer runs them (P9.3b): the game for the Rust trainer, then one line of digests a chunk."""
    import time

    from .blueprint.deals import CardDealer
    from .blueprint.mccfr import Chunk, run_chunk
    from .blueprint.train import Settings, build_game, training_game

    settings = Settings(seed=seed, chunk_size=size, prune_after=prune_after)
    dealer = CardDealer(tables)
    game = build_game(settings, dealer)
    game_out.write_text(json.dumps(training_game(settings, dealer, game), separators=(",", ":")) + "\n")
    values = np.load(regrets, mmap_mode="r") if regrets is not None else np.zeros(game.size, dtype=np.int32)
    if values.shape != (game.size,):
        raise SystemExit(f"{regrets} does not hold this game's {game.size:,} regrets")
    values = np.asarray(values)
    for k in range(chunks):
        index = first + k
        chunk = Chunk(index, index * size, size, seed, prune_after, settings.prune_probability, settings.prune_threshold)
        started = time.perf_counter()
        result = run_chunk(game, values, dealer, chunk)
        out.write(json.dumps({**chunk_digests(result), "seconds": round(time.perf_counter() - started, 4)}, separators=(",", ":")) + "\n")
        out.flush()


def synthetic_tables(out: Path, *, seed: int = 0, buckets: int = 40, classes: int = 7) -> None:
    """A card table set with the real files and random buckets, for the Rust trainer's checks in CI (P9.3b).

    Every board falls into one of ``classes`` random classes with a random
    suit permutation, and every hand in a class into a random one of
    ``buckets`` buckets on each street after the flop. It plays nothing well;
    the trainers need only agree on it.
    """
    from .cards.iso import PERMS
    from .cards.tables import FORMAT, KIND, file_hashes

    rng = np.random.default_rng(seed)
    out.mkdir(parents=True, exist_ok=True)
    np.save(out / "preflop.npy", rng.integers(0, 169, 1326).astype(np.uint16))
    for street, boards in (("flop", 22_100), ("turn", 270_725), ("river", 2_598_960)):
        np.save(out / f"{street}_board_class.npy", rng.integers(0, classes, boards).astype(np.int32))
        np.save(out / f"{street}_board_perm.npy", rng.integers(0, len(PERMS), boards).astype(np.uint8))
        np.save(out / f"{street}.npy", rng.integers(0, buckets, (classes, 1326)).astype(np.uint16))
    settings = {"abstraction": "synthetic", "seed": seed, "limit": None, **{f"{s}_buckets": buckets for s in ("flop", "turn", "river")}}
    manifest = {"format": FORMAT, "kind": KIND, "settings": settings, "classes": {}, "files": file_hashes(out)}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


def write_train(out: TextIO, tables: Path, run: Path, until: int, settings_json: str, checkpoint_every: int | None) -> None:
    """Train a heads-up run with the Python trainer on one worker (P9.3b): one line of each checkpoint's file hashes."""
    from .blueprint.deals import CardDealer
    from .blueprint.train import Settings, Trainer, read_manifest

    settings = Settings.from_dict(json.loads(settings_json))
    with Trainer(run, settings, CardDealer(tables), workers=1) as trainer:
        trainer.train(until, checkpoint_every=checkpoint_every, keep=1_000_000)
    for path in sorted((run / "checkpoints").iterdir()):
        manifest = read_manifest(path)
        files = {name: entry["sha256"] for name, entry in manifest["files"].items()}
        out.write(json.dumps({"iteration": manifest["iteration"], "batch": manifest["batch"], "files": files}, sort_keys=True) + "\n")


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    ch = commands.add_parser("chunks", help="write the heads-up game and digests of MCCFR chunks for the Rust trainer (P9.3b)")
    ch.add_argument("tables")
    ch.add_argument("game_out")
    ch.add_argument("--regrets", default=None, help="regrets.npy to start from (default: zeros)")
    ch.add_argument("--first", type=int, default=0, help="the first chunk's index")
    ch.add_argument("--chunks", type=int, default=4)
    ch.add_argument("--size", type=int, default=1_000)
    ch.add_argument("--seed", type=int, default=0)
    ch.add_argument("--prune-after", type=int, default=0, help="the first iteration that may prune (the trainer's default is 20,000,000)")
    st = commands.add_parser("synthetic-tables", help="write a synthetic card table set for the Rust trainer's checks (P9.3b)")
    st.add_argument("out")
    st.add_argument("--seed", type=int, default=0)
    tr = commands.add_parser("train", help="train a heads-up run with the Python trainer and print its checkpoints' hashes (P9.3b)")
    tr.add_argument("tables")
    tr.add_argument("run")
    tr.add_argument("--until", type=int, required=True)
    tr.add_argument("--settings", default="{}", help="the run's settings as JSON, over the defaults")
    tr.add_argument("--checkpoint-every", type=int, default=None)
    args = parser.parse_args(argv)
    if args.command == "synthetic-tables":
        synthetic_tables(Path(args.out), seed=args.seed)
    elif args.command == "train":
        write_train(sys.stdout, Path(args.tables), Path(args.run), args.until, args.settings, args.checkpoint_every)
    elif args.command == "chunks":
        write_chunks(
            sys.stdout,
            Path(args.tables),
            Path(args.game_out),
            Path(args.regrets) if args.regrets else None,
            args.first,
            args.chunks,
            args.size,
            args.seed,
            args.prune_after,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
