"""Seven-card hand ranks for many hands at once, with numpy (P9.1, ``docs/bots.md``).

The engine's ``evaluate`` ranks one hand at a time. Local best response
(``blueprint/lbr.py``) needs the equity of one hand against a range of up
to 1,326 on every runout, which is a million hands a decision, so this
module ranks whole arrays of seven-card hands. Its ranks are the engine's
exactly (1 is a royal flush, 7,462 the worst high card); a test checks it.

Without a flush, a seven-card hand's rank depends only on its multiset of
ranks. Each rank has a weight (``WEIGHTS``) such that the 49,205 multisets
of seven ranks, none more than four times, all have different sums, at most
7,825,759; a table that long gives each sum's rank. With five or more cards
of one suit, the hand is ranked on that suit's cards alone, since a
seven-card hand holding a flush cannot also hold four of a kind or a full
house; a 13-bit mask of the suited ranks indexes that table.

Both keys add up card by card, so ``rank_grid`` ranks every pair of hole
cards against every board from the pairs' and the boards' own sums,
without building the seven-card hands.
"""

from __future__ import annotations

import itertools
from functools import lru_cache

import numpy as np

from rivermind.engine.evaluator import _FLUSH, MAX_HIGH_CARD, PRIMES, _best_unsuited

WEIGHTS = np.array([0, 1, 5, 22, 98, 453, 2031, 8698, 22854, 83661, 262349, 636345, 1479181], dtype=np.int64)
"""Rank weights whose sums tell every seven-rank multiset apart (checked when the tables are built)."""
NO_FLUSH = MAX_HIGH_CARD + 1


@lru_cache(maxsize=1)
def _tables() -> tuple[np.ndarray, np.ndarray]:
    """The rank of every unsuited weight sum, and the best flush rank for every 13-bit suit mask."""
    sums = []
    values = []
    for combo in itertools.combinations_with_replacement(range(13), 7):
        if max(combo.count(r) for r in set(combo)) > 4:
            continue
        sums.append(int(WEIGHTS[list(combo)].sum()))
        values.append(_best_unsuited([PRIMES[r] for r in combo]))
    if len(set(sums)) != len(sums):
        raise AssertionError("the rank weights do not tell every multiset apart")
    unsuited = np.full(max(sums) + 1, NO_FLUSH, dtype=np.int16)
    unsuited[sums] = values
    flush = np.full(1 << 13, NO_FLUSH, dtype=np.int16)
    for mask in range(1 << 13):
        ranks = [r for r in range(13) if mask >> r & 1]
        if len(ranks) >= 5:
            flush[mask] = min(_FLUSH[int(np.prod([PRIMES[r] for r in five]))] for five in itertools.combinations(ranks, 5))
    return unsuited, flush


def rank7(cards: np.ndarray) -> np.ndarray:
    """Ranks of seven-card hands: ``cards`` is ``(..., 7)``; lower is better.

    A row that repeats a card gets a meaningless rank, so callers can rank
    whole grids and mask the impossible rows afterwards.
    """
    cards = np.asarray(cards, dtype=np.int64)
    if cards.shape[-1] != 7:
        raise ValueError("rank7 ranks seven-card hands")
    unsuited, flush = _tables()
    ranks = cards >> 2
    suits = cards & 3
    out = unsuited[np.minimum(WEIGHTS[ranks].sum(axis=-1), len(unsuited) - 1)].astype(np.int64)
    bits = np.int64(1) << ranks
    for s in range(4):
        mine = suits == s
        mask = np.where(mine, bits, 0).sum(axis=-1) & 0x1FFF
        out = np.minimum(out, np.where(mine.sum(axis=-1) >= 5, flush[mask], NO_FLUSH))
    return out


def rank_grid(holes: np.ndarray, boards: np.ndarray) -> np.ndarray:
    """``(boards, holes)`` ranks of every pair of hole cards ``(n, 2)`` on every five-card board ``(m, 5)``.

    The same as ``rank7`` on each pair joined to each board, and as
    meaningless where a pair shares a card with a board.
    """
    holes = np.asarray(holes, dtype=np.int64)
    boards = np.asarray(boards, dtype=np.int64)
    unsuited, flush = _tables()
    key = WEIGHTS[boards >> 2].sum(axis=1)[:, None] + WEIGHTS[holes >> 2].sum(axis=1)[None, :]
    out = unsuited[np.minimum(key, len(unsuited) - 1)].astype(np.int32)
    for s in range(4):
        on_board = (boards & 3) == s
        board_count = on_board.sum(axis=1)
        rows = np.flatnonzero(board_count >= 3)  # a flush needs three of the suit on the board
        if not len(rows):
            continue
        in_hole = (holes & 3) == s
        count = board_count[rows][:, None] + in_hole.sum(axis=1)[None, :]
        mask = np.where(on_board[rows], np.int64(1) << (boards[rows] >> 2), 0).sum(axis=1)[:, None]
        mask = (mask + np.where(in_hole, np.int64(1) << (holes >> 2), 0).sum(axis=1)[None, :]) & 0x1FFF
        out[rows] = np.where(count >= 5, np.minimum(out[rows], flush[mask]), out[rows])
    return out


__all__ = ["WEIGHTS", "rank7", "rank_grid"]
