"""Serving bundles (P4B.6): read-back and the bots' differential reference; Rust exports them (P9.3c).

The TypeScript side is checked by ``pnpm bots:parity`` and
``web/src/lib/server/bots/bots.spec.ts``. These tests read a synthetic
bundle, so they need neither the real tables nor training.
"""

from __future__ import annotations

import io
import json
import random
from pathlib import Path

import numpy as np
import pytest

from rivermind.bots.blueprint.bundle import (
    BundleError,
    ServingBundle,
    synthetic_bundle,
)
from rivermind.bots.blueprint.policy import BlueprintPolicy
from rivermind.bots.differential import (
    lookup_report,
    write_blueprint,
    write_decisions,
    write_policies,
)
from rivermind.engine import Action, ActionKind, HandConfig, apply, start_hand
from rivermind.engine.history import hand_record, loads, replay_record
from rivermind.engine.view import seat_view


@pytest.fixture(scope="module")
def exported(tmp_path_factory: pytest.TempPathFactory) -> Path:
    path = tmp_path_factory.mktemp("bundle") / "bundle"
    synthetic_bundle(path, seed=0)
    return path


def test_the_lookup_digest_follows_the_layout(exported: Path) -> None:
    """``lookups`` (P9.3, for the Rust reader): a digest per tree, changed by any served byte."""
    path = exported
    bundle = ServingBundle(path)
    report = lookup_report(bundle, 50, 3)
    assert report["size"] == bundle.game.size
    assert [t["depth"] for t in report["trees"]] == [t.depth for t in bundle.game.trees]
    assert [t["nodes"] for t in report["trees"]] == [len(t) for t in bundle.game.trees]
    assert lookup_report(bundle, 50, 3) == report
    assert lookup_report(bundle, 50, 4) != report

    class Flipped:
        """The same bundle with every served byte changed."""

        game, tables = bundle.game, bundle.tables
        strategy = np.asarray(bundle.strategy) ^ np.uint8(1)

    flipped = lookup_report(Flipped, 50, 3)
    assert all(a["sha256"] != b["sha256"] for a, b in zip(flipped["trees"], report["trees"]))


def test_a_damaged_or_mismatched_bundle_is_refused(exported: Path, tmp_path: Path) -> None:
    path = exported
    with pytest.raises(BundleError, match="table set"):
        ServingBundle(path, table_set="0" * 64)
    copy = tmp_path / "copy"
    copy.mkdir()
    for f in path.iterdir():
        (copy / f.name).write_bytes(f.read_bytes())
    with (copy / "strategy.u8").open("r+b") as f:
        f.write(b"\x07")
    with pytest.raises(BundleError, match="strategy.u8"):
        ServingBundle(copy)


def test_the_bundle_plays_what_the_checkpoint_would_round_to(exported: Path) -> None:
    path = exported
    bot = BlueprintPolicy.from_bundle(path)
    state = start_hand(HandConfig(50, 100), [10_000, 10_000], 0, deck=list(range(52)))
    rng = random.Random(0)
    while not state.is_over:
        seat = state.to_act
        assert seat is not None
        action = bot.act(seat_view(state, seat), rng)
        if bot.last_probabilities is not None:
            assert sum(bot.last_probabilities) == pytest.approx(1)
        state = apply(state, action)
    assert bot.stats["decisions"] >= 2 and "lost" not in bot.stats


def test_the_blueprint_plays_its_tree_from_either_seat_on_the_button(exported: Path) -> None:
    path = exported
    bot = BlueprintPolicy.from_bundle(path)
    for stacks, button in (([10_000, 10_000], 1), ([None, 10_000, 10_000], 2), ([10_000, None, 10_000], 0)):
        state = start_hand(HandConfig(50, 100), stacks, button, deck=list(range(52)))
        assert state.to_act == button
        while not state.is_over:
            seat = state.to_act
            assert seat is not None
            state = apply(state, bot.act(seat_view(state, seat), random.Random(1)))
    assert "lost" not in bot.stats and bot.stats["trained"] + bot.stats["borrowed"] + bot.stats["untrained_node"] == bot.stats["decisions"]
    # The button acts first before the flop whichever seat it is in, and its open is the tree's.
    button_one = start_hand(HandConfig(50, 100), [10_000, 10_000], 1, deck=list(range(52)))
    assert bot.act(seat_view(button_one, 1), random.Random(0)) in (
        Action.fold(),
        Action.call(),
        Action.raise_to(250),
        Action.raise_to(400),
        Action.raise_to(10_000),
    )


def test_the_differential_reference_repeats_and_replays(tmp_path: Path) -> None:
    out, again = io.StringIO(), io.StringIO()
    write_policies(out, 5, [2, 6, 9], 3)
    write_policies(again, 5, [2, 6, 9], 3)
    assert out.getvalue() == again.getvalue()
    for line in out.getvalue().splitlines():
        meta, record = line.split("\t")
        assert len(json.loads(meta)["bots"]) in (2, 6, 9)
        assert json.dumps(hand_record(replay_record(loads(record))), separators=(",", ":"), sort_keys=True) == record
    synthetic_bundle(tmp_path / "syn", seed=2)
    hands = io.StringIO()
    assert write_blueprint(hands, tmp_path / "syn", 50, 0) > 0
    decisions = sum(len(json.loads(line.split("\t")[0])["probabilities"]) for line in hands.getvalue().splitlines())
    assert decisions >= 50


def test_the_decisions_reference_gives_the_blueprint_a_generator_of_its_own(tmp_path: Path) -> None:
    """``decisions`` (P5.8, for the Rust policy): the blueprint's draws depend only on its line's seed."""
    synthetic_bundle(tmp_path / "syn", seed=2)
    out, again = io.StringIO(), io.StringIO()
    assert write_decisions(out, tmp_path / "syn", 60, 4) > 0
    write_decisions(again, tmp_path / "syn", 60, 4)
    assert out.getvalue() == again.getvalue()
    policy = ServingBundle(tmp_path / "syn").policy()
    made = 0
    for line in out.getvalue().splitlines():
        meta_text, record_text = line.split("\t")
        meta = json.loads(meta_text)
        state = replay_record(loads(record_text))
        own = random.Random(int(meta["seed"]))
        policy.new_hand()
        # Replaying the opponents' recorded actions, the blueprint alone reproduces its own.
        step = start_hand(state.config, list(state.starting_stacks), state.button, deck=state.deck)
        probabilities = iter(meta["probabilities"])
        for record in state.actions:
            seat = step.to_act
            assert seat is not None
            action = Action(record.kind, record.to if record.kind in (ActionKind.BET, ActionKind.RAISE) else None)
            if meta["bots"][seat] == "blueprint":
                assert policy.act(seat_view(step, seat), own) == action
                assert policy.last_probabilities == next(probabilities)
                made += 1
            step = apply(step, action)
        assert next(probabilities, "done") == "done"
        assert dict(sorted(policy.stats.items())) == meta["stats"]
    assert made >= 60

