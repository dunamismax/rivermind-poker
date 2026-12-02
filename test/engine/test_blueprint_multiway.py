"""Trees and training for tables of more than two (P5.6, ``docs/bots.md``).

The multiway policy and the six-seat bundle are the Rust core's since P9.3c
(``multiway.rs``, ``bundle.rs``), whose tests pin what Python's deleted ones
played and read.
"""

from __future__ import annotations

import random
from pathlib import Path

import numpy as np
import pytest

from rivermind.bots.blueprint import Game, Settings, Trainer, compile_tree, info_set_key, latest_checkpoint, read_manifest
from rivermind.bots.blueprint.abstraction import abstract_actions, street_level
from rivermind.bots.blueprint.mccfr import Chunk, run_chunk
from rivermind.bots.blueprint.tree import FOLD, SHOWDOWN, Tree, tree_cache
from rivermind.engine import HandConfig, apply, legal_actions, start_hand

from .blueprint_helpers import deck_for
from .multiway_helpers import HU_TWIN, SIX, STRENGTHS, TINY, TINY_UNMERGED, StrengthDealer, tiny_game, tiny_tree

SIX_MAX = {
    50: (345_581, (79_677, 152_895, 254_203, 272_733), 15_179, "cc952203fb974367c81d7a97ce840458e279c1edb10ac75318b8a015c7383f59"),
    100: (654_597, (79_677, 273_876, 519_398, 584_447), 29_103, "2da67fafbe203a63044e0aa754c02ffdd3c6cf54a106e33449de8e344392b4e3"),
}
"""The ``6max-s1`` graphs of the design: decision nodes, widths, terminals and SHA-256."""


@pytest.fixture(scope="module")
def six() -> Tree:
    """The 50 big blind ``6max-s1`` graph: half a minute to compile where no cache file holds it."""
    return compile_tree(50, SIX)


def settings(**changes: object) -> Settings:
    base = dict(
        abstraction=TINY.name,
        depths=(20,),
        chunk_size=100,
        chunks_per_batch=4,
        discount_every=2_000,
        discount_until=8_000,
        prune_after=10**9,
        prune_threshold=-200_000,
        regret_floor=-220_000,
    )
    base.update(changes)
    return Settings(**base)  # type: ignore[arg-type]


def trainer(run: Path, s: Settings | None = None, workers: int = 1) -> Trainer:
    return Trainer(run, s or settings(), StrengthDealer(), game=tiny_game(), workers=workers)


def arrays(t: Trainer) -> tuple[bytes, bytes]:
    return np.asarray(t.regrets).tobytes(), t.strategy.tobytes()


# Trees


def test_the_six_seat_graph_matches_the_design(six: Tree) -> None:
    nodes, widths, terminals, sha = SIX_MAX[50]
    assert (len(six), six.width, len(six.terminal_kind), six.sha256) == (nodes, widths, terminals, sha)
    assert six.seats == 6 and six.merged and six.multiway
    assert [len(s) for s in six.starts] == [1, 1_936, 5_163, 6_172]
    # Seat 3 opens: it may fold, call the big blind, raise to 2.5 big blinds or move all-in.
    assert six.player[0] == 3 and six.tokens[0] == ("f", "c", "r0", "a")
    assert six.contribution[0] == 0 and six.live[0] == 0b111111
    # Folded round to the small blind, who completes; the big blind may check.
    v = six.node("ffffc")
    assert six.player[six.node("fff")] == 0 and six.player[six.node("ffff")] == 1
    assert six.player[v] == 2 and six.tokens[v][0] == "k"
    assert six.live[v] == 0b000110 and six.history_of(v) == "ffffc"


def test_the_deeper_six_seat_graph_matches_the_design() -> None:
    path = tree_cache(100, SIX)
    if path is None or not path.exists():
        pytest.skip("the 100 big blind graph is not cached; `rivermind-poker blueprint tree --abstraction 6max-s1` compiles it")
    tree = compile_tree(100, SIX)
    nodes, widths, terminals, sha = SIX_MAX[100]
    assert (len(tree), tree.width, len(tree.terminal_kind), tree.sha256) == (nodes, widths, terminals, sha)


def test_a_two_seat_tree_compiled_the_multiway_way_is_the_heads_up_tree() -> None:
    hu = compile_tree(50)
    twin = tiny_tree(HU_TWIN, 50)
    assert (twin.player, twin.street, twin.offset, twin.tokens, twin.width) == (hu.player, hu.street, hu.offset, hu.tokens, hu.width)
    assert [twin.history_of(v) for v in range(len(twin))] == hu.history
    for kids, others in zip(twin.children, hu.children):
        for c, o in zip(kids, others):
            assert (c < 0) == (o < 0)
            if c >= 0:
                assert c == o
                continue
            t, u = ~c, ~o
            each, pot, live = twin.terminal_value[t], twin.terminal_pot[t], twin.terminal_live[t]
            if hu.terminal_kind[u] == SHOWDOWN:
                assert twin.terminal_kind[t] == SHOWDOWN and each == hu.terminal_value[u] and pot == 2 * each and live == (0, 1)
            else:
                assert twin.terminal_kind[t] == FOLD and len(live) == 1
                assert (pot - each) * (1 if live[0] == 0 else -1) == hu.terminal_value[u]
    assert twin.sha256 != hu.sha256  # a multiway tree hashes different fields


def test_merging_keeps_every_line_of_the_betting() -> None:
    tree, graph = tiny_tree(TINY_UNMERGED), tiny_tree()
    assert len(graph) < len(tree) / 2 and not tree.merged and graph.merged

    def terminal(t: Tree, c: int) -> tuple[object, ...]:
        return (t.terminal_kind[~c], t.terminal_value[~c], t.terminal_pot[~c], t.terminal_live[~c])

    seen = 0
    stack = [(0, 0)]
    while stack:
        v, g = stack.pop()
        seen += 1
        fields = ("player", "street", "tokens", "contribution", "live", "folds", "measure", "spr")
        assert all(getattr(tree, f)[v] == getattr(graph, f)[g] for f in fields)
        assert graph.node(tree.history_of(v)) == g
        for c, k in zip(tree.children[v], graph.children[g]):
            if c < 0:
                assert k < 0 and terminal(tree, c) == terminal(graph, k)
            else:
                stack.append((c, k))
    assert seen == len(tree)
    assert info_set_key(graph, graph.node("r0fc/k"), 4) == f"test-3max|20|F|4|{graph.history_of(graph.node('r0fc/k'))}"
    with pytest.raises(KeyError):
        graph.node("r0x")


def test_the_graph_pays_what_the_engine_pays() -> None:
    """Random lines through the graph, played on the engine with real cards: every seat's result agrees."""
    graph = tiny_tree()
    stack = graph.stack
    rng = random.Random(11)
    showdowns = folds = 0
    for deal in range(400):
        state = start_hand(HandConfig(50, 100), [stack] * 3, 0, deck=deck_for(3, deal))
        v = 0
        lost_at_fold: dict[int, int] = {}
        while True:
            assert not state.is_over and state.to_act == graph.player[v]
            legal = legal_actions(state)
            options = abstract_actions(
                legal,
                street=state.street,
                level=street_level(state.actions, state.street),
                pot=state.pot,
                current_bet=state.current_bet,
                street_bets=state.street_bets,
                abstraction=TINY,
            )
            assert tuple(o.token for o in options) == graph.tokens[v]
            i = rng.randrange(len(options))
            if options[i].token == "f":
                lost_at_fold[graph.player[v]] = graph.contribution[v]
            state = apply(state, options[i].action)
            v = graph.children[v][i]
            if v < 0:
                break
        assert state.is_over and state.result is not None
        t = ~v
        won = [(f or 0) - stack for f in state.final_stacks]
        each, pot, live = graph.terminal_value[t], graph.terminal_pot[t], graph.terminal_live[t]
        assert pot == sum(state.contributions) and set(live) == {s for s in range(3) if not state.folded[s]}
        for seat, lost in lost_at_fold.items():
            assert won[seat] == -lost
        if graph.terminal_kind[t] == FOLD:
            folds += 1
            assert won[live[0]] == pot - each
        else:
            showdowns += 1
            winners = [s for s in live if won[s] > -each]
            for s in live:
                expected = pot / len(winners) - each if s in winners else -each
                assert abs(won[s] - expected) < 1  # the engine gives an odd chip to one seat
    assert showdowns > 50 and folds > 50


# Training


class TwinDealer(StrengthDealer):
    buckets = (STRENGTHS, 3, 3, 3)

    def deal_seats(self, rng: np.random.Generator, n: int, seats: int) -> tuple[np.ndarray, np.ndarray]:
        buckets = np.stack([rng.integers(0, b, (n, seats)) for b in self.buckets], axis=2).astype(np.int64)
        return buckets, rng.integers(0, 4, (n, seats)).astype(np.int64)


def test_the_multiway_walk_makes_the_heads_up_walks_updates() -> None:
    """On two seats and an unmerged tree, the same draws, regrets and sums as the heads-up walk."""
    dealer = TwinDealer()
    hu = Game((compile_tree(50),), dealer.buckets)
    twin = Game((tiny_tree(HU_TWIN, 50),), dealer.buckets)
    assert hu.size == twin.size and twin.trees[0].multiway and not hu.trees[0].multiway
    regrets = np.zeros(hu.size, dtype=np.int32)
    for k in range(5):
        chunk = Chunk(index=k, first=k * 300, size=300, seed=4, prune_after=600, prune_probability=0.9, prune_threshold=-3_000)
        a = run_chunk(hu, regrets, dealer, chunk)
        b = run_chunk(twin, regrets, dealer, chunk)
        for name in ("regret_slots", "regret_deltas", "strategy_slots", "strategy_deltas"):
            assert np.array_equal(getattr(a, name), getattr(b, name)), (k, name)
        assert a.nodes == b.nodes and len(a.regret_slots) > 1_000
        regrets[a.regret_slots] = np.clip(regrets[a.regret_slots] + 30 * a.regret_deltas, -10**6, 10**6).astype(np.int32)
    assert int(regrets.min()) < -3_000  # so the later chunks pruned


def test_a_multiway_run_does_not_depend_on_the_number_of_workers(tmp_path: Path) -> None:
    s = settings(prune_after=2_000, discount_every=800, discount_until=2_400, prune_threshold=-20_000, regret_floor=-22_000)
    with trainer(tmp_path / "one", s) as one:
        one.train(4_000)
    with trainer(tmp_path / "three", s, workers=3) as three:
        three.train(4_000)
    assert arrays(one) == arrays(three)
    a = read_manifest(latest_checkpoint(tmp_path / "one"))  # type: ignore[arg-type]
    b = read_manifest(latest_checkpoint(tmp_path / "three"))  # type: ignore[arg-type]
    assert a["files"] == b["files"] and a["game"]["trees"][0]["sha256"] == tiny_tree().sha256


def test_resuming_a_multiway_run_reproduces_an_uninterrupted_one(tmp_path: Path) -> None:
    s = settings(prune_after=2_000, discount_every=800, discount_until=2_400, prune_threshold=-20_000, regret_floor=-22_000)
    with trainer(tmp_path / "straight", s) as straight:
        straight.train(4_000)
    with trainer(tmp_path / "split", s) as first:
        first.train(1_500, checkpoint_every=800)
    with Trainer.resume(tmp_path / "split", StrengthDealer(), game=tiny_game(), workers=2) as resumed:
        assert resumed.iteration == 1_600
        resumed.train(4_000)
    assert arrays(resumed) == arrays(straight)


def test_multiway_training_learns_to_fold_weak_hands_and_keep_strong_ones(tmp_path: Path) -> None:
    with trainer(tmp_path / "run") as t:
        t.train(60_000)
        game = t.game
        tree = game.trees[0]

        def average(history: str, bucket: int) -> dict[str, float]:
            node = tree.node(history)
            slot = game.slot(0, node, bucket)
            sums = t.strategy[slot : slot + len(tree.tokens[node])]
            assert sums.sum() > 0
            return dict(zip(tree.tokens[node], (sums / sums.sum()).tolist()))

        # The button opens for 20 big blinds; the small blind folds its worst hands and never its best.
        assert average("a", 0)["f"] > 0.9 and average("a", STRENGTHS - 1)["f"] < 0.05
        # Facing nothing but the blinds, the best hand does not fold either.
        assert average("", STRENGTHS - 1)["f"] < 0.05
        touched = (np.asarray(t.regrets) != 0) | (t.strategy != 0)
        assert touched.mean() > 0.5
