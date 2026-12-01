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
from rivermind.bots.cards.ranks import rank7, rank_grid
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
        step = max(1, 1_000_000 // len(pairs))
        for lo in range(0, len(boards), step):
            hi = min(len(boards), lo + step)
            theirs = rank_grid(cards, boards[lo:hi])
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
    """A ``BlueprintPolicy``'s action probabilities for every pair at once, as its ``act`` would play them.

    Heads-up unless ``table``, which allows the six-seat policy and the
    nine-seat model (``nine.py``), whose early seats' first decisions come
    from the early table by preflop class.
    """

    def __init__(self, policy: Any, *, table: bool = False) -> None:
        if policy.game.seats != 2 and not table:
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
        early = self.early_probabilities(view)
        if early is not False:
            return self.policy.act(view, rng), early
        lost = self.policy.stats["lost"]
        action = self.policy.act(view, rng)
        if self.policy.stats["lost"] != lost:
            return action, None
        d, node = self.node(view, random.Random(0))
        return action, self.probabilities(view, d, node)

    def early_probabilities(self, view: SeatView) -> tuple[np.ndarray, list[Action | None]] | None | bool:
        """A nine-seat early seat's first decision as ``NineSeatPolicy._early`` plays it, by pair; ``False`` for any other decision.

        ``None`` when the decision has no row, where every pair plays the
        same fallback. A class with no data folds (or checks) as the policy
        does.
        """
        policy = self.policy
        if not hasattr(policy, "early"):
            return False
        from .nine import ACTIONS, early_options, early_row, is_early_first

        if view.legal is None or not is_early_first(view):
            return False
        options = early_options(view, policy.abstraction)
        row = early_row(view, policy.game.trees[policy.depth_index(view)].depth)
        if row is None:
            return None
        allowed = np.array([a in options for a in ACTIONS], dtype=np.float64)
        weights = np.asarray(policy.early.weights[row], dtype=np.float64)
        totals = weights.sum(axis=1)
        probs = np.divide(weights, totals[:, None], out=np.zeros_like(weights), where=totals[:, None] > 0) * allowed
        sums = probs.sum(axis=1)
        fallback = np.zeros(len(ACTIONS))
        fallback[ACTIONS.index("f" if "f" in options else "c")] = 1.0
        by_class = np.where(sums[:, None] > 0, probs / np.where(sums > 0, sums, 1.0)[:, None], fallback[None, :])
        classes = self.buckets(())
        return by_class[classes], [options.get(a) for a in ACTIONS]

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
    seats: int = 2
    """More than two: LBR in one seat against the policy in every other (``play_table``)."""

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
    plain: float = 0.0
    """At a table: LBR's own winnings, before the paired hand's are taken away."""
    plain_squares: float = 0.0
    took_over: int = 0
    """At a table: hands in which LBR made a decision of its own."""
    positions: list[float] = field(default_factory=list)
    """At a table: the paired value summed by LBR's seat, the button's first."""

    def add(self, other: LbrResult) -> None:
        self.deals += other.deals
        self.total += other.total
        self.total_squares += other.total_squares
        self.button += other.button
        self.big_blind += other.big_blind
        self.showdowns += other.showdowns
        self.lbr.update(other.lbr)
        self.policy.update(other.policy)
        self.plain += other.plain
        self.plain_squares += other.plain_squares
        self.took_over += other.took_over
        if other.positions:
            self.positions = [a + b for a, b in zip(self.positions or [0.0] * len(other.positions), other.positions)]

    def _interval(self, total: float, squares: float) -> tuple[float, float]:
        n = self.deals
        mean = total / n if n else 0.0
        variance = (squares - n * mean * mean) / (n - 1) if n > 1 else 0.0
        return mean, 1.96 * math.sqrt(max(variance, 0.0) / n) if n else 0.0

    def summary(self) -> dict[str, Any]:
        if self.settings.seats > 2:
            return self._table_summary()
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

    def _table_summary(self) -> dict[str, Any]:
        n, seats = self.deals, self.settings.seats
        bb = self.settings.big_blind
        mean, half = self._interval(self.total, self.total_squares)
        plain, plain_half = self._interval(self.plain, self.plain_squares)
        decisions = self.policy["decisions"]
        names = position_names(seats)
        return {
            "deals": n,
            "hands": seats * n,
            "lbr_bb_per_100": round(100 * mean / bb, 2),
            "ci95_bb_per_100": [round(100 * (mean - half) / bb, 2), round(100 * (mean + half) / bb, 2)],
            "mbb_per_hand": round(1000 * mean / bb, 1),
            "plain_bb_per_100": round(100 * plain / bb, 2),
            "plain_ci95_bb_per_100": [round(100 * (plain - plain_half) / bb, 2), round(100 * (plain + plain_half) / bb, 2)],
            "positions_bb_per_100": {names[i]: round(100 * v / n / bb, 2) for i, v in enumerate(self.positions)} if n else {},
            "took_over_share": round(self.took_over / (seats * n), 4) if n else 0.0,
            "showdown_share": round(self.showdowns / (seats * n), 4) if n else 0.0,
            "lbr_actions": dict(sorted(self.lbr.items())),
            "policy_decisions": dict(sorted(self.policy.items())),
            "policy_trained_share": round(self.policy["trained"] / decisions, 4) if decisions else 0.0,
        }


def position_names(seats: int) -> list[str]:
    """Each seat's position with the button at seat 0: BTN, SB, BB, UTG, then the late seats counted back from the button."""
    names = ["BTN", "SB", "BB"] + [""] * (seats - 3)
    if seats > 3:
        names[3] = "UTG"
        late = iter(("CO", "HJ", "LJ"))
        for seat in range(seats - 1, 3, -1):
            names[seat] = next(late, "")
        for k, seat in enumerate(i for i in range(4, seats) if not names[i]):
            names[seat] = f"UTG+{k + 1}"
    return names[:seats]


class LocalBestResponse:
    """LBR against one heads-up policy."""

    def __init__(self, policy: Any, settings: LbrSettings) -> None:
        self.model = PolicyModel(policy, table=settings.seats > 2)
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

    def act(self, state: HandState, seat: int, weights: np.ndarray, probe_rng: random.Random, cards_rng: np.random.Generator, other: int | None = None) -> Action:
        """LBR's action for ``seat`` against ``other``'s range ``weights``: the last opponent left in (heads-up, the other seat)."""
        view = seat_view(state, seat)
        legal = view.legal
        assert legal is not None and view.hole_cards is not None
        showdowns = Showdowns(view.hole_cards, view.board, weights > 0, cards_rng, self.settings.samples)
        wp = showdowns.equity(weights)
        owed = view.current_bet - view.street_bets[seat]
        call = legal.call
        pot = view.pot - (owed - call)  # an all-in call for less gets the rest of the bet back
        if other is None:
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

    def play_table(self, deck: Sequence[int], lbr_seat: int, stack: int, config: HandConfig, seeds: Sequence[int], probe_rng: random.Random, cards_rng: np.random.Generator) -> tuple[int, int, bool, bool]:
        """One hand at a table of ``settings.seats``, seat 0 on the button, with LBR in ``lbr_seat`` and the policy everywhere else.

        LBR plays the policy's own strategy in its seat until every opponent
        but one has folded, and from then on its local best response against
        that opponent's range. Each opponent's range is kept from the start,
        from its own actions only, without the cards the other opponents
        hold. ``seeds`` seed each seat's policy draws. Returns LBR's
        winnings, the winnings of the same seat in the same hand played by
        the policy in every seat with the same draws (equal when LBR never
        took over, which is then not replayed), whether LBR took over and
        whether the hand reached a showdown.
        """
        seats = self.settings.seats
        rngs = [random.Random(s) for s in seeds]
        self.policy.new_hand()
        state = start_hand(config, [stack] * seats, 0, deck=deck)
        hole = state.hole_cards[lbr_seat]
        assert hole is not None
        masks = pair_masks()
        start = ((masks & ((1 << hole[0]) | (1 << hole[1]))) == 0).astype(np.float64)
        ranges = {s: start.copy() for s in range(seats) if s != lbr_seat}
        board: tuple[int, ...] = ()
        took = False
        while not state.is_over:
            if state.board != board:
                board = state.board
                taken = 0
                for c in board:
                    taken |= 1 << c
                for weights in ranges.values():
                    weights[(masks & taken) != 0] = 0.0
            seat = state.to_act
            assert seat is not None
            if seat == lbr_seat:
                left = [s for s in range(seats) if s != seat and state.dealt_in[s] and not state.folded[s]]
                if len(left) == 1:
                    took = True
                    state = apply(state, self.act(state, seat, ranges[left[0]], probe_rng, cards_rng, other=left[0]))
                else:
                    state = apply(state, self.policy.act(seat_view(state, seat), rngs[seat]))
                continue
            view = seat_view(state, seat)
            action, probs = self.model.act(view, rngs[seat])
            seen = likelihood(probs, action, view)
            if seen is not None:
                updated = ranges[seat] * seen
                if updated.sum() > 0:
                    ranges[seat] = updated
                else:
                    self.stats["range_emptied"] += 1
            state = apply(state, action)
        assert state.result is not None
        won = (state.final_stacks[lbr_seat] or 0) - stack
        if not took:
            return won, won, False, state.result.showdown
        stats = self.policy.stats.copy()
        rngs = [random.Random(s) for s in seeds]
        self.policy.new_hand()
        base = start_hand(config, [stack] * seats, 0, deck=deck)
        while not base.is_over:
            seat = base.to_act
            assert seat is not None
            base = apply(base, self.policy.act(seat_view(base, seat), rngs[seat]))
        self.policy.stats = stats
        return won, (base.final_stacks[lbr_seat] or 0) - stack, True, state.result.showdown


def _seed_int(*parts: object) -> int:
    return int.from_bytes(hashlib.sha256(repr(parts).encode()).digest()[:8], "big")


def play_block(spec: str, settings: LbrSettings, first: int, last: int) -> LbrResult:
    from rivermind.bots.match import deck_for, make_policy

    policy = make_policy(spec)
    lbr = LocalBestResponse(policy, settings)
    config = HandConfig(settings.small_blind, settings.big_blind)
    stack = settings.stack_bb * settings.big_blind
    result = LbrResult(settings)
    if settings.seats > 2:
        _play_table_block(lbr, settings, first, last, stack, config, result)
        result.lbr.update(lbr.stats)
        result.policy.update(policy.stats)
        return result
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


def _play_table_block(lbr: LocalBestResponse, settings: LbrSettings, first: int, last: int, stack: int, config: HandConfig, result: LbrResult) -> None:
    """Deals at a table: each played once with LBR in every seat; a deal's value is the mean over seats of LBR's winnings less the paired hand's."""
    from rivermind.bots.match import deck_for

    seats = settings.seats
    result.positions = [0.0] * seats
    for deal in range(first, last):
        deck = deck_for(settings.seed, deal)
        paired, plain = 0.0, 0.0
        for lbr_seat in range(seats):
            seeds = [_seed_int("lbr-seat", settings.seed, deal, lbr_seat, s) for s in range(seats)]
            won, base, took, showdown = lbr.play_table(
                deck,
                lbr_seat,
                stack,
                config,
                seeds,
                random.Random(_seed_int("lbr-probe", settings.seed, deal, lbr_seat)),
                np.random.default_rng(_seed_int("lbr-cards", settings.seed, deal, lbr_seat)),
            )
            paired += won - base
            plain += won
            result.positions[lbr_seat] += won - base
            result.took_over += took
            result.showdowns += showdown
        paired /= seats
        plain /= seats
        result.deals += 1
        result.total += paired
        result.total_squares += paired * paired
        result.plain += plain
        result.plain_squares += plain * plain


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
    if settings.seats > 2:
        return _table_report(spec, settings, result, code)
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
        "settings": {k: v for k, v in asdict(settings).items() if k != "seats"},
        "policy": describe_policy(spec),
        "engine": engine_identity(),
        "software": {k: code[k] for k in ("python", "numpy", "commit", "dirty")},
        "result": result.summary(),
    }


TABLE_METHOD = {
    "name": "local best response from heads-up (after Lisý and Bowling, 2017)",
    "deviator": "LBR sits in one seat and the policy in every other; LBR plays the policy's own strategy until every opponent but one has folded, then the local best response against that opponent",
    "ranges": "one per opponent, kept from its own actions since the deal, without the cards the other opponents hold",
    "value": "LBR's winnings less those of the same seat when the policy plays the same hand with the same draws in every seat; that hand is played only when LBR took over, since otherwise it is the same hand",
    "why_paired": "the policy against copies of itself wins nothing on average over the seats of a deal, so the paired value estimates the same gain with less variance; the plain winnings are reported beside it",
}
"""How the table measure works, beside the heads-up method's other entries."""


def _table_report(spec: str, settings: LbrSettings, result: LbrResult, code: dict[str, Any]) -> dict[str, Any]:
    from rivermind.bots.match import describe_policy

    from .train import engine_identity

    return {
        "format": FORMAT,
        "kind": KIND,
        "method": {
            **TABLE_METHOD,
            "raises": [*settings.sizes, "all-in"],
            "raise_unit": "fractions of the called pot",
            "equity": f"exact on the flop, turn and river; {settings.samples} random boards before the flop",
            "assumes": "the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy",
            "raise_equity": "a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range",
            "known_advantage": "LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities",
            "known_gaps": "LBR never deviates while two or more opponents are in, and a decision the policy hands to RiverMind Easy (nine seats) leaves that opponent's range as it was",
        },
        "game": {
            "rules": f"no-limit Texas hold'em, 52-card deck, {settings.seats} seats, no ante (docs/rules.md)",
            "seats": settings.seats,
            "blinds": [settings.small_blind, settings.big_blind],
            "stack_bb": settings.stack_bb,
            "format": f"each deal played {settings.seats} times, LBR once in every seat with the button at seat 0, fresh stacks each hand",
            "interval": "95%, normal approximation over deals, every seat of a deal together",
        },
        "seed": settings.seed,
        "settings": asdict(settings),
        "policy": describe_policy(spec),
        "engine": engine_identity(),
        "software": {k: code[k] for k in ("python", "numpy", "commit", "dirty")},
        "result": result.summary(),
    }


def seats_of(report: dict[str, Any]) -> int:
    """The table size an LBR report measured (heads-up reports do not say)."""
    return int(report.get("settings", {}).get("seats", 2))


def comparable(a: dict[str, Any], b: dict[str, Any]) -> list[str]:
    """What makes two LBR reports measure differently, apart from their deals and seeds; empty when they can be compared."""
    differ = []
    if a.get("kind") != KIND or b.get("kind") != KIND:
        return ["not both LBR reports"]
    if seats_of(a) != seats_of(b):
        differ.append("seats")
    if a["method"] != b["method"]:
        differ.append("method")
    for key in ("blinds", "stack_bb"):
        if a["game"].get(key) != b["game"].get(key):
            differ.append(key)
    for key in ("sizes", "samples"):
        if a["settings"].get(key) != b["settings"].get(key):
            differ.append(key)
    return differ


def check(candidate: dict[str, Any], incumbent: dict[str, Any]) -> dict[str, Any]:
    """The promotion gate's LBR rule (P9.1): a replacement may not be more exploitable than the incumbent's interval allows.

    ``passed`` when the candidate's LBR result is at most the upper end of
    the incumbent's 95% interval, ``failed`` when the candidate's whole
    interval lies above it, and ``inconclusive`` otherwise. The two reports
    must measure the same way (``comparable``).
    """
    differ = comparable(candidate, incumbent)
    if differ:
        raise ValueError(f"the LBR reports were not measured alike: {', '.join(differ)} differ")
    value = candidate["result"]["lbr_bb_per_100"]
    lo, hi = candidate["result"]["ci95_bb_per_100"]
    ceiling = incumbent["result"]["ci95_bb_per_100"][1]
    outcome = "passed" if value <= ceiling else "failed" if lo > ceiling else "inconclusive"
    return {
        "lbr_bb_per_100": value,
        "ci95_bb_per_100": [lo, hi],
        "incumbent_lbr_bb_per_100": incumbent["result"]["lbr_bb_per_100"],
        "incumbent_ci95_bb_per_100": incumbent["result"]["ci95_bb_per_100"],
        "passed": outcome == "passed",
        "outcome": outcome,
    }


def render_markdown(report: dict[str, Any], *, name: str, command: str) -> str:
    r = report["result"]
    s = report["settings"]
    policy = report["policy"]
    lo, hi = r["ci95_bb_per_100"]
    seats = s.get("seats", 2)
    served = policy.get("spec") == "bundle" or (policy.get("spec") == "nine" and policy.get("kind") == "bundle")
    where = f" at {seats} seats" if seats > 2 else ""
    lines = [
        f"# LBR: {name}",
        "",
        (
            f"Local best response{where} against the {'serving bundle' if served else 'checkpoint'} "
            f"`{policy.get('bundle') or policy.get('checkpoint') or policy.get('model')}` ({policy.get('iteration') or 0:,} iterations), "
            f"{r['deals']:,} deals ({r['hands']:,} hands) at {s['stack_bb']} big blinds, seed {s['seed']}."
        ),
        "",
    ]
    if seats > 2:
        plo, phi = r["plain_ci95_bb_per_100"]
        lines += [
            (
                f"**LBR wins {r['lbr_bb_per_100']:+.2f} bb/100 ({lo:+.2f} to {hi:+.2f}) more than the policy in its seat, {r['mbb_per_hand']:+.1f} mbb a hand.** "
                "That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy."
                f" Its plain winnings were {r['plain_bb_per_100']:+.2f} bb/100 ({plo:+.2f} to {phi:+.2f}); LBR played its own decisions in {100 * r['took_over_share']:.1f}% of hands."
            ),
            "",
            "| LBR's seat | bb/100 more than the policy |",
            "| --- | --- |",
            *[f"| {k} | {v:+.2f} |" for k, v in r["positions_bb_per_100"].items()],
            "",
        ]
    else:
        lines += [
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
        ]
    lines += [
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
    "TABLE_METHOD",
    "check",
    "comparable",
    "position_names",
    "seats_of",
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
