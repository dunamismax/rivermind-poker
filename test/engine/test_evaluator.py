"""The engine's hand evaluator against Deuces (rule 10)."""

from __future__ import annotations

import hashlib
import random

import pytest

from rivermind.engine import cards
from rivermind.engine.evaluator import MAX_HIGH_CARD, describe, evaluate, rank_class

# What the Deuces evaluator scored for 4,000 hands drawn by random.Random(size):
# the SHA-256 of the ranks joined by commas, and the first three. Recorded from
# the legacy short-deck package's copy of Deuces (poker_ai.poker.evaluation) at
# 208832f, before P7.6 removed it; the engine matched it on every hand then.
DEUCES = {
    5: ("ac812b86db8ecc0d77aac8aea18626842a358d7adf182657b14735a984adba1f", [6251, 3617, 6431]),
    6: ("196333b5eed2ecc18955f7f7ee1ccc54e7eaa070a1f072f66e68bff5b053d9f9", [6511, 7043, 6625]),
    7: ("0ace3a5ac75b7615074d5e5da11f10ce54d2c18e0270303ba1ff4def9855756b", [7114, 6104, 3139]),
}


@pytest.mark.parametrize("size", [5, 6, 7])
def test_matches_deuces_on_random_hands(size: int) -> None:
    rng = random.Random(size)
    ranks = [evaluate(rng.sample(range(52), size)) for _ in range(4000)]
    digest, first = DEUCES[size]
    assert ranks[:3] == first
    assert hashlib.sha256(",".join(map(str, ranks)).encode()).hexdigest() == digest


def test_10_rule_example() -> None:
    board = cards("Ks Kh 7d 7c 2s")
    a = evaluate(cards("Ah 3d") + board)
    b = evaluate(cards("Qc Jc") + board)
    assert a < b and describe(a) == describe(b) == "Two Pair"
    assert evaluate(cards("Ac 4c") + board) == a


def test_extremes_and_classes() -> None:
    assert evaluate(cards("As Ks Qs Js Ts 2c 3d")) == 1
    assert evaluate(cards("7c 5d 4h 3s 2c")) == MAX_HIGH_CARD
    assert describe(evaluate(cards("5s 4h 3d 2c Ah 9c 9d"))) == "Straight"
    assert evaluate(cards("5s 4h 3d 2c Ah")) > evaluate(cards("6s 5h 4d 3c 2h"))
    assert [rank_class(v) for v in (1, 11, 167, 323, 1600, 1610, 2468, 3326, 6186)] == list(range(1, 10))
    with pytest.raises(ValueError):
        evaluate(cards("As Ks"))
