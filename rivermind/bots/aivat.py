"""AIVAT for heads-up duplicate matches (P9.1, ``docs/bots.md``).

AIVAT (Burch et al., 2018) lowers the variance of a match's result without
biasing it. From each hand's winnings it subtracts correction terms that
have expectation zero: at every chance event, the value after it less the
value expected over every way it could have fallen; at every decision of a
player whose strategy is known, the value after the action taken less the
value expected over that player's strategy. Any value function keeps the
estimate unbiased; a good one removes much of the luck.

Here the value function is the **check-down value** for the seat on the
button, with both hands known: its showdown equity on the board so far,
times the pot once the bets are matched, less its own matched chips; a fold
is the hand's real result. The equity is exact from the flop on and
estimated from random boards before it, which leaves the corrections'
expectation zero, since the estimate is unbiased. Chance events are the
flop, turn and river cards, including a board run out after an all-in.
The deal itself is left to the duplicate format, which plays each deal with
the seats swapped.

Decisions are corrected only with ``correct_actions``, and only for a
blueprint (``PolicyModel`` reads its probabilities). Measured on 4,000 deals
of the heads-up champion's served bundle (2026-12-01), the chance
corrections alone kept 66% of the variance against the previous champion
and 63% against RiverMind Easy; with the blueprints' decisions corrected
too, 95% and 58%. A check-down value takes every raise as called, which is
far from what follows when the other bot folds often, so the decision
corrections are off by default until a better value function is built.
"""

from __future__ import annotations

import random
from collections.abc import Sequence

import numpy as np

from rivermind.bots.cards.iso import pair_index
from rivermind.engine import Action, HandConfig, HandState, apply, start_hand
from rivermind.engine.view import seat_view

from .blueprint.lbr import SAMPLES, PolicyModel, Showdowns
from .policies import Policy


class CheckDown:
    """The button's check-down value in one hand, both hands known."""

    def __init__(self, state: HandState, rng: np.random.Generator, samples: int = SAMPLES) -> None:
        hole0, hole1 = state.hole_cards
        assert hole0 is not None and hole1 is not None
        self.hole0 = hole0
        self.other = np.zeros(1326)
        self.other[pair_index(*hole1)] = 1.0
        self.rng = rng
        self.samples = samples
        self.start = state.starting_stacks
        self._equity: dict[tuple[int, ...], float] = {}

    def equity(self, board: tuple[int, ...]) -> float:
        found = self._equity.get(board)
        if found is None:
            found = self._equity[board] = Showdowns(self.hole0, board, self.other > 0, self.rng, self.samples).equity(self.other)
        return found

    def value(self, state: HandState, board: tuple[int, ...]) -> float:
        """Seat 0's value of ``state`` with its equity on ``board``: the real result after a fold, otherwise the matched pot's share."""
        result = state.result
        if result is not None and not result.showdown:
            return float((state.final_stacks[0] or 0) - (self.start[0] or 0))
        top = max(state.contributions)
        m0 = min(top, self.start[0] or 0)
        m1 = min(top, self.start[1] or 0)
        matched = min(m0, m1)
        return self.equity(board) * 2 * matched - matched


def play_hand(
    policies: Sequence[Policy],
    rngs: Sequence[random.Random],
    deck: Sequence[int],
    stack: int,
    config: HandConfig,
    models: Sequence[PolicyModel | None],
    cards_rng: np.random.Generator,
    samples: int = SAMPLES,
    correct_actions: bool = False,
) -> tuple[int, int, bool, float]:
    """``match.play_hand`` with AIVAT: each seat's winnings, whether it reached showdown, and seat 0's corrected winnings.

    ``models`` are the seats' blueprints, for ``correct_actions``; they are
    asked for their probabilities only then, and never change a hand.
    """
    for policy in policies:
        if hasattr(policy, "new_hand"):
            policy.new_hand()
    state = start_hand(config, [stack, stack], 0, deck=deck)
    values = CheckDown(state, cards_rng, samples)
    correction = 0.0
    while not state.is_over:
        seat = state.to_act
        assert seat is not None
        view = seat_view(state, seat)
        model = models[seat]
        known: list[tuple[Action, float]] | None = None
        if model is None or not correct_actions:
            action = policies[seat].act(view, rngs[seat])
        else:
            action, probs = model.act(view, rngs[seat])
            if probs is not None:
                matrix, actions = probs
                row = matrix[pair_index(*view.hole_cards)]  # type: ignore[misc]
                known = list(zip(actions, (float(p) for p in row)))
        after = apply(state, action)
        if known is not None:
            expected = sum(p * values.value(apply(state, a), state.board) for a, p in known if p > 0)
            correction += values.value(after, state.board) - expected
        if after.board != state.board or (after.result is not None and after.result.showdown):
            # Chance: the cards just dealt, against every way they could have fallen.
            if after.result is not None:
                actual = float((after.final_stacks[0] or 0) - stack)
            else:
                actual = values.value(after, after.board)
            correction += actual - values.value(after, state.board)
        state = after
    final = state.final_stacks
    assert state.result is not None
    w0 = (final[0] or 0) - stack
    return w0, (final[1] or 0) - stack, state.result.showdown, w0 - correction


__all__ = ["CheckDown", "play_hand"]
