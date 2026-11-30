"""The simple bots (P2.7): legal play over fuzzed hands and sensible decisions."""

from __future__ import annotations

import random

import pytest

from rivermind.bots.policies import unbeatable
from rivermind.bots import CallingStationPolicy, HeuristicPolicy, MinBetPolicy, Policy, RandomPolicy, ShovePolicy, chen_score, hand_strength
from rivermind.engine import Action, ActionKind, LegalActions, Street, cards
from rivermind.engine.cards import rank
from rivermind.engine.fuzz import play_random_hand
from rivermind.engine.state import HandState
from rivermind.engine.view import seat_view

from .helpers import deal, play

BOTS = [RandomPolicy(), CallingStationPolicy(), HeuristicPolicy()]


def chooser(policy: Policy):  # type: ignore[no-untyped-def]
    def choose(state: HandState, legal: LegalActions, rng: random.Random) -> Action:
        return policy.act(seat_view(state, legal.seat), rng)

    return choose


@pytest.mark.parametrize("policy", BOTS, ids=lambda p: p.name)
def test_bot_plays_a_thousand_fuzzed_hands_legally(policy: Policy) -> None:
    rng = random.Random(f"bots:{policy.name}")
    kinds: set[ActionKind] = set()
    for i in range(1_000):
        state = play_random_hand(2 + i % 8, rng, choose=chooser(policy), check_illegal=False)
        kinds.update(a.kind for a in state.actions)
    if policy.name == "calling_station":
        assert kinds <= {ActionKind.CHECK, ActionKind.CALL}
    else:
        assert kinds == set(ActionKind)


def test_mixed_table_plays_legally() -> None:
    rng = random.Random("mixed")

    def choose(state: HandState, legal: LegalActions, r: random.Random) -> Action:
        return BOTS[legal.seat % 3].act(seat_view(state, legal.seat), r)

    for i in range(300):
        play_random_hand(2 + i % 8, rng, choose=choose)


def test_bot_refuses_when_not_to_act() -> None:
    state = deal([1_000, 1_000, 1_000], 0)
    with pytest.raises(ValueError):
        CallingStationPolicy().act(seat_view(state, 1), random.Random(0))


def test_chen_scores() -> None:
    expected = {"As Ad": 20, "Ks Kd": 16, "2s 2d": 5, "As Ks": 12, "Ah Kd": 10, "Jh Th": 9, "5h 4h": 6, "7c 2d": -1}
    for hole, score in expected.items():
        assert chen_score(cards(hole)) == score  # type: ignore[arg-type]


def test_hand_strength_bounds() -> None:
    assert hand_strength(cards("As Ks"), cards("Qs Js Ts")) == 1.0  # type: ignore[arg-type]
    weak = hand_strength(cards("7c 2d"), cards("As Kh 9s"))  # type: ignore[arg-type]
    assert weak < 0.2


def act(state: HandState) -> Action:
    return HeuristicPolicy().act(seat_view(state, state.to_act), random.Random(0))  # type: ignore[arg-type]


def test_heuristic_preflop() -> None:
    state = deal([10_000] * 6, 2, holes={5: "As Ad"})
    assert act(state) == Action.raise_to(250)
    assert act(deal([10_000] * 6, 2, holes={5: "7c 2d"})) == Action.fold()
    state = play(deal([10_000] * 6, 2, holes={0: "Kh Kd"}), "S5:r300")
    assert act(state) == Action.raise_to(900)
    state = play(deal([10_000] * 6, 2, holes={4: "7c 2d"}), "S5:c S0:c S1:c S2:c S3:c")
    assert act(state) == Action.check()


def test_heuristic_postflop() -> None:
    holes = {0: "As Ks", 1: "7c 2d"}
    state = play(deal([10_000, 10_000], 0, holes, board="Qs Js Ts 4h 3c"), "S0:c S1:k")
    assert act(state) == Action.check()  # S1 with seven high on a straight-flush board
    state = play(state, "S1:k")
    assert act(state).kind is ActionKind.BET  # S0 holds the nuts
    state = play(state, "S0:b200")
    assert act(state) == Action.fold()


def test_heuristic_calls_a_shove_with_what_it_would_raise() -> None:
    # Heads-up, the button shoves 100 big blinds: no raise is left (P6A.2).
    state = play(deal([10_000, 10_000], 0, holes={0: "7c 2d", 1: "As Ad"}), "S0:r10000")
    assert legal_of(state).raise_kind is None
    assert act(state) == Action.call()
    state = play(deal([10_000, 10_000], 0, holes={0: "7c 2d", 1: "Jh Jd"}), "S0:r10000")
    assert act(state) == Action.call()
    state = play(deal([10_000, 10_000], 0, holes={0: "7c 2d", 1: "8h 3d"}), "S0:r10000")
    assert act(state) == Action.fold()
    # After its own raise, a shove over it is called with what it would shove.
    state = play(deal([10_000, 10_000], 0, holes={0: "Kh Kd", 1: "7c 2d"}), "S0:r250 S1:r10000")
    assert act(state) == Action.call()


def legal_of(state: HandState) -> LegalActions:
    from rivermind.engine.state import legal_actions

    return legal_actions(state)


def test_heuristic_never_folds_aces_kings_a_check_or_the_nuts() -> None:
    """Over many fuzzed hands against the shove probe and others, RiverMind Easy never folds what it must not (P6A.2)."""
    rng = random.Random("heuristic folds")
    easy = HeuristicPolicy()
    shove = ShovePolicy()
    others: list[Policy] = [CallingStationPolicy(), MinBetPolicy(), RandomPolicy()]
    seen = {"premium_all_in": 0, "nuts_river": 0, "could_check": 0}
    hand = 0

    def choose(state: HandState, legal: LegalActions, r: random.Random) -> Action:
        if legal.seat % 2:
            # Every other hand the odd seats shove; otherwise they play on to the river.
            other = shove if hand % 2 else others[(legal.seat // 2) % len(others)]
            return other.act(seat_view(state, legal.seat), r)
        view = seat_view(state, legal.seat)
        action = easy.act(view, r)
        hole = view.hole_cards
        assert hole is not None
        folded = action.kind is ActionKind.FOLD
        if legal.can_check:
            seen["could_check"] += 1
            assert not folded, (hole, view.board)
        if view.street is Street.PREFLOP and rank(hole[0]) == rank(hole[1]) >= 11:
            seen["premium_all_in"] += legal.raise_kind is None
            assert not folded, hole
        if view.street is Street.RIVER and unbeatable(hole, view.board):
            seen["nuts_river"] += 1
            assert not folded, (hole, view.board)
        return action

    for hand in range(6_000):
        play_random_hand(2 + hand % 8, rng, choose=choose, check_illegal=False)
    assert seen["premium_all_in"] >= 50 and seen["could_check"] >= 1_000, seen


def test_heuristic_never_folds_the_best_hand_on_the_river() -> None:
    """On seeded boards, holding a hand nothing beats, it calls a river shove heads-up and three-handed (P6A.2)."""
    from rivermind.engine.evaluator import evaluate

    rng = random.Random("nuts")
    boards = [cards("As Ks Qs Js Ts"), cards("2c 2d 2h 2s 7c")]  # the board plays: a tie at best
    while len(boards) < 150:
        boards.append(tuple(rng.sample(range(52), 5)))
    for board in boards:
        rest = [c for c in range(52) if c not in board]
        pairs = [(a, b) for i, a in enumerate(rest) for b in rest[i + 1 :]]
        best = min(pairs, key=lambda p: evaluate(p + tuple(board)))
        assert unbeatable(best, tuple(board))
        spare = iter(p for p in pairs if not set(p) & set(best))
        other = next(spare)
        text = " ".join(cards_text(c) for c in board)
        state = deal([10_000, 10_000], 0, holes={0: cards_text(*best), 1: cards_text(*other)}, board=text)
        state = play(state, "S0:c S1:k S1:k S0:k S1:k S0:k S1:b9900")
        assert act(state).kind is not ActionKind.FOLD, (best, board)
        third = next(p for p in spare if not set(p) & set(other))
        holes = {0: cards_text(*best), 1: cards_text(*other), 2: cards_text(*third)}
        state = deal([10_000, 10_000, 10_000], 0, holes=holes, board=text)
        state = play(state, "S0:c S1:c S2:k S1:k S2:k S0:k S1:k S2:k S0:k S1:b9900 S2:c")
        assert act(state).kind is not ActionKind.FOLD, (best, board)


def cards_text(*cs: int) -> str:
    from rivermind.engine import cards_str

    return cards_str(cs)


def test_shove_probe() -> None:
    probe = ShovePolicy()
    state = deal([10_000, 10_000], 0)
    assert probe.act(seat_view(state, 0), random.Random(0)) == Action.raise_to(10_000)
    state = play(deal([10_000, 4_000], 0), "S0:r10000")
    assert probe.act(seat_view(state, 1), random.Random(0)) == Action.call()
