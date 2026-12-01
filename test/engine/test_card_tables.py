"""Card tables (P5.2): the set indexes and the reader Python keeps.

The builder, its equities, histograms and clustering moved to Rust with their
tests (``crates/rivermind-core/src/tables.rs``, P9.3c); Python keeps only the
reader its trainer and differential writers use.
"""

from __future__ import annotations

import itertools
from math import comb
from pathlib import Path

import pytest

from rivermind.bots.cards import CardTables, TableError
from rivermind.bots.cards.iso import PAIRS, pair_cards, pair_index, permute_card, permuted_pairs, set_rank


def test_pair_indexes_and_permuted_pairs() -> None:
    seen = {pair_index(a, b) for a, b in itertools.combinations(range(52), 2)}
    assert seen == set(range(PAIRS)) and pair_index(7, 3) == pair_index(3, 7)
    assert set_rank((0, 1, 2)) == 0 and set_rank((49, 50, 51)) == comb(52, 3) - 1
    cards_of = pair_cards()
    table = permuted_pairs()
    for g in (0, 7, 23):
        for p in (0, 500, PAIRS - 1):
            a, b = cards_of[p]
            assert table[g, p] == pair_index(permute_card(int(a), g), permute_card(int(b), g))
        assert sorted(table[g].tolist()) == list(range(PAIRS))


def test_a_directory_without_a_manifest_is_refused(tmp_path: Path) -> None:
    with pytest.raises(TableError, match="manifest"):
        CardTables(tmp_path)
