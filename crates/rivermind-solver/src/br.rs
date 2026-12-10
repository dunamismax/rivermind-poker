//! Full best-response calculator and the exploitability measure.
//!
//! Deliberately separate from the CFR traversal: this walks the tree against a *fixed*
//! strategy profile and takes a per-combo maximum at the best-responder's nodes, so it
//! is an independent check on the solver rather than a byproduct of it.
//!
//! # Exploitability
//!
//! With the net-chips zero-sum convention from [`crate::game`], a player's
//! best-response value against an equilibrium is exactly the game value for that player,
//! and the two game values sum to zero. So
//!
//! ```text
//! exploitability = BR_value(player 0) + BR_value(player 1)
//! ```
//!
//! is non-negative, and is **0 exactly at Nash**. Each term on its own is that player's
//! best-response value, not their gain, but the sum is the total gain because the two
//! equilibrium values cancel. Reported in chips and as a percentage of
//! [`crate::game::Game::root_pot`], the pot a human would quote the number against.
//!
//! Values are divided by [`crate::game::Game::normalizer`] to come out as chips per
//! hand rather than chips times total joint range mass.
//!
//! In a raked game the two terminal utilities sum to minus the rake instead of zero, so
//! the sum is offset by the expected rake and no longer bottoms out at 0. Compare it
//! against the raked game's own floor, or solve rake-free to check convergence.
//!
//! # NashConv, when the game is general-sum
//!
//! Under a tournament (ICM) payoff map the two utilities sum to a number that varies
//! from terminal to terminal rather than a constant one, and whose sign is not fixed
//! either -- equity leaks to the frozen field when the hand pushes the two stacks
//! apart and drains from it when the hand pulls them together
//! ([`crate::game::Game::zero_sum`] returns `false`). So `BR_0 + BR_1` is not an
//! exploitability, not an upper bound, and not offset by anything you can subtract. What is still well defined is each player's **unilateral
//! gain**
//!
//! ```text
//! gain_i = BR_value(i) - EV(i)
//! ```
//!
//! That is how much player `i` picks up by deviating alone while the opponent keeps
//! playing the profile. [`ExploitReport::gain`] holds the pair and [`ExploitReport::chips`]
//! their sum, **NashConv**. In a zero-sum game `EV_0 + EV_1 == 0`, so NashConv is
//! numerically the figure this module has always reported: `gain` is then exactly `br`,
//! and the chip path takes that branch without the two extra walks, bit for bit.
//!
//! What NashConv certifies, and what it does not. It measures one profile: at zero,
//! neither player can improve unilaterally, which is a Nash equilibrium of the
//! general-sum game. It is **not** a guaranteed minimum EV - a general-sum equilibrium
//! has no value in the minimax sense, the equilibrium need not be unique, and two
//! equilibria of the same spot can pay differently. Two consequences that get reported
//! as bugs and are not: adding a bet size can lower *both* players' EV, and playing the
//! equilibrium against an opponent's mistake can lose you equity.
//!
//! # Exploitability under a node lock
//!
//! A locked node ([`crate::game::Game::locked_strategy`]) is not a decision the best
//! responder gets to make: the walk follows the frozen distribution there instead of
//! taking the per-combo maximum. So with locks in play the number above is
//! exploitability **of and against the locked profile**:
//!
//! * The unlocked player best-responds normally, over the whole tree.
//! * The locked player best-responds only where it is still free; at a locked node it
//!   must keep playing the frozen distribution.
//!
//! The locked game is still zero-sum and still has a value, so the sum is still
//! non-negative and still reaches **0 exactly at an equilibrium of the constrained
//! game** — which is the thing the solver is now solving for. It is *not* comparable
//! with the unlocked spot's exploitability: a profile that is unexploitable given the
//! lock is generally very exploitable without it, and that gap is the cost of the lock,
//! not a convergence failure.

#[cfg(feature = "parallel")]
use rayon::prelude::*;

#[cfg(feature = "parallel")]
use crate::cfr::PAR_MIN_OUTCOMES;
use crate::cfr::{read_write, Scratch};
use crate::game::{Game, NodeInfo};

/// Read access to one fixed strategy profile — typically a solver's average strategy.
pub trait StrategyProfile: Sync {
    /// Writes the acting player's action probabilities at decision node `node` into
    /// `out`, action-major (`out[a * combo_count + i]`), length
    /// `num_actions * combo_count(node, acting_player)`. Each combo's entries must sum
    /// to 1.
    fn strategy_into(&self, node: u32, out: &mut [f32]);
}

/// A uniform-random profile, useful as a sanity baseline.
pub struct UniformProfile<'a, G: Game>(pub &'a G);

impl<G: Game + Sync> StrategyProfile for UniformProfile<'_, G> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        let NodeInfo::Decision { num_actions, .. } = self.0.node(node) else {
            panic!("strategy_into on a non-decision node {node}");
        };
        out.fill(1.0 / num_actions as f32);
    }
}

/// Result of an exploitability measurement, all figures in chips per hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExploitReport {
    /// Best-response value for each player against the profile: `[player 0, player 1]`.
    pub br: [f32; 2],
    /// Each player's unilateral gain, `br[i] - EV(i)`: what they win by deviating on
    /// their own. In a zero-sum game the two equilibrium values cancel in the sum, so
    /// this is exactly `br` and is produced without the extra walks.
    pub gain: [f32; 2],
    /// `gain[0] + gain[1]`. The total exploitability in a zero-sum game (where it also
    /// equals `br[0] + br[1]`); **NashConv** in a general-sum one. Zero at equilibrium.
    pub chips: f32,
    /// `chips` as a percentage of the root pot.
    pub pct_of_pot: f32,
}

/// Value to `hero` of best-responding to `profile`, in chips per hand.
pub fn best_response_value<G: Game + Sync, P: StrategyProfile>(game: &G, hero: u8, profile: &P) -> f32 {
    root_value(game, hero, profile, true)
}

/// Computes `hero`'s exact best-response value (chips per hand) AND records `hero`'s
/// pure best-response strategy (action-major `Vec<f32>`) at every unlocked `hero`
/// decision node reached in the tree.
///
/// Locked `hero` nodes keep their frozen distribution and are not overwritten in the
/// returned policy map.
pub fn best_response_policy<G: Game + Sync, P: StrategyProfile>(
    game: &G,
    hero: u8,
    profile: &P,
) -> (f32, Vec<(u32, Vec<f32>)>) {
    let root = game.root();
    let hn = game.combo_count(root, hero);
    let mut values = vec![0.0f32; hn];
    let mut policy = Vec::new();
    let opp_reach = game.root_weights(1 - hero);
    let on = opp_reach.len();

    let mut br = Br { game, profile, scratch: Scratch::new(), maximize: true, record: Some(&mut policy), fork: true };
    let o_off = br.scratch.alloc(on);
    let v_off = br.scratch.alloc(hn);
    br.scratch.buf[o_off..o_off + on].copy_from_slice(opp_reach);
    br.walk(root, hero, o_off, on, v_off, hn);
    values.copy_from_slice(&br.scratch.buf[v_off..v_off + hn]);

    let mut total = 0.0f32;
    for (i, &wi) in game.root_weights(hero).iter().take(hn).enumerate() {
        total += wi * values[i];
    }
    (total / game.normalizer(), policy)
}

/// Value to `hero` when both players follow `profile`, in chips per hand.
pub fn expected_value<G: Game + Sync, P: StrategyProfile>(game: &G, hero: u8, profile: &P) -> f32 {
    root_value(game, hero, profile, false)
}

/// Best-response values for both players plus the exploitability of `profile`.
pub fn exploitability<G: Game + Sync, P: StrategyProfile>(game: &G, profile: &P) -> ExploitReport {
    let br = [best_response_value(game, 0, profile), best_response_value(game, 1, profile)];
    // Zero-sum: `EV_0 + EV_1 == 0`, so `gain[0] + gain[1] == br[0] + br[1]` exactly and
    // the two expected-value walks would only recompute a cancelling pair. Taking this
    // branch is what keeps every chip solve bit-identical to before `gain` existed.
    let gain = if game.zero_sum() {
        debug_assert!(
            br[0] + br[1] >= -1e-3,
            "zero-sum exploitability cannot be negative: br {br:?} (sum {})",
            br[0] + br[1]
        );
        br
    } else {
        let g = [br[0] - expected_value(game, 0, profile), br[1] - expected_value(game, 1, profile)];
        debug_assert!(
            g[0] >= -1e-3 && g[1] >= -1e-3,
            "a unilateral best response cannot lose to the profile it deviates from: gain {g:?}"
        );
        g
    };
    let chips = gain[0] + gain[1];
    ExploitReport { br, gain, chips, pct_of_pot: 100.0 * chips / game.root_pot() }
}

/// Hero's per-combo counterfactual value vector for the subtree rooted at `node`.
///
/// `opp_reach` is the opponent's reach vector *at `node`* (range weights times every
/// opponent action probability and chance weight on the path to it), length
/// `combo_count(node, 1 - hero)`; `out` has `combo_count(node, hero)` entries and is
/// overwritten. `maximize` picks between best-responding at hero's nodes and following
/// `profile` there.
///
/// Values are raw counterfactual chips — not divided by [`Game::normalizer`] and not by
/// the opponent mass compatible with each hero combo. Divide by the latter to get a
/// per-combo EV, or dot with hero's own reach and divide by the normalizer to get a
/// scalar in chips per hand (which is what [`expected_value`] does).
pub fn subtree_values<G: Game + Sync, P: StrategyProfile>(
    game: &G,
    node: u32,
    hero: u8,
    profile: &P,
    opp_reach: &[f32],
    maximize: bool,
    out: &mut [f32],
) {
    debug_assert_eq!(opp_reach.len(), game.combo_count(node, 1 - hero));
    debug_assert_eq!(out.len(), game.combo_count(node, hero));
    let (on, hn) = (opp_reach.len(), out.len());

    let mut br = Br { game, profile, scratch: Scratch::new(), maximize, record: None, fork: true };
    let o_off = br.scratch.alloc(on);
    let v_off = br.scratch.alloc(hn);
    br.scratch.buf[o_off..o_off + on].copy_from_slice(opp_reach);
    br.walk(node, hero, o_off, on, v_off, hn);
    out.copy_from_slice(&br.scratch.buf[v_off..v_off + hn]);
}

fn root_value<G: Game + Sync, P: StrategyProfile>(game: &G, hero: u8, profile: &P, maximize: bool) -> f32 {
    let root = game.root();
    let hn = game.combo_count(root, hero);
    let mut values = vec![0.0f32; hn];
    subtree_values(game, root, hero, profile, game.root_weights(1 - hero), maximize, &mut values);

    let mut total = 0.0f32;
    for (i, &wi) in game.root_weights(hero).iter().take(hn).enumerate() {
        total += wi * values[i];
    }
    total / game.normalizer()
}

/// Recorded pure best-response policy: `(node_id, action_major_strategy)` entries.
type PolicyEntries = Vec<(u32, Vec<f32>)>;

struct Br<'a, G: Game, P: StrategyProfile> {
    game: &'a G,
    profile: &'a P,
    scratch: Scratch,
    maximize: bool,
    record: Option<&'a mut PolicyEntries>,
    #[cfg_attr(not(feature = "parallel"), allow(dead_code))]
    fork: bool,
}

impl<G: Game + Sync, P: StrategyProfile> Br<'_, G, P> {
    /// Fills `scratch[sig .. sig + size]` with the acting player's strategy at `node`:
    /// the lock when the node is locked, `profile`'s answer otherwise.
    ///
    /// The lock wins over the profile because it belongs to the *game*, not the profile —
    /// so `exploitability` is well defined for any profile handed in, including one that
    /// knows nothing about locking.
    fn fill_strategy(&mut self, lock: Option<&[f32]>, node: u32, sig: usize, size: usize) {
        let dst = &mut self.scratch.buf[sig..sig + size];
        match lock {
            Some(lock) => {
                assert!(
                    lock.len() == size,
                    "node {node}: locked strategy has {} entries, expected {size} — see \
                     Game::locked_strategy",
                    lock.len()
                );
                dst.copy_from_slice(lock);
            }
            None => self.profile.strategy_into(node, dst),
        }
    }

    /// Writes hero's counterfactual value vector for the subtree at `node` into
    /// `scratch[out .. out + hn]`. Hero's own reach is never needed: at hero's nodes we
    /// either maximize per combo or weight by hero's own strategy.
    fn walk(&mut self, node: u32, hero: u8, o_off: usize, on: usize, out: usize, hn: usize) {
        // Exact for read-only CFV/BR traversals: when every opponent combo has zero reach
        // into this subtree, every terminal payoff is identically zero.
        if self.record.is_none() && self.scratch.buf[o_off..o_off + on].iter().all(|&r| r == 0.0) {
            self.scratch.zero(out, hn);
            return;
        }
        let g = self.game;
        match g.node(node) {
            NodeInfo::Terminal => {
                let (r, w) = read_write(&mut self.scratch.buf, o_off, on, out, hn);
                g.terminal_utility(node, hero, r, w);
            }
            #[cfg(feature = "parallel")]
            NodeInfo::Chance { num_outcomes } if self.fork && num_outcomes >= PAR_MIN_OUTCOMES => {
                let profile = self.profile;
                let maximize = self.maximize;
                let parent_opp: &[f32] = &self.scratch.buf[o_off..o_off + on];
                if let Some(rec) = self.record.as_deref_mut() {
                    let results: Vec<(Vec<f32>, PolicyEntries)> = (0..num_outcomes)
                        .into_par_iter()
                        .map_init(Scratch::new, |sc, k| {
                            let edge = g.chance_outcome(node, k);
                            let map_h = edge.parent_of_child[hero as usize];
                            let map_o = edge.parent_of_child[(1 - hero) as usize];
                            let (chn, con) = (map_h.len(), map_o.len());
                            sc.top = 0;
                            let co = sc.alloc(con);
                            let cout = sc.alloc(chn);
                            for (t, &p) in map_o.iter().enumerate() {
                                sc.buf[co + t] = parent_opp[p as usize] * edge.weight;
                            }
                            let mut local_policy = Vec::new();
                            let mut child_br = Br {
                                game: g,
                                profile,
                                scratch: Scratch { buf: std::mem::take(&mut sc.buf), top: sc.top },
                                maximize,
                                record: Some(&mut local_policy),
                                fork: false,
                            };
                            child_br.walk(edge.child, hero, co, con, cout, chn);
                            let vals = child_br.scratch.buf[cout..cout + chn].to_vec();
                            sc.buf = child_br.scratch.buf;
                            (vals, local_policy)
                        })
                        .collect();

                    self.scratch.zero(out, hn);
                    let out_slice = &mut self.scratch.buf[out..out + hn];
                    for (k, (vals, local_policy)) in results.into_iter().enumerate() {
                        let map_h = g.chance_outcome(node, k).parent_of_child[hero as usize];
                        for (t, &p) in map_h.iter().enumerate() {
                            out_slice[p as usize] += vals[t];
                        }
                        rec.extend(local_policy);
                    }
                } else {
                    let num_canon = g.chance_canonical_count(node);
                    let results: Vec<Vec<f32>> = (0..num_canon)
                        .into_par_iter()
                        .map_init(Scratch::new, |sc, rep| {
                            let edge = g.chance_canonical_outcome(node, rep);
                            let map_h = edge.parent_of_child[hero as usize];
                            let map_o = edge.parent_of_child[(1 - hero) as usize];
                            let (chn, con) = (map_h.len(), map_o.len());
                            sc.top = 0;
                            let co = sc.alloc(con);
                            let cout = sc.alloc(chn);
                            for (t, &p) in map_o.iter().enumerate() {
                                sc.buf[co + t] = parent_opp[p as usize] * edge.weight;
                            }
                            let mut child_br = Br {
                                game: g,
                                profile,
                                scratch: Scratch { buf: std::mem::take(&mut sc.buf), top: sc.top },
                                maximize,
                                record: None,
                                fork: false,
                            };
                            child_br.walk(edge.child, hero, co, con, cout, chn);
                            let vals = child_br.scratch.buf[cout..cout + chn].to_vec();
                            sc.buf = child_br.scratch.buf;
                            vals
                        })
                        .collect();

                    // Deterministic sequential reduction in ascending outcome order:
                    // bit-identical to the sequential chance loop across any thread count.
                    self.scratch.zero(out, hn);
                    let out_slice = &mut self.scratch.buf[out..out + hn];
                    for k in 0..num_outcomes {
                        let (rep_idx, map_h) = g.chance_outcome_expand(node, k, hero);
                        let vals = &results[rep_idx];
                        for (t, &p) in map_h.iter().enumerate() {
                            out_slice[p as usize] += vals[t];
                        }
                    }
                }
            }
            NodeInfo::Chance { num_outcomes } => {
                let num_canon = g.chance_canonical_count(node);
                if self.record.is_some() || num_canon == num_outcomes {
                    self.scratch.zero(out, hn);
                    for k in 0..num_outcomes {
                        let edge = g.chance_outcome(node, k);
                        let map_h = edge.parent_of_child[hero as usize];
                        let map_o = edge.parent_of_child[(1 - hero) as usize];
                        let (chn, con) = (map_h.len(), map_o.len());
                        let save = self.scratch.top;
                        let co = self.scratch.alloc(con);
                        let cout = self.scratch.alloc(chn);
                        let (lo, hi) = self.scratch.buf.split_at_mut(co);
                        let opp_src = &lo[o_off..o_off + on];
                        let co_dst = &mut hi[..con];
                        for (t, &p) in map_o.iter().enumerate() {
                            co_dst[t] = opp_src[p as usize] * edge.weight;
                        }
                        self.walk(edge.child, hero, co, con, cout, chn);
                        let (lo, hi) = self.scratch.buf.split_at_mut(cout);
                        let out_dst = &mut lo[out..out + hn];
                        let cout_src = &hi[..chn];
                        for (t, &p) in map_h.iter().enumerate() {
                            out_dst[p as usize] += cout_src[t];
                        }
                        self.scratch.top = save;
                    }
                } else {
                    let base = self.scratch.top;
                    let mut rep_offsets = [0usize; 52];
                    for (rep, slot) in rep_offsets.iter_mut().enumerate().take(num_canon) {
                        let edge = g.chance_canonical_outcome(node, rep);
                        let map_h = edge.parent_of_child[hero as usize];
                        let map_o = edge.parent_of_child[(1 - hero) as usize];
                        let (chn, con) = (map_h.len(), map_o.len());
                        let cout = self.scratch.alloc(chn);
                        *slot = cout;
                        let save = self.scratch.top;
                        let co = self.scratch.alloc(con);
                        {
                            let (lo, hi) = self.scratch.buf.split_at_mut(co);
                            let opp_src = &lo[o_off..o_off + on];
                            let co_dst = &mut hi[..con];
                            for (t, &p) in map_o.iter().enumerate() {
                                co_dst[t] = opp_src[p as usize] * edge.weight;
                            }
                        }
                        self.walk(edge.child, hero, co, con, cout, chn);
                        self.scratch.top = save;
                    }
                    self.scratch.zero(out, hn);
                    let (lo, hi) = self.scratch.buf.split_at_mut(base);
                    let out_dst = &mut lo[out..out + hn];
                    for k in 0..num_outcomes {
                        let (rep_idx, map_h) = g.chance_outcome_expand(node, k, hero);
                        let rep_off = rep_offsets[rep_idx] - base;
                        let vals = &hi[rep_off..rep_off + map_h.len()];
                        for (t, &p) in map_h.iter().enumerate() {
                            out_dst[p as usize] += vals[t];
                        }
                    }
                    self.scratch.top = base;
                }
            }
            NodeInfo::Decision { player, num_actions } if player == hero => {
                let size = num_actions * hn;
                let base = self.scratch.top;
                let evs = self.scratch.alloc(size);
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    self.walk(g.child(node, a), hero, o_off, on, evs + a * hn, hn);
                    self.scratch.top = save;
                }
                // A locked node is not hero's to choose at, even when best-responding —
                // see `Game::locked_strategy` for what that makes exploitability mean.
                let lock = g.locked_strategy(node);
                if self.maximize && lock.is_none() {
                    if let Some(rec) = self.record.as_deref_mut() {
                        let mut strat = vec![0.0f32; size];
                        let (lo, hi) = self.scratch.buf.split_at_mut(evs);
                        let out_dst = &mut lo[out..out + hn];
                        let evs_src = &hi[..size];
                        for i in 0..hn {
                            let mut best_a = 0usize;
                            let mut best = evs_src[i];
                            for a in 1..num_actions {
                                let v = evs_src[a * hn + i];
                                if v > best {
                                    best = v;
                                    best_a = a;
                                }
                            }
                            out_dst[i] = best;
                            strat[best_a * hn + i] = 1.0;
                        }
                        rec.push((node, strat));
                    } else {
                        let (lo, hi) = self.scratch.buf.split_at_mut(evs);
                        let out_dst = &mut lo[out..out + hn];
                        let evs_src = &hi[..size];
                        out_dst.copy_from_slice(&evs_src[..hn]);
                        for a in 1..num_actions {
                            let ev_a = &evs_src[a * hn..(a + 1) * hn];
                            for (dst, &v) in out_dst.iter_mut().zip(ev_a) {
                                if v > *dst {
                                    *dst = v;
                                }
                            }
                        }
                    }
                } else {
                    let sig = self.scratch.alloc(size);
                    self.fill_strategy(lock, node, sig, size);
                    let (lo, hi) = self.scratch.buf.split_at_mut(evs);
                    let out_dst = &mut lo[out..out + hn];
                    let (evs_src, sig_part) = hi.split_at(sig - evs);
                    let sig_src = &sig_part[..size];
                    out_dst.fill(0.0);
                    for a in 0..num_actions {
                        let s_a = &sig_src[a * hn..(a + 1) * hn];
                        let e_a = &evs_src[a * hn..(a + 1) * hn];
                        for ((dst, &s), &e) in out_dst.iter_mut().zip(s_a).zip(e_a) {
                            *dst += s * e;
                        }
                    }
                }
                self.scratch.top = base;
            }
            NodeInfo::Decision { num_actions, .. } => {
                let size = num_actions * on;
                let base = self.scratch.top;
                let sig = self.scratch.alloc(size);
                self.fill_strategy(g.locked_strategy(node), node, sig, size);
                self.scratch.zero(out, hn);
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    let co = self.scratch.alloc(on);
                    let tmp = self.scratch.alloc(hn);
                    {
                        let (lo, hi) = self.scratch.buf.split_at_mut(co);
                        let o_src = &lo[o_off..o_off + on];
                        let s_a = &lo[sig + a * on..sig + (a + 1) * on];
                        let co_dst = &mut hi[..on];
                        for ((dst, &o), &s) in co_dst.iter_mut().zip(o_src).zip(s_a) {
                            *dst = o * s;
                        }
                    }
                    self.walk(g.child(node, a), hero, co, on, tmp, hn);
                    {
                        let (lo, hi) = self.scratch.buf.split_at_mut(tmp);
                        let out_dst = &mut lo[out..out + hn];
                        let tmp_src = &hi[..hn];
                        for (dst, &v) in out_dst.iter_mut().zip(tmp_src) {
                            *dst += v;
                        }
                    }
                    self.scratch.top = save;
                }
                self.scratch.top = base;
            }
        }
    }
}

#[cfg(all(test, feature = "parallel"))]
mod parallel_tests {
    use super::*;
    use crate::cfr::{DcfrParams, Solver};
    use crate::config::{Sizings, SolveConfig};
    use crate::nlhe::NlheGame;

    #[test]
    fn parallel_exploitability_is_bit_identical_across_thread_counts() {
        let mut cfg = SolveConfig {
            board: "Qs Jh 2h 8c".to_string(),
            oop_range: "88+,AJs+,KQs,AQo+".to_string(),
            ip_range: "99+,AJs+,AQo+".to_string(),
            effective_stack: 40.0,
            starting_pot: 6.0,
            raise_cap: 1,
            ..SolveConfig::default()
        };
        cfg.sizings.oop.turn.bet = Sizings::new(&[75.0], false);
        cfg.sizings.ip.turn.bet = Sizings::new(&[75.0], false);
        cfg.sizings.oop.river.bet = Sizings::new(&[75.0], true);
        cfg.sizings.ip.river.bet = Sizings::new(&[75.0], true);

        let game = NlheGame::new(&cfg).expect("builds");
        let mut solver = Solver::new(game);
        solver.run(30, &DcfrParams::from_config(&cfg), 0, |_, _, _| {});

        let measure = |threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("pool");
            pool.install(|| {
                let expl = solver.exploitability();
                let ev0 = solver.expected_value(0);
                let ev1 = solver.expected_value(1);
                let (br0, pol0) = best_response_policy(solver.game(), 0, &solver.average());
                (expl, ev0, ev1, br0, pol0)
            })
        };

        let (e1, v0_1, v1_1, br0_1, pol0_1) = measure(1);
        for n in [2usize, 4] {
            let (en, v0_n, v1_n, br0_n, pol0_n) = measure(n);
            assert_eq!(e1.br[0].to_bits(), en.br[0].to_bits(), "br[0] bits differ at {n} threads");
            assert_eq!(e1.br[1].to_bits(), en.br[1].to_bits(), "br[1] bits differ at {n} threads");
            assert_eq!(e1.chips.to_bits(), en.chips.to_bits(), "chips bits differ at {n} threads");
            assert_eq!(v0_1.to_bits(), v0_n.to_bits(), "ev0 bits differ at {n} threads");
            assert_eq!(v1_1.to_bits(), v1_n.to_bits(), "ev1 bits differ at {n} threads");
            assert_eq!(br0_1.to_bits(), br0_n.to_bits(), "br_policy val differs at {n} threads");
            assert_eq!(pol0_1, pol0_n, "br_policy differs at {n} threads");
        }
    }
}
