"""Local best response against a heads-up blueprint (P9.1, ``docs/bots.md``).

Local best response (LBR; Lisý and Bowling, 2017) is a cheap lower bound
on how exploitable a policy is. It plays real hands against the policy and
keeps a **range**: a weight for every pair of hole cards the policy might
hold, starting even over the pairs its own cards and the board leave, and
multiplied after each of the policy's actions by the probability the policy
gives that action with that pair. It never sees the policy's cards.

At each of its own decisions it chooses by equity against that range,
assuming the hand is then checked or called down to the showdown. With
``wp`` its chance of winning (ties half), ``pot`` everything in the middle
and ``call`` what calling adds, calling is worth ``wp × pot − (1 − wp) ×
call`` over folding. A raise adding ``r`` is worth ``fp × pot + (1 − fp) ×
(wc × (pot + m) − (1 − wc) × (call + m))``, where ``fp`` is the share of
the range the policy folds to it, ``m`` the part of the raise the policy
can match and ``wc`` the equity against the part of the range that does not
fold. Lisý and Bowling used ``wp`` there; against a policy that folds its
weak hands, that overrates raising, above all before the flop. It folds only when every choice is worth less than folding. Its
raises are fractions of the called pot (half and the whole pot by default)
and all-in, before the flop as after it.

Whatever it plays, LBR is a strategy that sees only its own cards and the
public actions, so its expected winnings are at most a best response's:
they are a lower bound on the policy's exploitability. ``test_lbr.py``
checks that on Leduc hold'em, where the exact best response is computed.

The equity is exact on the turn and the river and on the flop's 1,081
runouts; before the flop it is estimated from ``samples`` random boards.

LBR models the policy with the policy itself: for each pair it asks which
action probabilities the policy's info set holds at the node the policy is
at. The policy maps LBR's off-tree sizes to its own sizes at random
(``policy.py``), so that node depends on draws of the policy's that are not
about its cards; LBR uses the node the policy really mapped to, which is
recorded in reports as a known small advantage over a strict LBR.
"""

from __future__ import annotations

import hashlib
import math
import multiprocessing as mp
import random
from collections import Counter
from collections.abc import Sequence
from dataclasses import asdict, dataclass, field
from fractions import Fraction
from itertools import combinations
from math import comb
from typing import Any

import numpy as np

from rivermind.bots.cards.equity import INVALID
from rivermind.bots.cards.iso import pair_cards, pair_masks, permuted_pairs, set_rank
from rivermind.bots.cards.ranks import rank7
from rivermind.bots.cards.tables import STREET_OF_BOARD
from rivermind.engine import Action, HandConfig, HandState, apply, start_hand
from rivermind.engine.view import SeatView, seat_view

from .abstraction import round_chips

SIZES: tuple[Fraction, ...] = (Fraction(1, 2), Fraction(1))
"""LBR's raises as fractions of the called pot, besides all-in."""
SAMPLES = 1_000
"""Random boards for the equity before the flop."""
BLOCK = 25
"""Deals per worker task."""
FORMAT = 1
KIND = "rivermind-lbr"


# The decision, shared with the Leduc test


def choose(wp: float, pot: float, call: float, raises: Sequence[tuple[float, float, float]], *, can_fold: bool) -> int:
    """LBR's choice: -1 to fold, 0 to check or call, ``i + 1`` for ``raises[i]``.

    ``raises`` holds, for each raise, the chips the policy can match beyond
    the call (``m``), the share of its range that folds (``fp``) and LBR's
    equity against the rest of the range, the part that goes on. Ties go to
    the more passive choice.
    """
    best, value = 0, wp * pot - (1 - wp) * call
    for i, (m, fp, wc) in enumerate(raises):
        u = fp * pot + (1 - fp) * (wc * (pot + m) - (1 - wc) * (call + m))
        if u > value + 1e-9:
            best, value = i + 1, u
    if can_fold and value < -1e-9:
        return -1
    return best


# Cards


class Showdowns:
    """How one hand fares against each pair on a board finished at random: per pair, the wins (ties half) and the runouts counted.

    Every runout is enumerated from the flop on (at most 1,081), and before
    the flop when there are at most ``samples``; otherwise ``samples``
    runouts are drawn. A pair is counted on a runout only when it
    shares no card with it. Its equity against any weighting of the pairs is
    then ``equity(weights)``, without ranking a hand again.
    """

    def __init__(self, hole: Sequence[int], board: Sequence[int], live: np.ndarray, rng: np.random.Generator, samples: int = SAMPLES) -> None:
        self.wins = np.zeros(len(live))
        self.counted = np.zeros(len(live))
        seen = set(hole) | set(board)
        pairs = np.flatnonzero(live)
        if not len(pairs):
            raise ValueError("the range is empty")
        cards = pair_cards()[pairs]
        masks = pair_masks()[pairs]
        unseen = [c for c in range(52) if c not in seen]
        need = 5 - len(board)
        count = comb(len(unseen), need)
        if len(board) >= 3 or count <= samples:
            runouts = np.array(list(combinations(unseen, need)), dtype=np.int64).reshape(count, need)
        else:
            pool = np.array(unseen, dtype=np.int64)
            runouts = np.array([rng.choice(pool, need, replace=False) for _ in range(samples)], dtype=np.int64)
        boards = np.concatenate([np.broadcast_to(np.array(board, dtype=np.int64), (len(runouts), len(board))), runouts], axis=1)
        run_masks = (np.int64(1) << runouts).sum(axis=1) if need else np.zeros(len(runouts), dtype=np.int64)
        mine = rank7(np.concatenate([np.broadcast_to(np.array(hole, dtype=np.int64), (len(boards), 2)), boards], axis=1))
        wins = np.zeros(len(pairs))
        counted = np.zeros(len(pairs))
        step = max(1, 400_000 // len(pairs))
        for lo in range(0, len(boards), step):
            hi = min(len(boards), lo + step)
            k = hi - lo
            hands = np.concatenate(
                [np.broadcast_to(cards[None, :, :], (k, len(pairs), 2)), np.broadcast_to(boards[lo:hi, None, :], (k, len(pairs), 5))], axis=2
            )
            theirs = rank7(hands)
            ok = (masks[None, :] & run_masks[lo:hi, None]) == 0
            ours = mine[lo:hi, None]
            wins += (((ours < theirs) + 0.5 * (ours == theirs)) * ok).sum(axis=0)
            counted += ok.sum(axis=0)
        self.wins[pairs] = wins
        self.counted[pairs] = counted

    def equity(self, weights: np.ndarray) -> float:
        """The chance of winning against pairs weighted by ``weights`` (1,326 long), or 0.5 against an empty range."""
        total = float(weights @ self.counted)
        return float(weights @ self.wins) / total if total > 0 else 0.5


def equity(hole: Sequence[int], board: Sequence[int], weights: np.ndarray, rng: np.random.Generator, samples: int = SAMPLES) -> float:
    """``hole``'s chance of winning a showdown (ties half) against pairs weighted by ``weights`` (1,326), the board finished at random."""
    return Showdowns(hole, board, weights > 0, rng, samples).equity(weights)


def all_buckets(tables: Any, board: Sequence[int]) -> np.ndarray:
    """Every pair's bucket on ``board`` (1,326 entries), -1 for a pair that shares a card with it.

    ``tables`` is a ``CardTables`` or a bundle's ``BundleTables``; this is
    their ``bucket`` for all pairs at once.
    """
    street = STREET_OF_BOARD[len(board)]
    if street == "preflop":
        return np.asarray(tables.preflop).astype(np.int64)
    rank = set_rank(board)
    cls = int(tables.board_class[street][rank])
    g = int(tables.board_perm[street][rank])
    out = np.asarray(tables.buckets[street][cls]).astype(np.int64)[permuted_pairs()[g]]
    board_mask = 0
    for c in board:
        board_mask |= 1 << c
    out[(pair_masks() & board_mask) != 0] = -1
    out[out == int(INVALID)] = -1
    return out


# The policy as a model


class PolicyModel:
    """A heads-up ``BlueprintPolicy``'s action probabilities for every pair at once, as its ``act`` would play them."""

    def __init__(self, policy: Any) -> None:
        if policy.game.seats != 2:
            raise ValueError("LBR plays heads-up blueprints")
        self.policy = policy
        self._matrices: dict[tuple[int, int], np.ndarray | None] = {}
        self._buckets: dict[tuple[int, ...], np.ndarray] = {}

    def matrix(self, d: int, node: int) -> np.ndarray | None:
        """``(buckets, actions)`` probabilities at a node, borrowing as ``_strategy_at`` does; ``None`` where no bucket has data."""
        key = (d, node)
        if key in self._matrices:
            return self._matrices[key]
        policy = self.policy
        tree = policy.game.trees[d]
        n = len(tree.children[node])
        s = tree.street[node]
        buckets = policy.game.buckets[s]
        first = policy.game.base[d][s] + tree.offset[node]
        rows = np.asarray(policy._strategy[first + np.arange(buckets)[:, None] * tree.width[s] + np.arange(n)[None, :]], dtype=np.float64)
        totals = rows.sum(axis=1)
        have = np.flatnonzero(totals > 0)
        out: np.ndarray | None = None
        if len(have):
            idx = np.arange(buckets)
            pos = np.clip(np.searchsorted(have, idx), 1, len(have) - 1) if len(have) > 1 else np.zeros(buckets, dtype=np.int64)
            lower = have[pos - 1] if len(have) > 1 else have[pos]
            upper = have[pos]
            nearest = np.where(np.abs(lower - idx) <= np.abs(upper - idx), lower, upper)
            src = np.where(totals > 0, idx, nearest)
            out = rows[src] / totals[src][:, None]
        if len(self._matrices) > 4096:
            self._matrices.clear()
        self._matrices[key] = out
        return out

    def buckets(self, board: tuple[int, ...]) -> np.ndarray:
        found = self._buckets.get(board)
        if found is None:
            if len(self._buckets) > 64:
                self._buckets.clear()
            found = self._buckets[board] = all_buckets(self.policy.tables, board)
        return found

    def node(self, view: SeatView, rng: random.Random) -> tuple[int, int | None]:
        """The depth index and node the policy is at for ``view``, leaving the policy as it was.

        For a decision the policy has just made, every real action is already
        mapped, so this draws nothing from ``rng`` and finds the node ``act``
        used; for a decision to come (a probe), it maps what it must with
        ``rng`` and then forgets it.
        """
        policy = self.policy
        hand = policy._hand(view)
        tokens, seen, stats = dict(hand.tokens), hand.seen, policy.stats.copy()
        try:
            return hand.d, policy._position(view, hand, rng)
        finally:
            hand.tokens, hand.seen, policy.stats = tokens, seen, stats

    def act(self, view: SeatView, rng: random.Random) -> tuple[Action, tuple[np.ndarray, list[Action]] | None]:
        """The policy's action, and every pair's probabilities at the node it acted at (``None`` when any pair would check or call)."""
        lost = self.policy.stats["lost"]
        action = self.policy.act(view, rng)
        if self.policy.stats["lost"] != lost:
            return action, None
        d, node = self.node(view, random.Random(0))
        return action, self.probabilities(view, d, node)

    def probabilities(self, view: SeatView, d: int, node: int | None) -> tuple[np.ndarray, list[Action]] | None:
        """``(1326, actions)`` probabilities by pair and the real action of each choice, or ``None`` when the policy checks or calls with any pair."""
        if node is None:
            return None
        m = self.matrix(d, node)
        if m is None:
            return None
        policy = self.policy
        tree = policy.game.trees[d]
        actions = [policy._real_action(view, tree, node, t) for t in tree.tokens[node]]
        b = self.buckets(view.board)
        out = np.zeros((len(b), m.shape[1]))
        ok = b >= 0
        out[ok] = m[b[ok]]
        return out, actions


def _passive(view: SeatView) -> Action:
    assert view.legal is not None
    return Action.check() if view.legal.can_check else Action.call()


def likelihood(probs: tuple[np.ndarray, list[Action]] | None, action: Action, view: SeatView) -> np.ndarray | None:
    """Each pair's probability of ``action``, or ``None`` when every pair plays it alike."""
    if probs is None:
        return None
    matrix, actions = probs
    picked = [i for i, a in enumerate(actions) if a == action]
    return matrix[:, picked].sum(axis=1)


# Playing


@dataclass(frozen=True)
class LbrSettings:
    deals: int = 1_000
    seed: int = 0
    stack_bb: int = 100
    small_blind: int = 50
    big_blind: int = 100
    sizes: tuple[str, ...] = tuple(str(s) for s in SIZES)
    samples: int = SAMPLES

    @property
    def fractions(self) -> tuple[Fraction, ...]:
        return tuple(Fraction(s) for s in self.sizes)


@dataclass
class LbrResult:
    settings: LbrSettings
    deals: int = 0
    total: float = 0.0
    total_squares: float = 0.0
    button: float = 0.0
    big_blind: float = 0.0
    showdowns: int = 0
    lbr: Counter[str] = field(default_factory=Counter)
    policy: Counter[str] = field(default_factory=Counter)

    def add(self, other: LbrResult) -> None:
        self.deals += other.deals
        self.total += other.total
        self.total_squares += other.total_squares
        self.button += other.button
        self.big_blind += other.big_blind
        self.showdowns += other.showdowns
        self.lbr.update(other.lbr)
        self.policy.update(other.policy)

    def summary(self) -> dict[str, Any]:
        n = self.deals
        bb = self.settings.big_blind
        mean = self.total / n if n else 0.0
        variance = (self.total_squares - n * mean * mean) / (n - 1) if n > 1 else 0.0
        half = 1.96 * math.sqrt(max(variance, 0.0) / n) if n else 0.0
        decisions = self.policy["decisions"]
        return {
            "deals": n,
            "hands": 2 * n,
            "lbr_bb_per_100": round(100 * mean / bb, 2),
            "ci95_bb_per_100": [round(100 * (mean - half) / bb, 2), round(100 * (mean + half) / bb, 2)],
            "mbb_per_hand": round(1000 * mean / bb, 1),
            "lbr_button_bb_per_100": round(100 * self.button / n / bb, 2) if n else 0.0,
            "lbr_big_blind_bb_per_100": round(100 * self.big_blind / n / bb, 2) if n else 0.0,
            "showdown_share": round(self.showdowns / (2 * n), 4) if n else 0.0,
            "lbr_actions": dict(sorted(self.lbr.items())),
            "policy_decisions": dict(sorted(self.policy.items())),
            "policy_trained_share": round(self.policy["trained"] / decisions, 4) if decisions else 0.0,
        }


class LocalBestResponse:
    """LBR against one heads-up policy."""

    def __init__(self, policy: Any, settings: LbrSettings) -> None:
        self.model = PolicyModel(policy)
        self.policy = policy
        self.settings = settings
        self.stats: Counter[str] = Counter()

    def _raises(self, state: HandState, view: SeatView) -> list[Action]:
        legal = view.legal
        assert legal is not None
        if legal.raise_kind is None:
            return []
        owed = view.current_bet - view.street_bets[view.seat]
        tos: list[int] = []
        for f in self.settings.fractions:
            to = round_chips(view.current_bet + f * (view.pot + owed))
            tos.append(min(max(to, legal.min_to), legal.max_to))
        tos.append(legal.max_to)
        return [Action(legal.raise_kind, to) for to in sorted(set(tos))]

    def act(self, state: HandState, seat: int, weights: np.ndarray, probe_rng: random.Random, cards_rng: np.random.Generator) -> Action:
        view = seat_view(state, seat)
        legal = view.legal
        assert legal is not None and view.hole_cards is not None
        showdowns = Showdowns(view.hole_cards, view.board, weights > 0, cards_rng, self.settings.samples)
        wp = showdowns.equity(weights)
        owed = view.current_bet - view.street_bets[seat]
        call = legal.call
        pot = view.pot - (owed - call)  # an all-in call for less gets the rest of the bet back
        other = 1 - seat
        options = self._raises(state, view)
        raises = []
        total = float(weights.sum())
        for action in options:
            after = apply(state, action)
            added = action.amount - view.street_bets[seat]  # type: ignore[operator]
            matched = max(0, min(added - owed, view.stacks[other] or 0))
            fp, wc = 0.0, wp
            if not after.is_over and after.to_act == other:
                opp = seat_view(after, other)
                d, node = self.model.node(opp, probe_rng)
                probs = self.model.probabilities(opp, d, node)
                fold = likelihood(probs, Action.fold(), opp)
                if fold is not None:
                    fp = float(fold @ weights) / total
                    wc = showdowns.equity(weights * (1 - fold))
            raises.append((float(matched), fp, wc))
        choice = choose(wp, float(pot), float(call), raises, can_fold=legal.can_fold and not legal.can_check)
        street = view.street.name.lower()
        if choice < 0:
            self.stats[f"{street}_fold"] += 1
            return Action.fold()
        if choice == 0:
            self.stats[f"{street}_{'check' if legal.can_check else 'call'}"] += 1
            return _passive(view)
        action = options[choice - 1]
        self.stats[f"{street}_{'all_in' if action.amount == legal.max_to else 'raise'}"] += 1
        return action

    def play(self, deck: Sequence[int], lbr_seat: int, stack: int, config: HandConfig, rngs: tuple[random.Random, random.Random, np.random.Generator]) -> tuple[int, bool]:
        """One hand with seat 0 on the button: LBR's winnings and whether it reached a showdown."""
        policy_rng, probe_rng, cards_rng = rngs
        self.policy.new_hand()
        state = start_hand(config, [stack, stack], 0, deck=deck)
        other = 1 - lbr_seat
        hole = state.hole_cards[lbr_seat]
        assert hole is not None
        masks = pair_masks()
        weights = ((masks & ((1 << hole[0]) | (1 << hole[1]))) == 0).astype(np.float64)
        board: tuple[int, ...] = ()
        while not state.is_over:
            if state.board != board:
                board = state.board
                taken = 0
                for c in board:
                    taken |= 1 << c
                weights[(masks & taken) != 0] = 0.0
            seat = state.to_act
            assert seat is not None
            if seat == lbr_seat:
                state = apply(state, self.act(state, seat, weights, probe_rng, cards_rng))
                continue
            view = seat_view(state, other)
            action, probs = self.model.act(view, policy_rng)
            seen = likelihood(probs, action, view)
            if seen is not None:
                updated = weights * seen
                if updated.sum() > 0:
                    weights = updated
                else:
                    self.stats["range_emptied"] += 1
            state = apply(state, action)
        assert state.result is not None
        return (state.final_stacks[lbr_seat] or 0) - stack, state.result.showdown


def _seed_int(*parts: object) -> int:
    return int.from_bytes(hashlib.sha256(repr(parts).encode()).digest()[:8], "big")


def play_block(spec: str, settings: LbrSettings, first: int, last: int) -> LbrResult:
    from rivermind.bots.match import deck_for, make_policy

    policy = make_policy(spec)
    lbr = LocalBestResponse(policy, settings)
    config = HandConfig(settings.small_blind, settings.big_blind)
    stack = settings.stack_bb * settings.big_blind
    result = LbrResult(settings)
    for deal in range(first, last):
        deck = deck_for(settings.seed, deal)
        won = []
        for lbr_seat in (0, 1):
            rngs = (
                random.Random(_seed_int("lbr-policy", settings.seed, deal, lbr_seat)),
                random.Random(_seed_int("lbr-probe", settings.seed, deal, lbr_seat)),
                np.random.default_rng(_seed_int("lbr-cards", settings.seed, deal, lbr_seat)),
            )
            w, showdown = lbr.play(deck, lbr_seat, stack, config, rngs)
            won.append(w)
            result.showdowns += showdown
        value = (won[0] + won[1]) / 2
        result.deals += 1
        result.total += value
        result.total_squares += value * value
        result.button += won[0]
        result.big_blind += won[1]
    result.lbr.update(lbr.stats)
    result.policy.update(policy.stats)
    return result


def _play_block_args(args: tuple[str, LbrSettings, int, int]) -> LbrResult:
    return play_block(*args)


def run_lbr(spec: str, settings: LbrSettings, workers: int = 1, progress: Any = None) -> LbrResult:
    """LBR over ``settings.deals`` deals, each played twice with the seats swapped; the same result whatever ``workers``."""
    blocks = [(spec, settings, lo, min(settings.deals, lo + BLOCK)) for lo in range(0, settings.deals, BLOCK)]
    total = LbrResult(settings)
    if workers <= 1 or len(blocks) == 1:
        for b in blocks:
            total.add(play_block(*b))
            if progress is not None:
                progress(total)
        return total
    with mp.get_context("spawn").Pool(min(workers, len(blocks))) as pool:
        for part in pool.imap(_play_block_args, blocks, chunksize=1):  # in deal order
            total.add(part)
            if progress is not None:
                progress(total)
    return total


def lbr_report(spec: str, settings: LbrSettings, result: LbrResult) -> dict[str, Any]:
    """The report a run writes (without timings, so a rerun matches it exactly)."""
    from rivermind.bots.match import describe_policy

    from .train import engine_identity, software

    code = software()
    return {
        "format": FORMAT,
        "kind": KIND,
        "method": {
            "name": "local best response (Lisý and Bowling, 2017)",
            "raises": [*settings.sizes, "all-in"],
            "raise_unit": "fractions of the called pot, before the flop as after it",
            "equity": f"exact on the flop, turn and river; {settings.samples} random boards before the flop",
            "assumes": "the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy",
            "raise_equity": "a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range",
            "range": "even over the pairs LBR's cards and the board leave, times the policy's probability of each action it took",
            "known_advantage": "LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities",
        },
        "game": {
            "rules": "no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md)",
            "blinds": [settings.small_blind, settings.big_blind],
            "stack_bb": settings.stack_bb,
            "format": "each deal played twice, LBR on the button and in the big blind, fresh stacks each hand",
            "interval": "95%, normal approximation over deals, both seats of a deal together",
        },
        "seed": settings.seed,
        "settings": asdict(settings),
        "policy": describe_policy(spec),
        "engine": engine_identity(),
        "software": {k: code[k] for k in ("python", "numpy", "commit", "dirty")},
        "result": result.summary(),
    }


def render_markdown(report: dict[str, Any], *, name: str, command: str) -> str:
    r = report["result"]
    s = report["settings"]
    policy = report["policy"]
    lo, hi = r["ci95_bb_per_100"]
    lines = [
        f"# LBR: {name}",
        "",
        (
            f"Local best response against `{name}` ({policy.get('spec')} `{policy.get('bundle') or policy.get('checkpoint')}`), "
            f"{r['deals']:,} deals ({r['hands']:,} hands) at {s['stack_bb']} big blinds, seed {s['seed']}."
        ),
        "",
        (
            f"**LBR wins {r['lbr_bb_per_100']:+.2f} bb/100 ({lo:+.2f} to {hi:+.2f}), {r['mbb_per_hand']:+.1f} mbb a hand.** "
            "That is a lower bound on how much a best response would win: the policy is at least this exploitable."
        ),
        "",
        "| | bb/100 |",
        "| --- | --- |",
        f"| LBR on the button | {r['lbr_button_bb_per_100']:+.2f} |",
        f"| LBR in the big blind | {r['lbr_big_blind_bb_per_100']:+.2f} |",
        "",
        f"Showdowns: {100 * r['showdown_share']:.1f}% of hands. The policy's decisions from trained info sets: {100 * r['policy_trained_share']:.1f}%.",
        "",
        "## Method",
        "",
    ]
    for key, value in report["method"].items():
        lines.append(f"- **{key.replace('_', ' ')}:** {', '.join(value) if isinstance(value, list) else value}")
    lines += [
        "",
        "## LBR's actions",
        "",
        "| Street and action | Count |",
        "| --- | --- |",
        *[f"| {k.replace('_', ' ')} | {v:,} |" for k, v in r["lbr_actions"].items()],
        "",
        "## Reproduce",
        "",
        "```sh",
        command,
        "```",
        "",
        (
            f"Software: commit `{report['software']['commit']}`{' (dirty)' if report['software']['dirty'] else ''}, "
            f"Python {report['software']['python']}, NumPy {report['software']['numpy']}. "
            f"Engine source `{report['engine']['source_sha256'][:12]}`."
        ),
        "",
    ]
    return "\n".join(lines)


__all__ = [
    "LbrResult",
    "LbrSettings",
    "LocalBestResponse",
    "PolicyModel",
    "all_buckets",
    "choose",
    "equity",
    "lbr_report",
    "likelihood",
    "render_markdown",
    "run_lbr",
]
