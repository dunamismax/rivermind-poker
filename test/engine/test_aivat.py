"""AIVAT for heads-up matches (P9.1): zero-mean corrections, unchanged play and an unbiased estimate."""

from __future__ import annotations

import random
from pathlib import Path

import numpy as np
import pytest

from rivermind.bots.aivat import CheckDown
from rivermind.bots.blueprint.bundle import synthetic_bundle
from rivermind.bots.match import Matchup, evaluate, play_block
from rivermind.engine import Action, HandConfig, apply, start_hand


@pytest.fixture(scope="module")
def bundle(tmp_path_factory: pytest.TempPathFactory) -> Path:
    path = tmp_path_factory.mktemp("aivat") / "syn"
    synthetic_bundle(path, seed=11)
    return path


def checked_to(street_cards: int, seed: int) -> tuple:
    """A hand checked down to a board of ``street_cards`` cards, and the deck it was dealt from."""
    deck = list(range(52))
    random.Random(seed).shuffle(deck)
    state = start_hand(HandConfig(50, 100), [10_000, 10_000], 0, deck=deck)
    state = apply(state, Action.call())
    while len(state.board) < street_cards:
        state = apply(state, Action.check())
    return state


@pytest.mark.parametrize("cards", [3, 4])
def test_the_chance_correction_has_expectation_zero(cards: int) -> None:
    """The check-down value before a card is exactly the mean of its values after every card that could come."""
    for seed in range(3):
        state = checked_to(cards, seed)
        values = CheckDown(state, np.random.default_rng(0))
        before = values.value(state, state.board)
        seen = set(state.board) | set(state.hole_cards[0]) | set(state.hole_cards[1])
        after = [values.value(state, (*state.board, c)) for c in range(52) if c not in seen]
        assert np.mean(after) == pytest.approx(before, abs=1e-9)


def test_a_fold_is_valued_at_its_result() -> None:
    state = start_hand(HandConfig(50, 100), [10_000, 10_000], 0, deck=list(range(52)))
    values = CheckDown(state, np.random.default_rng(0))
    folded = apply(apply(state, Action.raise_to(300)), Action.fold())
    assert values.value(folded, folded.board) == 100  # the button wins the big blind
    called = apply(apply(state, Action.raise_to(300)), Action.call())
    assert values.value(called, ()) == pytest.approx(values.equity(()) * 600 - 300)


def test_aivat_changes_no_hand(bundle: Path) -> None:
    plain = Matchup(f"bundle:{bundle}", "heuristic", deals=12, seed=4)
    with_aivat = Matchup(f"bundle:{bundle}", "heuristic", deals=12, seed=4, aivat=True)
    a, b = play_block(plain, 0, 12).summary(), play_block(with_aivat, 0, 12).summary()
    assert {k: v for k, v in b.items() if not k.startswith("aivat")} == a
    assert "aivat_bb_per_100" in b and "aivat_bb_per_100" not in a


def test_aivat_is_unbiased_where_the_value_is_known(bundle: Path) -> None:
    """A model against itself in duplicate is worth exactly zero; AIVAT finds that with a much narrower interval."""
    spec = f"bundle:{bundle}"
    r = play_block(Matchup(spec, spec, deals=400, seed=1, aivat=True), 0, 400).summary()
    lo, hi = r["aivat_ci95_bb_per_100"]
    assert lo < 0 < hi
    plain_lo, plain_hi = r["ci95_bb_per_100"]
    assert hi - lo < 0.8 * (plain_hi - plain_lo)
    assert r["aivat_variance_ratio"] < 0.65


def test_evaluate_reports_both(bundle: Path) -> None:
    report = evaluate(f"bundle:{bundle}", [("calling_station", 100)], deals=4, seed=0, aivat=True)
    assert "aivat" in report["game"]
    result = report["results"][0]
    assert {"bb_per_100", "aivat_bb_per_100", "aivat_ci95_bb_per_100", "aivat_variance_ratio"} <= result.keys()
    with pytest.raises(ValueError):
        evaluate(f"bundle:{bundle}", [("calling_station", 100)], deals=4, seed=0, aivat=True, seats=3)
