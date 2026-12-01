"""Suit isomorphism and set indexes for the card tables (P5.2, ``docs/bots.md``).

Cards are the engine's integers, ``rank * 4 + suit``. A suit permutation
``g`` (one of the 24 in ``PERMS``) maps a card of suit ``s`` to suit
``g[s]``. Boards are sets: two boards are the same class when a suit
permutation maps one onto the other.

A table set stores, for each board, its class and the permutation that maps
it onto the class's representative (built in Rust since P9.3c,
``crates/rivermind-core/src/tables.rs``). A hand is looked up by mapping its
hole cards with that same permutation, so any hand reaches the stored row of
a hand that is the same up to suits.

Sets of cards are indexed by their colexicographic rank, ``sum C(c_i, i+1)``
over the sorted cards; a pair ``a < b`` is ``C(b, 2) + a``, from 0 to 1,325.
"""

from __future__ import annotations

import itertools
from functools import lru_cache
from math import comb

import numpy as np

DECK = 52
PAIRS = comb(DECK, 2)
"""1,326 hole-card pairs."""
PERMS: tuple[tuple[int, int, int, int], ...] = tuple(itertools.permutations(range(4)))  # type: ignore[assignment]

_BINOM = np.array([[comb(n, k) for k in range(6)] for n in range(DECK + 1)], dtype=np.int64)


def permute_card(card: int, g: int) -> int:
    """The card with its suit mapped by ``PERMS[g]``."""
    return (card & ~3) | PERMS[g][card & 3]


def set_rank(cards: tuple[int, ...] | list[int]) -> int:
    """Colexicographic rank of a set of distinct cards."""
    return sum(comb(c, i + 1) for i, c in enumerate(sorted(cards)))


def pair_index(a: int, b: int) -> int:
    """Index of the hole-card pair ``{a, b}``, from 0 to 1,325."""
    if a == b:
        raise ValueError("a pair needs two different cards")
    if a > b:
        a, b = b, a
    return b * (b - 1) // 2 + a


def ranks_of(sets: np.ndarray) -> np.ndarray:
    """Colexicographic ranks of the rows of ``sets`` (each sorted ascending)."""
    sets = np.asarray(sets, dtype=np.int64)
    ranks = np.zeros(len(sets), dtype=np.int64)
    for i in range(sets.shape[1]):
        ranks += _BINOM[sets[:, i], i + 1]
    return ranks


@lru_cache(maxsize=1)
def pair_cards() -> np.ndarray:
    """The two cards of each pair index, as a (1326, 2) array, lower card first."""
    out = np.zeros((PAIRS, 2), dtype=np.int64)
    for a, b in itertools.combinations(range(DECK), 2):
        out[pair_index(a, b)] = (a, b)
    return out


@lru_cache(maxsize=1)
def permuted_pairs() -> np.ndarray:
    """``permuted_pairs()[g, p]`` is the index of pair ``p`` with its suits mapped by ``PERMS[g]``."""
    cards = pair_cards()
    out = np.zeros((len(PERMS), PAIRS), dtype=np.int64)
    for g, perm in enumerate(PERMS):
        mapped = (cards & ~3) | np.array(perm, dtype=np.int64)[cards & 3]
        lo, hi = np.minimum(mapped[:, 0], mapped[:, 1]), np.maximum(mapped[:, 0], mapped[:, 1])
        out[g] = hi * (hi - 1) // 2 + lo
    return out
