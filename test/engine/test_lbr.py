"""Local best response (P9.1): the bound on Leduc hold'em, the card arithmetic and the heads-up runner."""

from __future__ import annotations

import itertools
import json
import random
from pathlib import Path

import numpy as np
import pytest
from click.testing import CliRunner

from rivermind.bots.blueprint.bundle import ServingBundle, synthetic_bundle
from rivermind.bots.blueprint.lbr import (
    LbrSettings,
    LocalBestResponse,
    PolicyModel,
    Showdowns,
    all_buckets,
    choose,
    equity,
    lbr_report,
    play_block,
    run_lbr,
)
from rivermind.bots.cards.iso import pair_cards
from rivermind.bots.cards.ranks import rank7, rank_grid
from rivermind.cli import cli
from rivermind.engine import HandConfig, apply, start_hand
from rivermind.engine.evaluator import evaluate
from rivermind.engine.view import seat_view

# Leduc hold'em: six cards (two each of jack, queen and king), an ante of one
# chip each, a bet of two in the first round and four in the second, at most
# two bets a round, one private card each and one public card between the
# rounds. A pair with the public card wins, otherwise the higher card; a tie
# splits. Seat 0 acts first in both rounds.

CARDS = range(6)
BETS = (2, 4)


def rank(card: int) -> int:
    return card // 2


def round_over(actions: str) -> bool:
    return actions in ("cc",) or (len(actions) >= 2 and actions[-1] == "c" and "r" in actions)


def legal(actions: str) -> list[str]:
    raised = actions.count("r")
    facing = bool(actions) and actions[-1] == "r"
    out = ["f"] if facing else []
    out.append("c")
    if raised < 2:
        out.append("r")
    return out


def contributions(rounds: tuple[str, ...]) -> list[int]:
    put = [1, 1]
    for r, actions in enumerate(rounds):
        bet = [0, 0]
        for i, a in enumerate(actions):
            seat = i % 2
            if a == "c":
                bet[seat] = max(bet)
            elif a == "r":
                bet[seat] = max(bet) + BETS[r]
        put = [put[0] + bet[0], put[1] + bet[1]]
    return put


def showdown(mine: int, theirs: int, public: int) -> float:
    """+1 when ``mine`` wins, -1 when it loses, 0 on a tie."""
    a, b, p = rank(mine), rank(theirs), rank(public)
    if a == p and b != p:
        return 1
    if b == p and a != p:
        return -1
    return float(np.sign(a - b))


def random_policy(seed: int) -> dict[tuple[int, int, tuple[str, ...]], dict[str, float]]:
    """A strategy for every info set of either seat: by private rank, public rank (-1 before it shows) and the betting."""
    rng = np.random.default_rng(seed)
    out = {}

    def visit(rounds: tuple[str, ...]) -> None:
        actions = rounds[-1]
        if actions.endswith("f"):
            return
        if round_over(actions):
            if len(rounds) == 2:
                return
            visit((*rounds, ""))
            return
        options = legal(actions)
        for private in range(3):
            for public in ([-1] if len(rounds) == 1 else range(3)):
                p = rng.dirichlet(np.ones(len(options)) * 0.7)
                out[private, public, rounds] = dict(zip(options, p))
        for a in options:
            visit((*rounds[:-1], actions + a))

    visit(("",))
    return out


def value(seat: int, policy: dict, responder: str) -> float:
    """``seat``'s expected winnings against ``policy`` in the other seat, playing a best response or LBR."""

    def to_act(rounds: tuple[str, ...]) -> int:
        return len(rounds[-1]) % 2

    def payoff(rounds: tuple[str, ...], mine: int, theirs: int, public: int | None) -> float:
        put = contributions(rounds)
        actions = rounds[-1]
        if actions.endswith("f"):
            folder = (len(actions) - 1) % 2
            return -put[seat] if folder == seat else put[1 - seat]
        assert public is not None
        s = showdown(mine, theirs, public)
        return s * put[1 - seat] if s > 0 else s * put[seat] if s < 0 else 0.0

    def equity_of(mine: int, w: np.ndarray, public: int | None) -> float:
        won = total = 0.0
        for o in CARDS:
            if w[o] == 0:
                continue
            if public is not None:
                won += w[o] * (showdown(mine, o, public) + 1) / 2
                total += w[o]
                continue
            for p in CARDS:
                if p not in (mine, o):
                    won += w[o] / 4 * (showdown(mine, o, p) + 1) / 2
                    total += w[o] / 4
        return won / total

    def walk(rounds: tuple[str, ...], mine: int, public: int | None, w: np.ndarray) -> float:
        actions = rounds[-1]
        if actions.endswith("f") or (round_over(actions) and len(rounds) == 2):
            return sum(w[o] * payoff(rounds, mine, o, public) for o in CARDS if w[o])
        if round_over(actions):
            total = 0.0
            for p in CARDS:
                if p == mine:
                    continue
                chance = np.array([0.0 if o in (mine, p) else 0.25 for o in CARDS])
                total += walk((*rounds, ""), mine, p, w * chance)
            return total
        options = legal(actions)
        public_rank = -1 if public is None else rank(public)
        if to_act(rounds) != seat:
            total = 0.0
            for a in options:
                probs = np.array([policy[rank(o), public_rank, rounds][a] for o in CARDS])
                total += walk((*rounds[:-1], actions + a), mine, public, w * probs)
            return total
        values = {a: walk((*rounds[:-1], actions + a), mine, public, w) for a in options}
        if responder == "best":
            return max(values.values())
        if w.sum() == 0:
            return values["c"]
        put = contributions(rounds)
        pot = put[0] + put[1]
        call = max(put) - put[seat]
        wp = equity_of(mine, w, public)
        raises = []
        if "r" in options:
            after = (*rounds[:-1], actions + "r")
            fold = np.array([policy[rank(o), public_rank, after].get("f", 0.0) for o in CARDS])
            fp = float(fold @ w) / float(w.sum())
            stay = w * (1 - fold)
            wc = equity_of(mine, stay, public) if stay.sum() > 0 else wp
            raises.append((BETS[len(rounds) - 1], fp, wc))
        choice = choose(wp, pot, call, raises, can_fold="f" in options)
        return values["f" if choice < 0 else "c" if choice == 0 else "r"]

    total = 0.0
    for mine in CARDS:
        w = np.array([0.0 if o == mine else 1 / 5 for o in CARDS])
        total += walk(("",), mine, None, w) / 6
    return total


def test_lbr_never_beats_the_best_response_on_leduc(record_property: pytest.FixtureRequest) -> None:
    found = []
    for seed in range(12):
        policy = random_policy(seed)
        for seat in (0, 1):
            best = value(seat, policy, "best")
            local = value(seat, policy, "lbr")
            found.append((seed, seat, round(float(best), 4), round(float(local), 4)))
            assert local <= best + 1e-9
    record_property("leduc_best_vs_lbr", found)  # type: ignore[operator]
    # LBR is a real exploiter, not a bound met by playing badly: against random strategies it wins.
    assert all(local > 0 for *_, local in found)
    print("seed, seat, best response, LBR:", found)


def test_leduc_best_response_against_an_always_calling_policy() -> None:
    # Against a policy that always checks or calls, each round's raise adds to the pot on its own,
    # so raising with better than even chances, round by round, is the best response: LBR finds it.
    policy = {key: {a: float(a == "c") for a in probs} for key, probs in random_policy(0).items()}
    assert value(0, policy, "lbr") == pytest.approx(value(0, policy, "best"))
    assert value(1, policy, "lbr") == pytest.approx(value(1, policy, "best"))


def test_choose() -> None:
    # A sure winner raises when the raise is called; a sure loser facing a bet folds; checking is never folded.
    assert choose(1.0, 100, 0, [(50, 0.0, 1.0), (100, 0.0, 1.0)], can_fold=False) == 2
    assert choose(0.0, 100, 50, [(100, 0.0, 0.0)], can_fold=True) == -1
    assert choose(0.0, 100, 0, [(100, 0.0, 0.0)], can_fold=False) == 0
    # A pure bluff pays when enough of the range folds: 0.6 × 100 > 0.4 × 100.
    assert choose(0.0, 100, 0, [(100, 0.6, 0.0)], can_fold=False) == 1
    assert choose(0.0, 100, 0, [(100, 0.4, 0.0)], can_fold=False) == 0


def test_rank7_matches_the_engine() -> None:
    rng = random.Random(7)
    hands = [rng.sample(range(52), 7) for _ in range(30_000)]
    # Flush-heavy hands too: five or more of one suit.
    for _ in range(5_000):
        suited = rng.sample(range(0, 52, 4), rng.choice([5, 6, 7]))
        rest = rng.sample([c for c in range(52) if c % 4 and c not in suited], 7 - len(suited))
        hands.append(suited + rest)
    got = rank7(np.array(hands))
    assert got.tolist() == [evaluate(h) for h in hands]
    # The grid of pairs against boards, suited boards among them.
    pairs = pair_cards()[rng.sample(range(1326), 300)]
    boards = np.array([rng.sample(range(52), 5) for _ in range(40)] + [rng.sample(range(0, 52, 4), 3) + rng.sample(range(1, 52, 4), 2) for _ in range(40)])
    grid = rank_grid(pairs, boards)
    for i, board in enumerate(boards.tolist()):
        for j, (a, b) in enumerate(pairs.tolist()):
            if a not in board and b not in board:
                assert grid[i, j] == evaluate((a, b, *board))


def test_equity_matches_brute_force_on_the_river_and_turn() -> None:
    rng = random.Random(3)
    gen = np.random.default_rng(0)
    pairs = pair_cards()
    for street in (5, 4):
        cards = rng.sample(range(52), 2 + street)
        hole, board = tuple(cards[:2]), tuple(cards[2:])
        weights = np.array([0.0 if set(p) & set(cards) else gen.random() for p in pairs.tolist()])
        won = total = 0.0
        unseen = [c for c in range(52) if c not in cards]
        for i in np.flatnonzero(weights):
            a, b = pairs[i].tolist()
            for extra in itertools.combinations([c for c in unseen if c not in (a, b)], 5 - street):
                full = (*board, *extra)
                mine, theirs = evaluate((*hole, *full)), evaluate((a, b, *full))
                won += weights[i] * (1 if mine < theirs else 0.5 if mine == theirs else 0)
                total += weights[i]
        assert equity(hole, board, weights, gen) == pytest.approx(won / total, abs=1e-12)
        # The same showdowns weigh any part of the range.
        half = weights * (np.arange(len(weights)) % 2)
        shown = Showdowns(hole, board, weights > 0, gen)
        assert shown.equity(half) == pytest.approx(equity(hole, board, half, gen), abs=1e-12)


@pytest.fixture(scope="module")
def bundle(tmp_path_factory: pytest.TempPathFactory) -> Path:
    path = tmp_path_factory.mktemp("lbr") / "syn"
    synthetic_bundle(path, seed=5)
    return path


def test_all_buckets_and_the_model_match_the_policy(bundle: Path) -> None:
    policy = ServingBundle(bundle).policy()
    model = PolicyModel(policy)
    rng = random.Random(1)
    pairs = pair_cards().tolist()
    for _ in range(12):
        cards = rng.sample(range(52), 2 + rng.choice([0, 3, 4, 5]))
        board = tuple(cards[2:])
        found = all_buckets(policy.tables, board)
        for i in rng.sample(range(1326), 60):
            a, b = pairs[i]
            if a in board or b in board:
                assert found[i] == -1
            else:
                assert found[i] == policy.tables.bucket((a, b), board)
    tree = policy.game.trees[1]
    for node in rng.sample(range(len(tree)), 40):
        matrix = model.matrix(1, node)
        for bucket in rng.sample(range(policy.game.buckets[tree.street[node]]), 5):
            want = policy._strategy_at(1, node, bucket)
            if want is None:
                assert matrix is None
            else:
                assert matrix is not None
                np.testing.assert_allclose(matrix[bucket], want)


def test_the_range_holds_the_policys_own_probabilities(bundle: Path) -> None:
    """Every action the policy takes is read back from the model with the probability the policy gave it."""
    policy = ServingBundle(bundle).policy()
    lbr = LocalBestResponse(policy, LbrSettings())
    model = lbr.model
    checked = 0
    for deal in range(30):
        deck = list(range(52))
        random.Random(deal).shuffle(deck)
        state = start_hand(HandConfig(50, 100), [10_000, 10_000], 0, deck=deck)
        rng, probe = random.Random(deal), random.Random(-deal)
        policy.new_hand()
        while not state.is_over:
            seat = state.to_act
            assert seat is not None
            if seat == 0:
                seen = set(state.hole_cards[0] or ()) | set(state.board)
                weights = np.array([0.0 if seen & set(p) else 1.0 for p in pair_cards().tolist()])
                state = apply(state, lbr.act(state, 0, weights, probe, np.random.default_rng(deal)))
                continue
            view = seat_view(state, 1)
            action, probs = model.act(view, rng)
            if policy.last_probabilities is not None:
                assert probs is not None
                matrix, actions = probs
                own = pair_cards().tolist().index(sorted(view.hole_cards))
                np.testing.assert_allclose(matrix[own], policy.last_probabilities)
                assert matrix[own][[i for i, a in enumerate(actions) if a == action]].sum() > 0
                checked += 1
            state = apply(state, action)
    assert checked > 30
    assert "range_emptied" not in lbr.stats


def test_runs_are_reproducible_and_the_report_is_whole(bundle: Path) -> None:
    settings = LbrSettings(deals=6, seed=2, samples=200)
    one = play_block(f"bundle:{bundle}", settings, 0, 6)
    two = run_lbr(f"bundle:{bundle}", settings)
    assert one.summary() == two.summary()
    assert one.deals == 6 and sum(one.lbr.values()) > 0
    report = lbr_report(f"bundle:{bundle}", settings, one)
    assert report["kind"] == "rivermind-lbr" and report["policy"]["spec"] == "bundle"
    assert report["result"]["hands"] == 12


def test_lbr_command_writes_a_report(bundle: Path, tmp_path: Path) -> None:
    out = tmp_path / "evals"
    result = CliRunner().invoke(
        cli,
        ["blueprint", "lbr", str(bundle), "--name", "syn-lbr", "--out", str(out), "--deals", "3", "--samples", "100", "--workers", "1", "--size", "3/4"],
    )
    assert result.exit_code == 0, result.output
    report = json.loads((out / "syn-lbr.json").read_text())
    assert report["settings"]["sizes"] == ["3/4"]
    assert "--size 3/4" in report["command"]
    assert "# LBR: syn-lbr" in (out / "syn-lbr.md").read_text()
