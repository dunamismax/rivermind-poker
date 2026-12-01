"""Seven-card hand ranks for many hands at once, with numpy (P9.1, ``docs/bots.md``).

The engine's ``evaluate`` ranks one hand at a time. Local best response
(``blueprint/lbr.py``) needs the equity of one hand against a range of up
to 1,326 on every runout, which is millions of hands a decision, so this
module ranks whole arrays of seven-card hands. Its ranks are the engine's
exactly (1 is a royal flush, 7,462 the worst high card); a test checks it.

Without a flush, a seven-card hand's rank depends only on its multiset of
ranks: each is keyed by ``sum(5 ** rank)`` (no rank appears more than four
times) and looked up among the 49,205 such multisets. With five or more
cards of one suit, the hand is ranked on that suit's cards alone, since a
seven-card hand holding a flush cannot also hold four of a kind or a full
house; a 13-bit mask of the suited ranks indexes that table.
"""

from __future__ import annotations

import itertools
from functools import lru_cache

import numpy as np

from rivermind.engine.evaluator import _FLUSH, MAX_HIGH_CARD, PRIMES, _best_unsuited

_POWERS = 5 ** np.arange(13, dtype=np.int64)
NO_FLUSH = MAX_HIGH_CARD + 1


@lru_cache(maxsize=1)
def _tables() -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The unsuited multisets' sorted keys and ranks, and the best flush rank for every 13-bit suit mask."""
    keys = []
    values = []
    for combo in itertools.combinations_with_replacement(range(13), 7):
        if max(combo.count(r) for r in set(combo)) > 4:
            continue
        keys.append(sum(5**r for r in combo))
        values.append(_best_unsuited([PRIMES[r] for r in combo]))
    order = np.argsort(np.array(keys, dtype=np.int64))
    flush = np.full(1 << 13, NO_FLUSH, dtype=np.int64)
    for mask in range(1 << 13):
        ranks = [r for r in range(13) if mask >> r & 1]
        if len(ranks) >= 5:
            flush[mask] = min(_FLUSH[int(np.prod([PRIMES[r] for r in five]))] for five in itertools.combinations(ranks, 5))
    return np.array(keys, dtype=np.int64)[order], np.array(values, dtype=np.int64)[order], flush


def rank7(cards: np.ndarray) -> np.ndarray:
    """Ranks of seven-card hands: ``cards`` is ``(..., 7)``; lower is better.

    A row that repeats a card gets a meaningless rank, so callers can rank
    whole grids and mask the impossible rows afterwards.
    """
    cards = np.asarray(cards, dtype=np.int64)
    if cards.shape[-1] != 7:
        raise ValueError("rank7 ranks seven-card hands")
    keys, values, flush = _tables()
    ranks = cards >> 2
    suits = cards & 3
    key = _POWERS[ranks].sum(axis=-1)
    out = values[np.minimum(np.searchsorted(keys, key), len(keys) - 1)]
    bits = np.int64(1) << ranks
    for s in range(4):
        mine = suits == s
        mask = np.where(mine, bits, 0).sum(axis=-1) & 0x1FFF
        out = np.minimum(out, np.where(mine.sum(axis=-1) >= 5, flush[mask], NO_FLUSH))
    return out


__all__ = ["rank7"]
