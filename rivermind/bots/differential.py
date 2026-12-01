"""Reference outputs for the TypeScript bots' differential tests (P4B.6).

The Python bots are the reference. The commands write what the TypeScript
ports in ``web/src/lib/server/bots`` must reproduce:

``policies``
    Hands on the fuzz deals (``fuzz.random_config`` and ``random_stacks``)
    at 2 to 9 seats, every seat played by one of the random, calling-station,
    heuristic (RiverMind Easy) and min-bet bots. Each line is the hand's bots
    and the seed of the one ``random.Random`` they share, then the hand
    record. The checker plays the same deal with its bots and a generator
    seeded the same way, and its record must be byte-identical.
``blueprint``
    Heads-up hands of a serving bundle's blueprint against each of those
    bots and itself, at random stacks and blinds, until it has made
    ``--decisions`` decisions. Each line also lists the probabilities of
    every blueprint decision (``null`` where it had no data) and its
    statistics so far.
``decisions``
    Heads-up hands of a serving bundle's blueprint, dealt as ``blueprint``
    deals them, for the Rust policy (P5.8). The blueprint draws from a
    generator of its own, seeded with the line's ``seed`` and kept for the
    hand, and the other bots from another, so a checker can replay the
    opponents' recorded actions without playing them. Each line lists the
    blueprint's probabilities and statistics as ``blueprint`` does.
``medium``
    Heads-up hands of RiverMind Medium made from a serving bundle (P5.7)
    against each of the simple bots, the blueprint and itself, in the same
    form as ``blueprint``, with which bot Medium chose for each of its
    decisions (``strong``) and the blueprint's probabilities where it chose
    the blueprint. Made from a multiway bundle, the hands are at a table of
    its size with three or more dealt in, Medium in at least one seat and the
    simple bots, the blueprint or Medium in the others, as ``multiway`` deals
    them.
``multiway``
    Hands of a multiway bundle's blueprint at a table of its size with three
    or more dealt in, the blueprint in at least one seat and the simple bots
    or itself in the others, at random stacks and blinds, in the same form
    as ``blueprint``.
``chunks``
    The heads-up game as the Rust trainer reads it (``Game.training_document``),
    written to a file, then one line for each MCCFR chunk run from the given
    regrets: SHA-256s of its regret and strategy changes, which the Rust
    trainer's chunks must match byte for byte (P9.3b).
``train``
    A heads-up run trained by the Python trainer on one worker, then one line
    for each of its checkpoints with its files' SHA-256s, which the Rust
    trainer's checkpoints must match (P9.3b).
``nine``
    Hands of a nine-seat model (P5.6, option 1) at a table of nine with three
    or more dealt in, in the same form as ``multiway``; with ``--medium``,
    hands of RiverMind Medium made from it, as ``medium`` writes them.
``buckets``
    Card-bucket digests: every hole-card pair on a seeded sample of boards
    for each street, from the original card tables when ``--tables`` is
    given and otherwise from the bundle.
``lookups``
    Blueprint lookups for the Rust bundle reader (P9.3): for each tree of a
    bundle, a SHA-256 over seeded decisions, each a node, the bucket of
    hole cards on a board of that node's street, the node's action tokens
    and the served probability bytes of that info set.
``synthetic``
    Write a synthetic bundle (the real trees, random strategies and card
    tables) for checks that have no trained bundle, such as CI.

``pnpm bots:parity`` in ``web/`` runs them and checks the TypeScript side;
``cargo run --release --bin bundle-parity`` in ``crates/`` runs ``buckets``
and ``lookups`` and checks the Rust side, and ``policy-parity`` runs
``decisions``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
from collections.abc import Iterator, Mapping, Sequence
from pathlib import Path
from typing import Any, TextIO

import numpy as np

from rivermind.engine.fuzz import random_config, random_stacks
from rivermind.engine.history import dumps, hand_record
from rivermind.engine.state import HandConfig, HandState, apply, start_hand
from rivermind.engine.view import seat_view

from .cards.tables import INVALID, STREETS
from .cards.iso import PERMS, pair_cards, permuted_pairs, set_rank
from .policies import (
    CallingStationPolicy,
    HeuristicPolicy,
    MinBetPolicy,
    Policy,
    RandomPolicy,
    ShovePolicy,
)

def parse_seats(text: str) -> list[int]:
    if "-" in text:
        lo, hi = (int(x) for x in text.split("-"))
        return list(range(lo, hi + 1))
    return [int(x) for x in text.split(",")]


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


def play(state: HandState, seats: Sequence[str], bots: Mapping[str, Policy], rng: random.Random, on_act: Any = None) -> HandState:
    """Play a hand to the end, each seat's bot drawing from the one ``rng``."""
    steps = 0
    while not state.is_over:
        seat = state.to_act
        assert seat is not None
        policy = bots[seats[seat]]
        action = policy.act(seat_view(state, seat), rng)
        if on_act is not None:
            on_act(policy)
        state = apply(state, action)
        steps += 1
        if steps > MAX_ACTIONS:
            raise RuntimeError("the hand did not end")
    return state


def write_policies(out: TextIO, hands: int, seat_counts: Sequence[int], seed: int) -> int:
    bots = simple_bots()
    written = 0
    for num_seats in seat_counts:
        deals = random.Random(seed * 1_000 + num_seats)
        for _ in range(hands):
            config = random_config(deals)
            stacks = random_stacks(num_seats, config, deals)
            dealt = [s for s, stack in enumerate(stacks) if stack]
            button = deals.choice(dealt)
            deck = list(range(52))
            deals.shuffle(deck)
            seats = [deals.choice(SIMPLE) for _ in range(num_seats)]
            bot_seed = deals.getrandbits(64)
            final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed))
            out.write(f"{dumps({'bots': seats, 'seed': str(bot_seed)})}\t{dumps(hand_record(final))}\n")
            written += 1
    return written


def write_blueprint(out: TextIO, bundle_path: Path, decisions: int, seed: int) -> int:
    from .blueprint.bundle import ServingBundle

    bundle = ServingBundle(bundle_path)
    blueprint = bundle.policy()
    bots: dict[str, Policy] = {**simple_bots(), "blueprint": blueprint}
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
        bot_seed = deals.getrandbits(64)
        probabilities: list[list[float] | None] = []

        def record(policy: Policy, probabilities: list[list[float] | None] = probabilities) -> None:
            if policy is blueprint:
                probabilities.append(blueprint.last_probabilities)

        blueprint.new_hand()
        final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed), record)
        made += len(probabilities)
        hands += 1
        meta = {"bots": seats, "seed": str(bot_seed), "probabilities": probabilities, "stats": dict(sorted(blueprint.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(final))}\n")
    return hands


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


def write_medium(out: TextIO, bundle_path: Path, decisions: int, seed: int) -> int:
    """Heads-up hands of RiverMind Medium, until it has made ``decisions`` decisions."""
    from .blueprint.bundle import ServingBundle
    from .levels import medium

    bundle = ServingBundle(bundle_path)
    if bundle.game.seats != 2:
        return _write_medium_multiway(out, bundle, decisions, seed)
    mixed = medium(bundle.policy())
    blueprint = bundle.policy()
    bots: dict[str, Policy] = {**simple_bots(), "blueprint": blueprint, "medium": mixed}
    deals = random.Random(seed)
    made = 0
    hands = 0
    while made < decisions:
        opponent = deals.choice((*SIMPLE, "blueprint", "medium"))
        seats = ["medium", opponent] if deals.random() < 0.5 else [opponent, "medium"]
        config = HandConfig(50, 100) if deals.random() < 0.8 else HandConfig(*sorted((deals.randint(1, 200), deals.randint(1, 200))))
        big = config.big_blind
        stacks = [deals.randint(10 * big, 250 * big) for _ in range(2)]
        button = deals.randrange(2)
        deck = list(range(52))
        deals.shuffle(deck)
        bot_seed = deals.getrandbits(64)
        strong: list[bool | None] = []
        probabilities: list[list[float] | None] = []

        def record(policy: Policy, strong: list[bool | None] = strong, probabilities: list[list[float] | None] = probabilities) -> None:
            if policy is mixed:
                strong.append(mixed.last_strong)
                probabilities.append(mixed.strong.last_probabilities if mixed.last_strong else None)  # type: ignore[attr-defined]

        mixed.new_hand()
        blueprint.new_hand()
        final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed), record)
        made += len(strong)
        hands += 1
        meta = {"bots": seats, "seed": str(bot_seed), "strong": strong, "probabilities": probabilities, "stats": dict(sorted(mixed.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(final))}\n")
    return hands


def _multiway_deal(deals: random.Random, table: int, kinds: Sequence[str], main: str) -> tuple[HandConfig, list[int | None], list[str], int, list[int], int]:
    """A multiway deal: three or more dealt in at random stacks and blinds, ``main`` in at least one seat."""
    dealt = deals.randint(3, table)
    chosen = sorted(deals.sample(range(table), dealt))
    config = HandConfig(50, 100) if deals.random() < 0.8 else HandConfig(*sorted((deals.randint(1, 200), deals.randint(1, 200))))
    big = config.big_blind
    level = deals.random()
    stacks: list[int | None] = [None] * table
    for seat in chosen:
        # Mostly the depth classes' own stacks, where every action is on the graph; otherwise anything.
        stacks[seat] = 50 * big if level < 0.25 else 100 * big if level < 0.5 else deals.randint(5 * big, 250 * big)
    seats = [main] * table
    if deals.random() < 0.75:
        for seat in chosen:
            seats[seat] = deals.choice((*kinds, main, main))
        seats[deals.choice(chosen)] = main
    button = deals.choice(chosen)
    deck = list(range(52))
    deals.shuffle(deck)
    return config, stacks, seats, button, deck, deals.getrandbits(64)


def _write_medium_multiway(out: TextIO, bundle: Any, decisions: int, seed: int, *, make: Any = None, table: int | None = None) -> int:
    """Hands of RiverMind Medium made from a multiway bundle at its table, until it has made ``decisions`` decisions.

    ``make`` makes the model instead, at a table of ``table``: a nine-seat model's.
    """
    from .levels import medium

    make = make or bundle.policy
    table = table or bundle.game.seats
    mixed = medium(make())
    blueprint = make()
    bots: dict[str, Policy] = {**simple_bots(), "blueprint": blueprint, "medium": mixed}
    deals = random.Random(seed)
    made = 0
    hands = 0
    while made < decisions:
        config, stacks, seats, button, deck, bot_seed = _multiway_deal(deals, table, (*SIMPLE, "blueprint"), "medium")
        strong: list[bool | None] = []
        probabilities: list[list[float] | None] = []

        def record(policy: Policy, strong: list[bool | None] = strong, probabilities: list[list[float] | None] = probabilities) -> None:
            if policy is mixed:
                strong.append(mixed.last_strong)
                probabilities.append(mixed.strong.last_probabilities if mixed.last_strong else None)  # type: ignore[attr-defined]

        mixed.new_hand()
        blueprint.new_hand()
        final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed), record)
        made += len(strong)
        hands += 1
        meta = {"bots": seats, "seed": str(bot_seed), "strong": strong, "probabilities": probabilities, "stats": dict(sorted(mixed.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(final))}\n")
    return hands


def write_multiway(out: TextIO, bundle_path: Path, decisions: int, seed: int) -> int:
    """Hands of a multiway bundle's blueprint at its table, until it has made ``decisions`` decisions."""
    from .blueprint.bundle import ServingBundle

    bundle = ServingBundle(bundle_path)
    table = bundle.game.seats
    if table == 2:
        raise ValueError("this bundle is heads-up; use the blueprint command")
    blueprint = bundle.policy()
    bots: dict[str, Policy] = {**simple_bots(), "blueprint": blueprint}
    deals = random.Random(seed)
    made = 0
    hands = 0
    while made < decisions:
        config, stacks, seats, button, deck, bot_seed = _multiway_deal(deals, table, SIMPLE, "blueprint")
        probabilities: list[list[float] | None] = []

        def record(policy: Policy, probabilities: list[list[float] | None] = probabilities) -> None:
            if policy is blueprint:
                probabilities.append(blueprint.last_probabilities)

        blueprint.new_hand()
        final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed), record)
        made += len(probabilities)
        hands += 1
        meta = {"bots": seats, "seed": str(bot_seed), "probabilities": probabilities, "stats": dict(sorted(blueprint.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(final))}\n")
    return hands


def write_nine(out: TextIO, model: Path, decisions: int, seed: int, *, medium: bool = False) -> int:
    """Hands of a nine-seat model at a table of nine, until it has made ``decisions`` decisions; Medium made from it with ``medium``."""
    from .blueprint.nine import SEATS, load_policy

    if medium:
        return _write_medium_multiway(out, None, decisions, seed, make=lambda: load_policy(model), table=SEATS)
    blueprint = load_policy(model)
    bots: dict[str, Policy] = {**simple_bots(), "blueprint": blueprint}
    deals = random.Random(seed)
    made = 0
    hands = 0
    while made < decisions:
        config, stacks, seats, button, deck, bot_seed = _multiway_deal(deals, SEATS, SIMPLE, "blueprint")
        probabilities: list[list[float] | None] = []

        def record(policy: Policy, probabilities: list[list[float] | None] = probabilities) -> None:
            if policy is blueprint:
                probabilities.append(blueprint.last_probabilities)

        blueprint.new_hand()
        final = play(start_hand(config, stacks, button, deck=deck), seats, bots, random.Random(bot_seed), record)
        made += len(probabilities)
        hands += 1
        meta = {"bots": seats, "seed": str(bot_seed), "probabilities": probabilities, "stats": dict(sorted(blueprint.stats.items()))}
        out.write(f"{json.dumps(meta, separators=(',', ':'), sort_keys=True)}\t{dumps(hand_record(final))}\n")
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
    from .cards.tables import FORMAT, KIND, file_hashes
    from .cards.iso import PERMS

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
    pol = commands.add_parser("policies", help="write bot hands on fuzz deals")
    pol.add_argument("--hands", type=int, default=250, help="hands per seat count")
    pol.add_argument("--seats", default="2-9")
    pol.add_argument("--seed", type=int, default=0)
    bp = commands.add_parser("blueprint", help="write heads-up hands of a bundle's blueprint")
    bp.add_argument("bundle")
    bp.add_argument("--decisions", type=int, default=2_000)
    bp.add_argument("--seed", type=int, default=0)
    dc = commands.add_parser("decisions", help="write heads-up hands of a bundle's blueprint on a generator of its own (P5.8)")
    dc.add_argument("bundle")
    dc.add_argument("--decisions", type=int, default=2_000)
    dc.add_argument("--seed", type=int, default=0)
    md = commands.add_parser("medium", help="write hands of RiverMind Medium made from a bundle, heads-up or at a multiway bundle's table")
    md.add_argument("bundle")
    md.add_argument("--decisions", type=int, default=2_000)
    md.add_argument("--seed", type=int, default=0)
    mw = commands.add_parser("multiway", help="write hands of a multiway bundle's blueprint at its table")
    mw.add_argument("bundle")
    mw.add_argument("--decisions", type=int, default=2_000)
    mw.add_argument("--seed", type=int, default=0)
    nn = commands.add_parser("nine", help="write hands of a nine-seat model at a table of nine")
    nn.add_argument("model")
    nn.add_argument("--decisions", type=int, default=2_000)
    nn.add_argument("--seed", type=int, default=0)
    nn.add_argument("--medium", action="store_true", help="RiverMind Medium made from the model")
    sn = commands.add_parser("synthetic-nine", help="write a synthetic nine-seat bundle on a six-seat bundle")
    sn.add_argument("out")
    sn.add_argument("bundle")
    sn.add_argument("--seed", type=int, default=0)
    bk = commands.add_parser("buckets", help="print card-bucket digests as JSON")
    bk.add_argument("bundle")
    bk.add_argument("--tables", default=None, help="the original card tables, to check the bundle's against")
    bk.add_argument("--boards", type=int, default=200, help="sampled boards per street")
    bk.add_argument("--seed", type=int, default=0)
    lk = commands.add_parser("lookups", help="print blueprint lookup digests as JSON (P9.3)")
    lk.add_argument("bundle")
    lk.add_argument("--lookups", type=int, default=20_000, help="sampled lookups per tree")
    lk.add_argument("--seed", type=int, default=0)
    syn = commands.add_parser("synthetic", help="write a synthetic serving bundle")
    syn.add_argument("out")
    syn.add_argument("--seed", type=int, default=0)
    syn.add_argument("--abstraction", default="hu-m1")
    syn.add_argument("--depths", default="50,100", help="depth classes, such as 50 for a quicker six-seat bundle")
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
    elif args.command == "policies":
        write_policies(sys.stdout, args.hands, parse_seats(args.seats), args.seed)
    elif args.command == "blueprint":
        write_blueprint(sys.stdout, Path(args.bundle), args.decisions, args.seed)
    elif args.command == "decisions":
        write_decisions(sys.stdout, Path(args.bundle), args.decisions, args.seed)
    elif args.command == "medium":
        write_medium(sys.stdout, Path(args.bundle), args.decisions, args.seed)
    elif args.command == "multiway":
        write_multiway(sys.stdout, Path(args.bundle), args.decisions, args.seed)
    elif args.command == "nine":
        write_nine(sys.stdout, Path(args.model), args.decisions, args.seed, medium=args.medium)
    elif args.command == "synthetic-nine":
        from .blueprint.nine import synthetic

        synthetic(args.out, args.bundle, seed=args.seed)
    elif args.command == "buckets":
        if args.tables:
            from .cards import CardTables

            tables: Any = CardTables(args.tables)
        else:
            from .blueprint.bundle import ServingBundle

            tables = ServingBundle(args.bundle).tables
        json.dump(bucket_report(tables, args.boards, args.seed), sys.stdout, sort_keys=True, separators=(",", ":"))
        sys.stdout.write("\n")
    elif args.command == "lookups":
        from .blueprint.bundle import ServingBundle

        report = lookup_report(ServingBundle(args.bundle), args.lookups, args.seed)
        json.dump(report, sys.stdout, sort_keys=True, separators=(",", ":"))
        sys.stdout.write("\n")
    else:
        from .blueprint.bundle import synthetic_bundle

        synthetic_bundle(args.out, seed=args.seed, abstraction=args.abstraction, depths=tuple(int(d) for d in args.depths.split(",")))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
