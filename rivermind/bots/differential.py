"""Python references for the Rust ports that are not yet free of Python (P9.3).

The bots' differential hands and the synthetic bundles that ``pnpm
bots:parity`` reads are written by the Rust core's ``bots-reference`` since
P9.3c, which replaced this module's hand writers byte for byte. What is left
here is read by the Rust checks that still compare with Python, until the
Python they compare with is ported and deleted:

``decisions``
    Heads-up hands of a serving bundle's blueprint for the Rust policy
    (P5.8). The blueprint draws from a generator of its own, seeded with the
    line's ``seed`` and kept for the hand, and the other bots from another,
    so a checker can replay the opponents' recorded actions without playing
    them. Each line lists the blueprint's probabilities and statistics.
``chunks``
    The heads-up game as the Rust trainer reads it (``Game.training_document``),
    written to a file, then one line for each MCCFR chunk run from the given
    regrets: SHA-256s of its regret and strategy changes, which the Rust
    trainer's chunks must match byte for byte (P9.3b).
``train``
    A heads-up run trained by the Python trainer on one worker, then one line
    for each of its checkpoints with its files' SHA-256s, which the Rust
    trainer's checkpoints must match (P9.3b).
``buckets``
    Card-bucket digests: every hole-card pair on a seeded sample of boards
    for each street, from the original card tables when ``--tables`` is
    given and otherwise from the bundle.
``lookups``
    Blueprint lookups for the Rust bundle reader (P9.3): for each tree of a
    bundle, a SHA-256 over seeded decisions, each a node, the bucket of
    hole cards on a board of that node's street, the node's action tokens
    and the served probability bytes of that info set.
``synthetic-tables``
    A synthetic card table set for the Rust trainer's checks.

``cargo run --release --bin bundle-parity`` in ``crates/`` runs ``buckets``
and ``lookups`` and checks the Rust side, ``policy-parity`` runs
``decisions``, and ``chunk-parity`` and ``train-parity`` run ``chunks`` and
``train``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
from collections.abc import Iterator, Sequence
from pathlib import Path
from typing import Any, TextIO

import numpy as np

from rivermind.engine.history import dumps, hand_record
from rivermind.engine.state import HandConfig, apply, start_hand
from rivermind.engine.view import seat_view

from .cards.iso import PERMS, pair_cards, permuted_pairs, set_rank
from .cards.tables import INVALID, STREETS
from .policies import (
    CallingStationPolicy,
    HeuristicPolicy,
    MinBetPolicy,
    Policy,
    RandomPolicy,
    ShovePolicy,
)


class SplitMix32:
    """SplitMix32, the sampler the board and lookup digests use (not for dealing).

    Moved here from the deleted ``rivermind/engine/differential.py`` (P9.3c),
    whose engine reference the Rust core writes now.
    """

    def __init__(self, seed: int) -> None:
        self.state = seed & 0xFFFFFFFF

    def next(self) -> int:
        self.state = (self.state + 0x9E3779B9) & 0xFFFFFFFF
        z = self.state
        z = ((z ^ (z >> 16)) * 0x21F0AAAD) & 0xFFFFFFFF
        z = ((z ^ (z >> 15)) * 0x735A2D97) & 0xFFFFFFFF
        return z ^ (z >> 15)


SIMPLE = ("random", "calling_station", "heuristic", "min_bettor", "shover")
MAX_ACTIONS = 4_000


def simple_bots() -> dict[str, Policy]:
    return {
        "random": RandomPolicy(),
        "calling_station": CallingStationPolicy(),
        "heuristic": HeuristicPolicy(),
        "min_bettor": MinBetPolicy(),
        "shover": ShovePolicy(),
    }


def write_decisions(out: TextIO, bundle_path: Path, decisions: int, seed: int) -> int:
    """Heads-up hands of a bundle's blueprint, which draws from a generator of its own (P5.8)."""
    from .blueprint.bundle import ServingBundle

    blueprint = ServingBundle(bundle_path).policy()
    bots = simple_bots()
    deals = random.Random(seed)
    made = 0
    hands = 0
    while made < decisions:
        opponent = deals.choice((*SIMPLE, "blueprint"))
        seats = ["blueprint", opponent] if deals.random() < 0.5 else [opponent, "blueprint"]
        config = HandConfig(50, 100) if deals.random() < 0.8 else HandConfig(*sorted((deals.randint(1, 200), deals.randint(1, 200))))
        big = config.big_blind
        stacks = [deals.randint(10 * big, 250 * big) for _ in range(2)]
        button = deals.randrange(2)
        deck = list(range(52))
        deals.shuffle(deck)
        own_seed = deals.getrandbits(64)
        own = random.Random(own_seed)
        other = random.Random(deals.getrandbits(64))
        probabilities: list[list[float] | None] = []
        blueprint.new_hand()
        state = start_hand(config, stacks, button, deck=deck)
        steps = 0
        while not state.is_over:
            seat = state.to_act
            assert seat is not None
            view = seat_view(state, seat)
            if seats[seat] == "blueprint":
                action = blueprint.act(view, own)
                probabilities.append(blueprint.last_probabilities)
            else:
                action = bots[seats[seat]].act(view, other)
            state = apply(state, action)
            steps += 1
            if steps > MAX_ACTIONS:
                raise RuntimeError("the hand did not end")
        made += len(probabilities)
        hands += 1
        meta = {"bots": seats, "seed": str(own_seed), "probabilities": probabilities, "stats": dict(sorted(blueprint.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(state))}\n")
    return hands


def boards(size: int, count: int, seed: int) -> Iterator[list[int]]:
    """``count`` boards of ``size`` distinct cards, drawn as the engine reference's ``sample_hands`` draws (``crates/rivermind-core/src/parity.rs``)."""
    gen = SplitMix32(seed)
    for _ in range(count):
        board: list[int] = []
        while len(board) < size:
            c = gen.next() % 52
            if c not in board:
                board.append(c)
        yield board


def bucket_report(tables: Any, count: int, seed: int) -> dict[str, Any]:
    """For each street, a SHA-256 over the buckets (``uint16``, little-endian) of all 1,326 pairs on each sampled board.

    A pair that collides with the board counts as ``0xFFFF``.
    """
    pairs = pair_cards()
    mapped = permuted_pairs()
    report: dict[str, Any] = {}
    preflop = np.asarray(tables.preflop, dtype="<u2")
    report["preflop"] = {"boards": 1, "sha256": hashlib.sha256(preflop.tobytes()).hexdigest()}
    for street, size in zip(STREETS, (3, 4, 5)):
        digest = hashlib.sha256()
        table = tables.buckets[street]
        for board in boards(size, count, seed + size):
            rank = set_rank(board)
            cls = int(tables.board_class[street][rank])
            g = int(tables.board_perm[street][rank])
            values = np.asarray(table[cls][mapped[g]], dtype="<u2").copy()
            mask = np.zeros(52, dtype=bool)
            mask[board] = True
            values[mask[pairs[:, 0]] | mask[pairs[:, 1]]] = INVALID
            digest.update(values.tobytes())
        report[street] = {"boards": count, "sha256": digest.hexdigest()}
    assert len(PERMS) == 24
    return report


def lookup_report(bundle: Any, count: int, seed: int) -> dict[str, Any]:
    """For each tree, a SHA-256 over ``count`` seeded blueprint lookups.

    Each lookup draws, with ``SplitMix32(seed + tree index)``, a node
    (``next() % nodes``), then two hole cards and a board of the node's street
    as ``boards`` draws cards. It adds ``"<node>:<bucket>:<tokens>:"``, the
    info set's probability bytes from ``strategy.u8`` and a newline.
    """
    game = bundle.game
    strategy = bundle.strategy
    trees = []
    for d, tree in enumerate(game.trees):
        gen = SplitMix32(seed + d)
        digest = hashlib.sha256()
        nodes = len(tree)
        for _ in range(count):
            v = gen.next() % nodes
            cards: list[int] = []
            while len(cards) < 2 + (0, 3, 4, 5)[tree.street[v]]:
                c = gen.next() % 52
                if c not in cards:
                    cards.append(c)
            bucket = bundle.tables.bucket(cards[:2], cards[2:])
            tokens = tree.tokens[v]
            slot = game.slot(d, v, bucket)
            digest.update(f"{v}:{bucket}:{','.join(tokens)}:".encode())
            digest.update(np.asarray(strategy[slot : slot + len(tokens)], dtype=np.uint8).tobytes())
            digest.update(b"\n")
        trees.append({"depth": tree.depth, "nodes": nodes, "lookups": count, "sha256": digest.hexdigest()})
    return {"size": game.size, "trees": trees}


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
    dc = commands.add_parser("decisions", help="write heads-up hands of a bundle's blueprint on a generator of its own (P5.8)")
    dc.add_argument("bundle")
    dc.add_argument("--decisions", type=int, default=2_000)
    dc.add_argument("--seed", type=int, default=0)
    bk = commands.add_parser("buckets", help="print card-bucket digests as JSON")
    bk.add_argument("bundle")
    bk.add_argument("--tables", default=None, help="the original card tables, to check the bundle's against")
    bk.add_argument("--boards", type=int, default=200, help="sampled boards per street")
    bk.add_argument("--seed", type=int, default=0)
    lk = commands.add_parser("lookups", help="print blueprint lookup digests as JSON (P9.3)")
    lk.add_argument("bundle")
    lk.add_argument("--lookups", type=int, default=20_000, help="sampled lookups per tree")
    lk.add_argument("--seed", type=int, default=0)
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
    elif args.command == "decisions":
        write_decisions(sys.stdout, Path(args.bundle), args.decisions, args.seed)
    elif args.command == "buckets":
        if args.tables:
            from .cards import CardTables

            tables: Any = CardTables(args.tables)
        else:
            from .blueprint.bundle import ServingBundle

            tables = ServingBundle(args.bundle).tables
        json.dump(bucket_report(tables, args.boards, args.seed), sys.stdout, sort_keys=True, separators=(",", ":"))
        sys.stdout.write("\n")
    else:
        from .blueprint.bundle import ServingBundle

        report = lookup_report(ServingBundle(args.bundle), args.lookups, args.seed)
        json.dump(report, sys.stdout, sort_keys=True, separators=(",", ":"))
        sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
