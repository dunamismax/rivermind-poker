"""What the Rust MCCFR trainer reads from Python (P9.3b).

The Rust trainer is held to the Python one by `chunk-parity` and
`train-parity` in CI's `rust` job. These tests check the Python side alone:
the synthetic table set those checks use deals like a real one, and the game
document describes the compiled trees exactly.
"""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np
from click.testing import CliRunner

from rivermind.bots.blueprint.deals import CardDealer
from rivermind.bots.blueprint.mccfr import Chunk, run_chunk
from rivermind.bots.blueprint.train import Settings, build_game, training_game
from rivermind.bots.differential import chunk_digests, synthetic_tables
from rivermind.cli import cli


def test_the_game_document_is_the_compiled_game(tmp_path: Path) -> None:
    synthetic_tables(tmp_path / "tables", seed=3, buckets=12)
    dealer = CardDealer(tmp_path / "tables")
    assert dealer.buckets == (169, 12, 12, 12)
    settings = Settings()
    game = build_game(settings, dealer)
    doc = training_game(settings, dealer, game)
    assert doc["kind"] == "rivermind-training-game" and doc["size"] == game.size and doc["depths"] == [50, 100]
    assert doc["base"] == [list(row) for row in game.base] and doc["depth_weights"] == list(game.depth_weights)
    assert doc["describe"] == game.describe() and doc["cards"] == dealer.describe()
    for tree, t in zip(game.trees, doc["trees"], strict=True):
        assert t["sha256"] == tree.sha256 and t["width"] == list(tree.width)
        assert len(t["child_start"]) == len(tree) + 1 and t["child_start"][-1] == len(t["children"])
        for v in range(0, len(tree), 97):
            assert t["children"][t["child_start"][v] : t["child_start"][v + 1]] == list(tree.children[v])
        assert t["terminal_value"] == list(tree.terminal_value) and len(t["terminal_fold"]) == len(tree.terminal_kind)
    # The document is plain JSON, and the command writes the same.
    out = tmp_path / "game.json"
    result = CliRunner().invoke(cli, ["blueprint", "game", str(out), "--tables", str(tmp_path / "tables")])
    assert result.exit_code == 0, result.output
    assert json.loads(out.read_text()) == json.loads(json.dumps(doc))


def test_a_chunk_on_synthetic_tables_is_a_function_of_its_seed(tmp_path: Path) -> None:
    synthetic_tables(tmp_path / "tables", seed=0, buckets=12)
    dealer = CardDealer(tmp_path / "tables")
    game = build_game(Settings(), dealer)
    regrets = np.zeros(game.size, dtype=np.int32)
    chunk = Chunk(5, 5_000, 200, 0, 0, 0.95, -10_000_000)
    first = chunk_digests(run_chunk(game, regrets, dealer, chunk))
    assert first == chunk_digests(run_chunk(game, regrets, dealer, chunk))
    assert first["nodes"] > 200 and first["regret_slots"][0] > 0 and first["strategy_slots"][0] > 0
    other = chunk_digests(run_chunk(game, regrets, dealer, Chunk(6, 5_200, 200, 0, 0, 0.95, -10_000_000)))
    assert other["regret_deltas"] != first["regret_deltas"]
