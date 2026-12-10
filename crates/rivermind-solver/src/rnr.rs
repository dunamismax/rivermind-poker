//! Restricted Nash Response ("Trust the Read") bounded exploitative solver.
//!
//! Implements the exact extensive-form Restricted Nash Response (RNR) game of
//! Johanson, Zinkevich & Bowling (NeurIPS 2007, "Computing Robust
//! Counter-Strategies"):
//!
//! * A **profiled villain** (`villain ∈ {0, 1}`) plays a fixed **read** strategy
//!   `σ_read` (typically a baseline equilibrium overlaid with one or more saved
//!   player-profile node locks) with probability `p = trust ∈ [0, 1]`, or is
//!   completely **free** (`σ_free`, unconstrained CFR learner) with probability
//!   `1 - p`.
//! * Nature chooses READ vs FREE at the root before any postflop action. Villain
//!   knows which type it is; Hero (`hero = 1 - villain`) does not, so Hero's
//!   equilibrium strategy implicitly performs exact Bayesian belief updating along
//!   every line in the tree. If Villain takes an action that `σ_read` never takes,
//!   Hero automatically plays defensively against the FREE opponent on that branch.
//! * Because terminal counterfactual values are linear in the opponent reach
//!   vector, Hero's CFR pass carries stacked reaches `[o_read | o_free]` and
//!   evaluates terminals against `p · o_read + (1 - p) · o_free` in one traversal.
//! * Because `σ_read` is fixed, only Hero and the FREE villain learn — their
//!   decision nodes are disjoint, so `RnrSolver` uses the exact same memory
//!   footprint (`1×`) and `2` traversals per iteration as a standard [`crate::cfr::Solver`].
//!
//! # Guarantees
//!
//! * `trust = 0.0`: reproduces the unlocked equilibrium (bit-identical to
//!   [`crate::cfr::Solver`] on the unlocked game).
//! * `trust = 1.0`: matches the exact max-exploit best response against `σ_read`
//!   ([`crate::br::best_response_policy`]).
//! * For `0 < trust < 1`: maximizes `p · EV(σ_h, σ_read) + (1 - p) · min_{σ_free} EV(σ_h, σ_free)`,
//!   tracing the Pareto-optimal frontier where both EV against the read and
//!   worst-case exploitability (measured strictly by [`crate::br`]) rise
//!   monotonically with `trust`.
//! * Thread-count deterministic: parallel chance-node traversal uses the same
//!   parallel-map / ascending-order sequential-reduce pattern as [`crate::cfr`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(feature = "parallel")]
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::br::{self, StrategyProfile};
use crate::cfr::{
    accumulate, accumulate_pcfr, lock_of, node_value, read_write, regret_matching, regret_matching_predictive,
    stochastic_seed, Algorithm, Array, DcfrParams, Scratch, Slots, StorageMode, Store, SEED_TAG_DISCOUNT,
    SEED_TAG_PREDS, SEED_TAG_REGRETS, SEED_TAG_STRAT,
};
#[cfg(feature = "parallel")]
use crate::cfr::{ArrayPtr, PAR_MIN_OUTCOMES};
use crate::game::{Game, NodeInfo};

/// Default 5-point trust sweep grid: pure GTO (`0%`), three bounded exploitative
/// operating points (`25%`, `50%`, `75%`), and full max-exploit (`100%`).
pub const DEFAULT_SWEEP_TRUSTS: [f32; 5] = [0.0, 0.25, 0.50, 0.75, 1.0];

/// Convergence measurement of an RNR trust game, produced by independent
/// best-response walks (`engine::br` + exact mixture best response).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RnrConvergence {
    /// Hero's unilateral best-response gain against the trust-weighted mixture, in chips.
    pub hero_gap_chips: f32,
    /// Free Villain's unilateral best-response gain against Hero, in chips.
    pub free_villain_gap_chips: f32,
    /// Weighted total RNR game gap `hero_gap + (1 - trust) * free_villain_gap`, in chips.
    pub chips: f32,
    /// `chips` expressed as a percentage of the root pot.
    pub pct_of_pot: f32,
}

/// Complete measured readout of one RNR trust level, every figure computed by
/// independent best-response and expected-value traversals (`D-1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RnrReadout {
    /// Trust dial value in `[0.0, 1.0]` (`0.0` = GTO, `1.0` = max-exploit).
    pub trust: f32,
    /// Exploiting hero (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Profiled villain (`1 - hero`).
    pub villain: u8,
    /// True whenever `trust > 0.0` (the strategy deviates from GTO to exploit a read).
    pub is_exploitative: bool,
    /// `"chips"` for cash games, `"cste"` for Tournament ICM.
    pub payoff_unit: String,
    /// True for rake-free zero-sum chip games; false for raked cash or Tournament ICM.
    pub zero_sum: bool,
    /// CFR iterations run for this trust level (`0` when evaluated directly from a
    /// pre-solved GTO baseline or exact `trust = 1.0` best-response policy).
    pub iterations: u64,
    /// Measured convergence gap of the RNR trust game itself, in chips / CSTE.
    pub rnr_exploitability_chips: f32,
    /// Measured convergence gap of the RNR trust game, in `%` of root pot.
    pub rnr_exploitability_pct_of_pot: f32,
    /// Hero's EV when Villain plays the read profile (`σ_read`).
    pub hero_ev_vs_read: f32,
    /// Hero's unlocked GTO baseline EV when Villain plays the read profile (`σ_read`).
    pub gto_ev_vs_read: f32,
    /// Extra EV Hero captures over GTO when the read holds (`hero_ev_vs_read - gto_ev_vs_read`).
    pub ev_gain_chips: f32,
    /// `ev_gain_chips` expressed as a percentage of the root pot.
    pub ev_gain_pct_of_pot: f32,
    /// Hero's baseline equilibrium EV in the unlocked game.
    pub gto_hero_ev: f32,
    /// Villain's EV when abandoning the read and playing an unconstrained best response
    /// against Hero's RNR strategy in the unlocked game.
    pub villain_br_ev: f32,
    /// Hero's worst-case EV if Villain ignores the read and maximally counter-exploits Hero.
    pub hero_worst_case_ev: f32,
    /// Worst-case cost relative to GTO (`max(0, gto_hero_ev - hero_worst_case_ev)`):
    /// how much Hero can lose below equilibrium if the read is completely wrong.
    pub worst_case_cost_chips: f32,
    /// `worst_case_cost_chips` expressed as a percentage of the root pot.
    pub worst_case_cost_pct_of_pot: f32,
}

/// Summary returned when [`RnrSolver::run_with_cancel`] exits.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RnrRunOutcome {
    /// Iterations completed in this call.
    pub iterations_run: u64,
    /// Cumulative iterations completed since the last average restart.
    pub total_iterations: u64,
    /// True if stopped early via the cancellation flag.
    pub cancelled: bool,
    /// True if stopped early because RNR convergence met `target_pct`.
    pub reached_target: bool,
    /// Final measured RNR convergence gap.
    pub convergence: RnrConvergence,
}

/// Vector-form Restricted Nash Response solver over any [`Game`] and fixed read
/// [`StrategyProfile`].
pub struct RnrSolver<G: Game, P: StrategyProfile> {
    game: G,
    read_profile: P,
    villain: u8,
    hero: u8,
    trust: f32,
    offsets: Vec<u32>,
    sizes: Vec<u32>,
    regrets: Array,
    strat_sum: Array,
    preds: Option<Array>,
    scratch: Scratch,
    codec: Vec<f32>,
    mode: StorageMode,
    stochastic_rounding: bool,
    iteration: u64,
}

impl<G: Game, P: StrategyProfile> RnrSolver<G, P> {
    /// Constructs a new RNR solver in [`StorageMode::F32`].
    ///
    /// `game` must be the **unlocked** game (no profile locks frozen onto `game`,
    /// and every decision node canonical — build NLHE games with
    /// [`crate::nlhe::NlheGame::new_with_iso`]`(&unlocked_cfg, false)`).
    pub fn new(game: G, villain: u8, read_profile: P, trust: f32) -> Result<Self, String> {
        Self::new_with_storage(game, villain, read_profile, trust, StorageMode::F32)
    }

    /// Constructs a new RNR solver with an explicit [`StorageMode`].
    pub fn new_with_storage(
        game: G,
        villain: u8,
        read_profile: P,
        trust: f32,
        mode: StorageMode,
    ) -> Result<Self, String> {
        if villain > 1 {
            return Err(format!("villain must be 0 (OOP) or 1 (IP), got {villain}"));
        }
        if !trust.is_finite() || !(0.0..=1.0).contains(&trust) {
            return Err(format!("trust must be a finite number in [0.0, 1.0], got {trust}"));
        }
        let n = game.num_nodes();
        let mut offsets = vec![u32::MAX; n];
        let mut sizes = vec![0u32; n];
        let mut total = 0usize;
        for node in 0..n {
            if let NodeInfo::Decision { player, num_actions } = game.node(node as u32) {
                if !game.is_canonical_node(node as u32) {
                    return Err(format!(
                        "RnrSolver requires non-isomorphic games so arbitrary asymmetric profile reads stay exact \
                         (node {node} is non-canonical; build with NlheGame::new_with_iso(&cfg, false))"
                    ));
                }
                let size = num_actions.saturating_mul(game.combo_count(node as u32, player));
                let want = total.saturating_add(size);
                if want >= u32::MAX as usize {
                    return Err(format!(
                        "tree too large for RNR storage: {want} entries exceed u32 addressing at node {node}"
                    ));
                }
                offsets[node] = total as u32;
                sizes[node] = size as u32;
                total += size;
            }
        }
        Ok(RnrSolver {
            game,
            read_profile,
            villain,
            hero: 1 - villain,
            trust,
            offsets,
            sizes,
            regrets: Array::new(mode, total, n),
            strat_sum: Array::new(mode, total, n),
            preds: None,
            scratch: Scratch::new(),
            codec: Vec::new(),
            mode,
            stochastic_rounding: false,
            iteration: 0,
        })
    }

    /// Borrows the underlying unlocked game.
    pub fn game(&self) -> &G {
        &self.game
    }

    /// Borrows the villain's fixed read profile.
    pub fn read_profile(&self) -> &P {
        &self.read_profile
    }

    /// The profiled villain (`0` = OOP, `1` = IP).
    pub fn villain(&self) -> u8 {
        self.villain
    }

    /// The exploiting hero (`1 - villain`).
    pub fn hero(&self) -> u8 {
        self.hero
    }

    /// Current trust probability `p ∈ [0.0, 1.0]`.
    pub fn trust(&self) -> f32 {
        self.trust
    }

    /// Iterations completed since construction or the last [`RnrSolver::restart_averages`].
    pub fn iterations(&self) -> u64 {
        self.iteration
    }

    /// Enables or disables deterministic stochastic rounding for [`StorageMode::I16`].
    pub fn set_stochastic_rounding(&mut self, enabled: bool) {
        self.stochastic_rounding = enabled;
    }

    /// Bytes held by the solver's accumulator arrays (`regrets`, `strat_sum`, optional `preds`).
    pub fn storage_bytes(&self) -> usize {
        self.regrets.bytes() + self.strat_sum.bytes() + self.preds.as_ref().map_or(0, Array::bytes)
    }

    /// Warm-restarts solving at a new trust dial value `next_trust ∈ [0.0, 1.0]`:
    /// keeps current regrets to accelerate convergence along a trust sweep, clears
    /// cumulative average strategies so prior-game iterates do not contaminate the
    /// new equilibrium, and resets the DCFR iteration counter to `0`.
    pub fn restart_averages(&mut self, next_trust: f32) -> Result<(), String> {
        if !next_trust.is_finite() || !(0.0..=1.0).contains(&next_trust) {
            return Err(format!("trust must be a finite number in [0.0, 1.0], got {next_trust}"));
        }
        self.trust = next_trust;
        self.strat_sum.clear();
        if let Some(preds) = self.preds.as_mut() {
            preds.clear();
        }
        self.iteration = 0;
        Ok(())
    }

    /// Normalizes the cumulative average strategy at decision `node` into `out`
    /// (action-major `[a * combo_count + i]`).
    ///
    /// At hero decision nodes this is Hero's RNR strategy; at villain decision nodes
    /// this is the FREE villain's counter-strategy.
    pub fn average_strategy_into(&self, node: u32, out: &mut [f32]) {
        let NodeInfo::Decision { player, num_actions } = self.game.node(node) else {
            panic!("average_strategy_into on non-decision node {node}");
        };
        let n_combo = self.game.combo_count(node, player);
        let size = num_actions * n_combo;
        if let Some(lock) = lock_of(&self.game, node, size) {
            out[..size].copy_from_slice(lock);
            return;
        }
        let off = self.offsets[node as usize] as usize;
        self.strat_sum.decode_into(node, off, &mut out[..size]);
        normalize_strategy_columns(&mut out[..size], num_actions, n_combo);
    }

    /// Allocates and returns the average strategy at decision `node`.
    pub fn average_strategy(&self, node: u32) -> Vec<f32> {
        let NodeInfo::Decision { player, num_actions } = self.game.node(node) else {
            panic!("average_strategy on non-decision node {node}");
        };
        let size = num_actions * self.game.combo_count(node, player);
        let mut out = vec![0.0; size];
        self.average_strategy_into(node, &mut out);
        out
    }

    /// Extracts Hero's average strategy for every Hero decision node in the tree.
    pub fn hero_strategies(&self) -> HashMap<u32, Vec<f32>> {
        let mut map = HashMap::new();
        for node in 0..self.game.num_nodes() as u32 {
            if let NodeInfo::Decision { player, .. } = self.game.node(node) {
                if player == self.hero {
                    map.insert(node, self.average_strategy(node));
                }
            }
        }
        map
    }

    /// View of `(Hero RNR average, Free Villain average)` as a [`StrategyProfile`].
    pub fn average(&self) -> RnrAverageProfile<'_, G, P> {
        RnrAverageProfile { solver: self }
    }

    fn discount(&mut self, params: &DcfrParams) {
        let t = self.iteration as f64;
        let strat = (t / (t + 1.0)).powf(params.gamma) as f32;
        self.strat_sum.scale_all(strat);
        if matches!(params.algorithm, Algorithm::CfrPlus | Algorithm::PcfrPlus) {
            return;
        }
        let pos = {
            let ta = t.powf(params.alpha);
            (ta / (ta + 1.0)) as f32
        };
        let neg = {
            let tb = t.powf(params.beta);
            (tb / (tb + 1.0)) as f32
        };
        if let Array::F32(r) = &mut self.regrets {
            #[cfg(feature = "parallel")]
            if r.len() >= 65_536 {
                r.par_chunks_mut(65_536).for_each(|chunk| {
                    for x in chunk {
                        *x *= if *x > 0.0 { pos } else { neg };
                    }
                });
                return;
            }
            for x in r.iter_mut() {
                *x *= if *x > 0.0 { pos } else { neg };
            }
            return;
        }
        let iter = self.iteration;
        let stochastic = self.stochastic_rounding;
        #[cfg(feature = "parallel")]
        if self.regrets.entries() >= 65_536 {
            #[derive(Clone, Copy)]
            struct SendPtr(ArrayPtr);
            impl SendPtr {
                #[inline(always)]
                fn ptr(self) -> ArrayPtr {
                    self.0
                }
            }
            unsafe impl Send for SendPtr {}
            unsafe impl Sync for SendPtr {}
            let sp = SendPtr(self.regrets.ptr());
            let offsets = &self.offsets;
            let sizes = &self.sizes;
            let n_nodes = sizes.len();
            (0..n_nodes).into_par_iter().for_each_init(Vec::<f32>::new, |buf, node| {
                let size = sizes[node] as usize;
                if size == 0 {
                    return;
                }
                let off = offsets[node] as usize;
                if buf.len() < size {
                    buf.resize(size, 0.0);
                }
                let region = &mut buf[..size];
                let seed = stochastic.then(|| stochastic_seed(iter, node as u32, SEED_TAG_DISCOUNT));
                let arr = sp.ptr();
                // SAFETY: disjoint per-node region and scale slot.
                unsafe {
                    arr.load(node as u32, off, region);
                    for r in region.iter_mut() {
                        *r *= if *r > 0.0 { pos } else { neg };
                    }
                    arr.store(node as u32, off, region, seed);
                }
            });
            return;
        }
        for node in 0..self.sizes.len() {
            let size = self.sizes[node] as usize;
            if size == 0 {
                continue;
            }
            let off = self.offsets[node] as usize;
            if self.codec.len() < size {
                self.codec.resize(size, 0.0);
            }
            let buf = &mut self.codec[..size];
            self.regrets.decode_into(node as u32, off, buf);
            for r in buf.iter_mut() {
                *r *= if *r > 0.0 { pos } else { neg };
            }
            let seed = stochastic.then(|| stochastic_seed(iter, node as u32, SEED_TAG_DISCOUNT));
            self.regrets.encode_from(node as u32, off, buf, seed);
        }
    }
}

/// [`StrategyProfile`] exposing Hero's RNR average strategy and Free Villain's
/// counter-strategy.
pub struct RnrAverageProfile<'a, G: Game, P: StrategyProfile> {
    solver: &'a RnrSolver<G, P>,
}

impl<G: Game + Sync, P: StrategyProfile> StrategyProfile for RnrAverageProfile<'_, G, P> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        self.solver.average_strategy_into(node, out);
    }
}

/// [`StrategyProfile`] combining one player's strategy from `hero_prof` and the
/// opponent's strategy from `opp_prof`.
pub struct SplitProfile<'a, G: Game, H: StrategyProfile, O: StrategyProfile> {
    game: &'a G,
    hero: u8,
    hero_prof: &'a H,
    opp_prof: &'a O,
}

impl<'a, G: Game, H: StrategyProfile, O: StrategyProfile> SplitProfile<'a, G, H, O> {
    /// Creates a profile where `hero` follows `hero_prof` and `1 - hero` follows `opp_prof`.
    pub fn new(game: &'a G, hero: u8, hero_prof: &'a H, opp_prof: &'a O) -> Self {
        SplitProfile { game, hero, hero_prof, opp_prof }
    }
}

impl<G: Game + Sync, H: StrategyProfile, O: StrategyProfile> StrategyProfile for SplitProfile<'_, G, H, O> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        let NodeInfo::Decision { player, .. } = self.game.node(node) else {
            panic!("SplitProfile::strategy_into on non-decision node {node}");
        };
        if player == self.hero {
            self.hero_prof.strategy_into(node, out);
        } else {
            self.opp_prof.strategy_into(node, out);
        }
    }
}

/// [`StrategyProfile`] backed by a node map with a fallback profile for unmapped nodes.
pub struct PolicyOverrideProfile<'a, F: StrategyProfile> {
    overrides: &'a HashMap<u32, Vec<f32>>,
    fallback: &'a F,
}

impl<'a, F: StrategyProfile> PolicyOverrideProfile<'a, F> {
    /// Wraps `overrides` over `fallback`.
    pub fn new(overrides: &'a HashMap<u32, Vec<f32>>, fallback: &'a F) -> Self {
        PolicyOverrideProfile { overrides, fallback }
    }
}

impl<F: StrategyProfile> StrategyProfile for PolicyOverrideProfile<'_, F> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        if let Some(s) = self.overrides.get(&node) {
            out.copy_from_slice(s);
        } else {
            self.fallback.strategy_into(node, out);
        }
    }
}

impl<G: Game + Sync, P: StrategyProfile> RnrSolver<G, P> {
    /// Runs up to `max_iterations` RNR DCFR/CFR+/PCFR+ iterations with lock-free
    /// cancellation (`cancel`) and optional early stopping when measured RNR
    /// convergence reaches `target_pct` (`%` of root pot).
    pub fn run_with_cancel(
        &mut self,
        max_iterations: u64,
        params: &DcfrParams,
        report_every: u64,
        target_pct: Option<f64>,
        cancel: &AtomicBool,
    ) -> RnrRunOutcome {
        let mut iterations_run = 0u64;
        let mut cancelled = false;
        let mut reached_target = false;
        let mut last_conv = None;

        for _ in 0..max_iterations {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            self.iteration += 1;
            self.step(params);
            iterations_run += 1;

            if report_every > 0 && self.iteration.is_multiple_of(report_every) {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                let conv = self.rnr_convergence();
                last_conv = Some(conv);
                if let Some(target) = target_pct {
                    if (conv.pct_of_pot as f64) <= target {
                        reached_target = true;
                        break;
                    }
                }
            }
        }

        let convergence = match last_conv {
            Some(c) if reached_target || cancelled => c,
            _ => self.rnr_convergence(),
        };

        RnrRunOutcome { iterations_run, total_iterations: self.iteration, cancelled, reached_target, convergence }
    }

    /// Runs `iterations` RNR iterations without cancellation.
    pub fn run(&mut self, iterations: u64, params: &DcfrParams) -> RnrConvergence {
        let cancel = AtomicBool::new(false);
        self.run_with_cancel(iterations, params, 0, None, &cancel).convergence
    }

    fn step(&mut self, params: &DcfrParams) {
        if params.algorithm == Algorithm::PcfrPlus && self.preds.is_none() {
            self.preds = Some(Array::new(self.mode, self.regrets.entries(), self.offsets.len()));
        }
        // Keep standard player ordering (0 then 1) so `trust = 0.0` is bit-identical
        // to `cfr::Solver` regardless of whether villain is OOP (0) or IP (1).
        for p in 0..2u8 {
            if p == self.hero {
                self.iterate_hero(params);
            } else if self.trust < 1.0 {
                self.iterate_free_villain(params);
            }
        }
        self.discount(params);
    }

    fn iterate_hero(&mut self, params: &DcfrParams) {
        let root = self.game.root();
        let hero = self.hero;
        let opp = self.villain;
        let hn = self.game.combo_count(root, hero);
        let on = self.game.combo_count(root, opp);

        self.scratch.top = 0;
        let h_off = self.scratch.alloc(hn);
        let o_read_off = self.scratch.alloc(on);
        let o_free_off = self.scratch.alloc(on);
        let out = self.scratch.alloc(hn);
        self.scratch.buf[h_off..h_off + hn].copy_from_slice(self.game.root_weights(hero));
        self.scratch.buf[o_read_off..o_read_off + on].copy_from_slice(self.game.root_weights(opp));
        self.scratch.buf[o_free_off..o_free_off + on].copy_from_slice(self.game.root_weights(opp));

        let preds_opt = if params.algorithm == Algorithm::PcfrPlus { self.preds.as_mut() } else { None };
        let store = Store::new(&mut self.regrets, &mut self.strat_sum, preds_opt);
        let floor = params.floor_regrets_at_zero || params.algorithm != Algorithm::Dcfr;

        let mut ctx = RnrHeroCfr {
            game: &self.game,
            read_profile: &self.read_profile,
            trust: self.trust,
            store,
            offsets: &self.offsets,
            sizes: &self.sizes,
            scratch: &mut self.scratch,
            dec: &mut self.codec,
            floor,
            stochastic: self.stochastic_rounding,
            iteration: self.iteration,
            fork: true,
        };
        ctx.walk(root, hero, h_off, hn, o_read_off, o_free_off, on, out);
    }

    fn iterate_free_villain(&mut self, params: &DcfrParams) {
        let root = self.game.root();
        let traverser = self.villain;
        let opp = self.hero;
        let hn = self.game.combo_count(root, traverser);
        let on = self.game.combo_count(root, opp);

        self.scratch.top = 0;
        let h_off = self.scratch.alloc(hn);
        let o_off = self.scratch.alloc(on);
        let out = self.scratch.alloc(hn);
        self.scratch.buf[h_off..h_off + hn].copy_from_slice(self.game.root_weights(traverser));
        self.scratch.buf[o_off..o_off + on].copy_from_slice(self.game.root_weights(opp));

        let preds_opt = if params.algorithm == Algorithm::PcfrPlus { self.preds.as_mut() } else { None };
        let store = Store::new(&mut self.regrets, &mut self.strat_sum, preds_opt);
        let floor = params.floor_regrets_at_zero || params.algorithm != Algorithm::Dcfr;

        let mut ctx = FreeVillainCfr {
            game: &self.game,
            store,
            offsets: &self.offsets,
            sizes: &self.sizes,
            scratch: &mut self.scratch,
            dec: &mut self.codec,
            floor,
            stochastic: self.stochastic_rounding,
            iteration: self.iteration,
            fork: true,
        };
        ctx.walk(root, traverser, h_off, hn, o_off, on, out);
    }

    /// Independent convergence measurement of the current RNR trust game.
    pub fn rnr_convergence(&self) -> RnrConvergence {
        let avg = self.average();
        let ev_h_mix = mixture_root_value(&self.game, self.hero, &avg, &self.read_profile, &avg, self.trust, false);
        let br_h_mix = mixture_root_value(&self.game, self.hero, &avg, &self.read_profile, &avg, self.trust, true);
        let hero_gap_chips = (br_h_mix - ev_h_mix).max(0.0);

        let free_villain_gap_chips = if self.trust < 1.0 {
            let br_v = br::best_response_value(&self.game, self.villain, &avg);
            let ev_v = br::expected_value(&self.game, self.villain, &avg);
            (br_v - ev_v).max(0.0)
        } else {
            0.0
        };

        let chips = hero_gap_chips + (1.0 - self.trust) * free_villain_gap_chips;
        let pct_of_pot = 100.0 * chips / self.game.root_pot();
        RnrConvergence { hero_gap_chips, free_villain_gap_chips, chips, pct_of_pot }
    }

    /// Produces the full measured [`RnrReadout`] for the current RNR strategy,
    /// comparing against `gto_hero_ev` (Hero's unlocked equilibrium EV) and
    /// `gto_ev_vs_read` (Hero's unlocked GTO EV when facing `read_profile`).
    pub fn readout(&self, gto_hero_ev: f32, gto_ev_vs_read: f32, payoff_unit: &str) -> RnrReadout {
        let avg = self.average();
        let conv = self.rnr_convergence();
        measure_rnr_readout(
            &self.game,
            self.villain,
            self.trust,
            &avg,
            &avg,
            &self.read_profile,
            gto_hero_ev,
            gto_ev_vs_read,
            self.iteration,
            conv,
            payoff_unit,
        )
    }
}

/// Evaluates a complete [`RnrReadout`] for any Hero strategy `hero_profile` against
/// `read_profile`, using independent `engine::br` walks on the **unlocked** `game`.
#[allow(clippy::too_many_arguments)]
pub fn measure_rnr_readout<G, H, F, R>(
    game: &G,
    villain: u8,
    trust: f32,
    hero_profile: &H,
    free_villain_profile: &F,
    read_profile: &R,
    gto_hero_ev: f32,
    gto_ev_vs_read: f32,
    iterations: u64,
    convergence: RnrConvergence,
    payoff_unit: &str,
) -> RnrReadout
where
    G: Game + Sync,
    H: StrategyProfile,
    F: StrategyProfile,
    R: StrategyProfile,
{
    let hero = 1 - villain;
    let root_pot = game.root_pot();
    let zero_sum = game.zero_sum();

    let hero_vs_read = SplitProfile::new(game, hero, hero_profile, read_profile);
    let hero_ev_vs_read = br::expected_value(game, hero, &hero_vs_read);
    let ev_gain_chips = hero_ev_vs_read - gto_ev_vs_read;
    let ev_gain_pct_of_pot = 100.0 * ev_gain_chips / root_pot;

    let hero_vs_free = SplitProfile::new(game, hero, hero_profile, free_villain_profile);
    let (villain_br_ev, hero_worst_case_ev) = if zero_sum {
        let v_br = br::best_response_value(game, villain, &hero_vs_free);
        (v_br, -v_br)
    } else {
        let (v_br, v_policy_vec) = br::best_response_policy(game, villain, &hero_vs_free);
        let v_map: HashMap<u32, Vec<f32>> = v_policy_vec.into_iter().collect();
        let v_prof = PolicyOverrideProfile::new(&v_map, free_villain_profile);
        let hero_vs_v_br = SplitProfile::new(game, hero, hero_profile, &v_prof);
        let h_wc = br::expected_value(game, hero, &hero_vs_v_br);
        (v_br, h_wc)
    };

    let worst_case_cost_chips = (gto_hero_ev - hero_worst_case_ev).max(0.0);
    let worst_case_cost_pct_of_pot = 100.0 * worst_case_cost_chips / root_pot;

    RnrReadout {
        trust,
        hero,
        villain,
        is_exploitative: trust > 0.0,
        payoff_unit: payoff_unit.to_string(),
        zero_sum,
        iterations,
        rnr_exploitability_chips: convergence.chips,
        rnr_exploitability_pct_of_pot: convergence.pct_of_pot,
        hero_ev_vs_read,
        gto_ev_vs_read,
        ev_gain_chips,
        ev_gain_pct_of_pot,
        gto_hero_ev,
        villain_br_ev,
        hero_worst_case_ev,
        worst_case_cost_chips,
        worst_case_cost_pct_of_pot,
    }
}

/// Computes Hero's exact `trust = 1.0` max-exploit best response policy against
/// `read_profile`, retaining `fallback_profile` (GTO) at hero nodes that have
/// zero opponent reach under `read_profile` so unreachable branches never fold
/// arbitrarily while achieving bit-identical EV against `read_profile`.
pub fn exact_max_exploit_policy<G, R, F>(
    game: &G,
    hero: u8,
    read_profile: &R,
    fallback_profile: &F,
) -> (f32, HashMap<u32, Vec<f32>>)
where
    G: Game + Sync,
    R: StrategyProfile,
    F: StrategyProfile,
{
    let (br_ev, raw_policy) = br::best_response_policy(game, hero, read_profile);
    let mut reached_opp = vec![false; game.num_nodes()];
    mark_opp_reached(game, game.root(), 1 - hero, read_profile, game.root_weights(1 - hero), &mut reached_opp);

    let mut map = HashMap::with_capacity(raw_policy.len());
    for (node, strat) in raw_policy {
        if reached_opp[node as usize] {
            map.insert(node, strat);
        } else {
            let mut fb = vec![0.0f32; strat.len()];
            fallback_profile.strategy_into(node, &mut fb);
            map.insert(node, fb);
        }
    }
    (br_ev, map)
}

fn mark_opp_reached<G: Game, R: StrategyProfile>(
    game: &G,
    node: u32,
    opp: u8,
    read_profile: &R,
    opp_reach: &[f32],
    reached: &mut [bool],
) {
    if opp_reach.iter().all(|&r| r <= 0.0) {
        return;
    }
    reached[node as usize] = true;
    match game.node(node) {
        NodeInfo::Terminal => {}
        NodeInfo::Chance { num_outcomes } => {
            for k in 0..num_outcomes {
                let edge = game.chance_outcome(node, k);
                let map_o = edge.parent_of_child[opp as usize];
                let child_opp: Vec<f32> = map_o.iter().map(|&p| opp_reach[p as usize] * edge.weight).collect();
                mark_opp_reached(game, edge.child, opp, read_profile, &child_opp, reached);
            }
        }
        NodeInfo::Decision { player, num_actions } => {
            if player == opp {
                let on = opp_reach.len();
                let mut sig = vec![0.0f32; num_actions * on];
                if let Some(lock) = game.locked_strategy(node) {
                    sig.copy_from_slice(lock);
                } else {
                    read_profile.strategy_into(node, &mut sig);
                }
                let mut child_opp = vec![0.0f32; on];
                for a in 0..num_actions {
                    let s_a = &sig[a * on..(a + 1) * on];
                    for j in 0..on {
                        child_opp[j] = opp_reach[j] * s_a[j];
                    }
                    mark_opp_reached(game, game.child(node, a), opp, read_profile, &child_opp, reached);
                }
            } else {
                for a in 0..num_actions {
                    mark_opp_reached(game, game.child(node, a), opp, read_profile, opp_reach, reached);
                }
            }
        }
    }
}

/// Runs a multi-point RNR trust sweep over `trusts` (clamped/validated in `[0.0, 1.0]`)
/// on an unlocked `game` given a pre-solved GTO `base_profile` and Villain's
/// `read_profile`, returning one measured [`RnrReadout`] per trust level.
///
/// * At `trust == 0.0` (when `base_is_unlocked_gto` is `true`), evaluates `base_profile`
///   directly in `0` iterations.
/// * At `trust == 1.0`, computes the exact max-exploit best response via
///   [`exact_max_exploit_policy`] in `0` iterations.
/// * For interior trust values `0 < trust < 1`:
///   * On chance-free (river) games under the `parallel` feature, solves each interior
///     trust point independently in parallel across threads (100% deterministic).
///   * On multi-street (turn/flop) games with chance nodes, each trust point uses
///     parallel chance traversal and warm-starts regrets across ascending trust values
///     via [`RnrSolver::restart_averages`].
#[allow(clippy::too_many_arguments)]
pub fn run_rnr_sweep<G, B, R>(
    game: &G,
    villain: u8,
    base_profile: &B,
    read_profile: &R,
    trusts: &[f32],
    base_is_unlocked_gto: bool,
    max_iterations: u64,
    params: &DcfrParams,
    report_every: u64,
    target_pct: Option<f64>,
    storage: StorageMode,
    stochastic_rounding: bool,
    payoff_unit: &str,
    cancel: &AtomicBool,
) -> Result<(Vec<RnrReadout>, u64), String>
where
    G: Game + Sync,
    B: StrategyProfile,
    R: StrategyProfile,
{
    if villain > 1 {
        return Err(format!("villain must be 0 (OOP) or 1 (IP), got {villain}"));
    }
    if trusts.is_empty() {
        return Err("trusts must contain at least one trust value in [0.0, 1.0]".to_string());
    }
    for (i, &t) in trusts.iter().enumerate() {
        if !t.is_finite() || !(0.0..=1.0).contains(&t) {
            return Err(format!("trusts[{i}] must be a finite number in [0.0, 1.0], got {t}"));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let started = Instant::now();

    let hero = 1 - villain;
    let gto_hero_ev = br::expected_value(game, hero, base_profile);
    let base_vs_read = SplitProfile::new(game, hero, base_profile, read_profile);
    let gto_ev_vs_read = br::expected_value(game, hero, &base_vs_read);

    // Pre-check whether the tree has any chance nodes: river trees parallelize
    // across trust points; turn/flop trees parallelize inside chance nodes and
    // warm-start regrets sequentially across ascending trust values.
    #[cfg(feature = "parallel")]
    let has_chance = (0..game.num_nodes() as u32).any(|n| matches!(game.node(n), NodeInfo::Chance { .. }));

    let mut out: Vec<Option<RnrReadout>> = vec![None; trusts.len()];
    let mut interior_indices: Vec<usize> = Vec::new();

    for (idx, &t) in trusts.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("RNR sweep cancelled".to_string());
        }
        if t <= 0.0 && base_is_unlocked_gto {
            let conv_report = br::exploitability(game, base_profile);
            let conv = RnrConvergence {
                hero_gap_chips: conv_report.gain[hero as usize].max(0.0),
                free_villain_gap_chips: conv_report.gain[villain as usize].max(0.0),
                chips: conv_report.chips.max(0.0),
                pct_of_pot: conv_report.pct_of_pot.max(0.0),
            };
            out[idx] = Some(measure_rnr_readout(
                game,
                villain,
                0.0,
                base_profile,
                base_profile,
                read_profile,
                gto_hero_ev,
                gto_ev_vs_read,
                0,
                conv,
                payoff_unit,
            ));
        } else if t >= 1.0 {
            let (_br_ev, policy_map) = exact_max_exploit_policy(game, hero, read_profile, base_profile);
            let hero_prof = PolicyOverrideProfile::new(&policy_map, base_profile);
            let conv = RnrConvergence { hero_gap_chips: 0.0, free_villain_gap_chips: 0.0, chips: 0.0, pct_of_pot: 0.0 };
            out[idx] = Some(measure_rnr_readout(
                game,
                villain,
                1.0,
                &hero_prof,
                base_profile,
                read_profile,
                gto_hero_ev,
                gto_ev_vs_read,
                0,
                conv,
                payoff_unit,
            ));
        } else {
            interior_indices.push(idx);
        }
    }

    if !interior_indices.is_empty() {
        // Wrap `&G` and `&R` as lightweight reference adapters so we never clone `G`.
        struct RefGame<'a, G>(&'a G);
        impl<G: Game> Game for RefGame<'_, G> {
            fn root(&self) -> u32 {
                self.0.root()
            }
            fn num_nodes(&self) -> usize {
                self.0.num_nodes()
            }
            fn node(&self, node: u32) -> NodeInfo {
                self.0.node(node)
            }
            fn child(&self, node: u32, action: usize) -> u32 {
                self.0.child(node, action)
            }
            fn combo_count(&self, node: u32, player: u8) -> usize {
                self.0.combo_count(node, player)
            }
            fn root_weights(&self, player: u8) -> &[f32] {
                self.0.root_weights(player)
            }
            fn chance_outcome(&self, node: u32, outcome: usize) -> crate::game::ChanceEdge<'_> {
                self.0.chance_outcome(node, outcome)
            }
            fn terminal_utility(&self, node: u32, hero: u8, opp_reach: &[f32], out: &mut [f32]) {
                self.0.terminal_utility(node, hero, opp_reach, out);
            }
            fn normalizer(&self) -> f32 {
                self.0.normalizer()
            }
            fn zero_sum(&self) -> bool {
                self.0.zero_sum()
            }
            fn root_pot(&self) -> f32 {
                self.0.root_pot()
            }
            fn locked_strategy(&self, node: u32) -> Option<&[f32]> {
                self.0.locked_strategy(node)
            }
            fn is_canonical_node(&self, node: u32) -> bool {
                self.0.is_canonical_node(node)
            }
            fn canonical_mirror(&self, node: u32) -> Option<(u32, &[u32])> {
                self.0.canonical_mirror(node)
            }
        }
        struct RefProfile<'a, P>(&'a P);
        impl<P: StrategyProfile> StrategyProfile for RefProfile<'_, P> {
            fn strategy_into(&self, node: u32, out: &mut [f32]) {
                self.0.strategy_into(node, out);
            }
        }

        #[cfg(feature = "parallel")]
        let run_parallel_points = !has_chance && interior_indices.len() > 1;
        #[cfg(not(feature = "parallel"))]
        let run_parallel_points = false;

        if run_parallel_points {
            #[cfg(feature = "parallel")]
            {
                let results: Vec<Result<(usize, RnrReadout), String>> = interior_indices
                    .par_iter()
                    .map(|&idx| {
                        let t = trusts[idx];
                        let mut solver =
                            RnrSolver::new_with_storage(RefGame(game), villain, RefProfile(read_profile), t, storage)?;
                        solver.set_stochastic_rounding(stochastic_rounding);
                        let outcome = solver.run_with_cancel(max_iterations, params, report_every, target_pct, cancel);
                        if outcome.cancelled {
                            return Err("RNR sweep cancelled".to_string());
                        }
                        Ok((idx, solver.readout(gto_hero_ev, gto_ev_vs_read, payoff_unit)))
                    })
                    .collect();
                for res in results {
                    let (idx, ro) = res?;
                    out[idx] = Some(ro);
                }
            }
        } else {
            // Sort interior indices by ascending trust so warm-started regrets move
            // smoothly along the Pareto frontier (`0 -> 0.25 -> 0.50 -> 0.75`).
            interior_indices.sort_by(|&a, &b| trusts[a].total_cmp(&trusts[b]));
            let first_t = trusts[interior_indices[0]];
            let mut solver =
                RnrSolver::new_with_storage(RefGame(game), villain, RefProfile(read_profile), first_t, storage)?;
            solver.set_stochastic_rounding(stochastic_rounding);
            for (pos, &idx) in interior_indices.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("RNR sweep cancelled".to_string());
                }
                let t = trusts[idx];
                if pos > 0 {
                    solver.restart_averages(t)?;
                }
                let outcome = solver.run_with_cancel(max_iterations, params, report_every, target_pct, cancel);
                if outcome.cancelled {
                    return Err("RNR sweep cancelled".to_string());
                }
                out[idx] = Some(solver.readout(gto_hero_ev, gto_ev_vs_read, payoff_unit));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let elapsed_ms = started.elapsed().as_millis() as u64;
    #[cfg(target_arch = "wasm32")]
    let elapsed_ms = 0u64;

    let readouts: Vec<RnrReadout> = out.into_iter().map(|o| o.expect("all sweep slots populated")).collect();
    Ok((readouts, elapsed_ms))
}

/// Evaluates Hero's expected value (`maximize = false`) or exact best-response value
/// (`maximize = true`) against the root mixture `trust * read_profile + (1 - trust) * free_profile`.
pub fn mixture_root_value<G, H, R, F>(
    game: &G,
    hero: u8,
    hero_profile: &H,
    read_profile: &R,
    free_profile: &F,
    trust: f32,
    maximize: bool,
) -> f32
where
    G: Game + Sync,
    H: StrategyProfile,
    R: StrategyProfile,
    F: StrategyProfile,
{
    let root = game.root();
    let opp = 1 - hero;
    let hn = game.combo_count(root, hero);
    let on = game.combo_count(root, opp);
    let opp_w = game.root_weights(opp);

    let mut br =
        MixBr { game, hero_profile, read_profile, free_profile, trust, maximize, scratch: Scratch::new(), fork: true };
    let r_off = br.scratch.alloc(on);
    let f_off = br.scratch.alloc(on);
    let v_off = br.scratch.alloc(hn);
    br.scratch.buf[r_off..r_off + on].copy_from_slice(opp_w);
    br.scratch.buf[f_off..f_off + on].copy_from_slice(opp_w);
    br.walk(root, hero, r_off, f_off, on, v_off, hn);

    let mut total = 0.0f32;
    for (i, &wi) in game.root_weights(hero).iter().take(hn).enumerate() {
        total += wi * br.scratch.buf[v_off + i];
    }
    total / game.normalizer()
}

struct MixBr<'a, G: Game, H: StrategyProfile, R: StrategyProfile, F: StrategyProfile> {
    game: &'a G,
    hero_profile: &'a H,
    read_profile: &'a R,
    free_profile: &'a F,
    trust: f32,
    maximize: bool,
    scratch: Scratch,
    #[cfg_attr(not(feature = "parallel"), allow(dead_code))]
    fork: bool,
}

impl<G: Game + Sync, H: StrategyProfile, R: StrategyProfile, F: StrategyProfile> MixBr<'_, G, H, R, F> {
    #[allow(clippy::too_many_arguments)]
    fn walk(&mut self, node: u32, hero: u8, r_off: usize, f_off: usize, on: usize, out: usize, hn: usize) {
        let g = self.game;
        match g.node(node) {
            NodeInfo::Terminal => {
                let save = self.scratch.top;
                let mix = self.scratch.alloc(on);
                let rest = 1.0 - self.trust;
                let (lo, hi) = self.scratch.buf.split_at_mut(mix);
                let r_src = &lo[r_off..r_off + on];
                let f_src = &lo[f_off..f_off + on];
                let mix_dst = &mut hi[..on];
                for ((dst, &rv), &fv) in mix_dst.iter_mut().zip(r_src).zip(f_src) {
                    *dst = self.trust * rv + rest * fv;
                }
                let (r, w) = read_write(&mut self.scratch.buf, mix, on, out, hn);
                g.terminal_utility(node, hero, r, w);
                self.scratch.top = save;
            }
            #[cfg(feature = "parallel")]
            NodeInfo::Chance { num_outcomes } if self.fork && num_outcomes >= PAR_MIN_OUTCOMES => {
                let (hero_profile, read_profile, free_profile, trust, maximize) =
                    (self.hero_profile, self.read_profile, self.free_profile, self.trust, self.maximize);
                let parent_r: &[f32] = &self.scratch.buf[r_off..r_off + on];
                let parent_f: &[f32] = &self.scratch.buf[f_off..f_off + on];
                let results: Vec<Vec<f32>> = (0..num_outcomes)
                    .into_par_iter()
                    .map_init(Scratch::new, |sc, k| {
                        let edge = g.chance_outcome(node, k);
                        let map_h = edge.parent_of_child[hero as usize];
                        let map_o = edge.parent_of_child[(1 - hero) as usize];
                        let (chn, con) = (map_h.len(), map_o.len());
                        sc.top = 0;
                        let cr = sc.alloc(con);
                        let cf = sc.alloc(con);
                        let cout = sc.alloc(chn);
                        for (t, &p) in map_o.iter().enumerate() {
                            sc.buf[cr + t] = parent_r[p as usize] * edge.weight;
                            sc.buf[cf + t] = parent_f[p as usize] * edge.weight;
                        }
                        let mut child_br = MixBr {
                            game: g,
                            hero_profile,
                            read_profile,
                            free_profile,
                            trust,
                            maximize,
                            scratch: Scratch { buf: std::mem::take(&mut sc.buf), top: sc.top },
                            fork: false,
                        };
                        child_br.walk(edge.child, hero, cr, cf, con, cout, chn);
                        let vals = child_br.scratch.buf[cout..cout + chn].to_vec();
                        sc.buf = child_br.scratch.buf;
                        vals
                    })
                    .collect();

                self.scratch.zero(out, hn);
                let out_slice = &mut self.scratch.buf[out..out + hn];
                for (k, vals) in results.into_iter().enumerate() {
                    let map_h = g.chance_outcome(node, k).parent_of_child[hero as usize];
                    for (t, &p) in map_h.iter().enumerate() {
                        out_slice[p as usize] += vals[t];
                    }
                }
            }
            NodeInfo::Chance { num_outcomes } => {
                self.scratch.zero(out, hn);
                for k in 0..num_outcomes {
                    let edge = g.chance_outcome(node, k);
                    let map_h = edge.parent_of_child[hero as usize];
                    let map_o = edge.parent_of_child[(1 - hero) as usize];
                    let (chn, con) = (map_h.len(), map_o.len());
                    let save = self.scratch.top;
                    let cr = self.scratch.alloc(con);
                    let cf = self.scratch.alloc(con);
                    let cout = self.scratch.alloc(chn);
                    for (t, &p) in map_o.iter().enumerate() {
                        self.scratch.buf[cr + t] = self.scratch.buf[r_off + p as usize] * edge.weight;
                        self.scratch.buf[cf + t] = self.scratch.buf[f_off + p as usize] * edge.weight;
                    }
                    self.walk(edge.child, hero, cr, cf, con, cout, chn);
                    for (t, &p) in map_h.iter().enumerate() {
                        self.scratch.buf[out + p as usize] += self.scratch.buf[cout + t];
                    }
                    self.scratch.top = save;
                }
            }
            NodeInfo::Decision { player, num_actions } if player == hero => {
                let size = num_actions * hn;
                let base = self.scratch.top;
                let evs = self.scratch.alloc(size);
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    self.walk(g.child(node, a), hero, r_off, f_off, on, evs + a * hn, hn);
                    self.scratch.top = save;
                }
                let lock = g.locked_strategy(node);
                if self.maximize && lock.is_none() {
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
                } else {
                    let sig = self.scratch.alloc(size);
                    if let Some(l) = lock {
                        self.scratch.buf[sig..sig + size].copy_from_slice(l);
                    } else {
                        self.hero_profile.strategy_into(node, &mut self.scratch.buf[sig..sig + size]);
                    }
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
                let sig_r = self.scratch.alloc(size);
                let sig_f = self.scratch.alloc(size);
                if let Some(l) = g.locked_strategy(node) {
                    self.scratch.buf[sig_r..sig_r + size].copy_from_slice(l);
                    self.scratch.buf[sig_f..sig_f + size].copy_from_slice(l);
                } else {
                    self.read_profile.strategy_into(node, &mut self.scratch.buf[sig_r..sig_r + size]);
                    self.free_profile.strategy_into(node, &mut self.scratch.buf[sig_f..sig_f + size]);
                }
                self.scratch.zero(out, hn);
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    let cr = self.scratch.alloc(on);
                    let cf = self.scratch.alloc(on);
                    let tmp = self.scratch.alloc(hn);
                    for j in 0..on {
                        self.scratch.buf[cr + j] = self.scratch.buf[r_off + j] * self.scratch.buf[sig_r + a * on + j];
                        self.scratch.buf[cf + j] = self.scratch.buf[f_off + j] * self.scratch.buf[sig_f + a * on + j];
                    }
                    self.walk(g.child(node, a), hero, cr, cf, on, tmp, hn);
                    for i in 0..hn {
                        self.scratch.buf[out + i] += self.scratch.buf[tmp + i];
                    }
                    self.scratch.top = save;
                }
                self.scratch.top = base;
            }
        }
    }
}

/// Hero's CFR traversal carrying stacked `[read | free]` opponent reaches.
struct RnrHeroCfr<'a, G: Game, P: StrategyProfile> {
    game: &'a G,
    read_profile: &'a P,
    trust: f32,
    store: Store,
    offsets: &'a [u32],
    sizes: &'a [u32],
    scratch: &'a mut Scratch,
    dec: &'a mut Vec<f32>,
    floor: bool,
    stochastic: bool,
    iteration: u64,
    #[cfg_attr(not(feature = "parallel"), allow(dead_code))]
    fork: bool,
}

impl<G: Game + Sync, P: StrategyProfile> RnrHeroCfr<'_, G, P> {
    #[inline]
    fn region(&self, node: u32, want: usize) -> usize {
        let have = self.sizes[node as usize] as usize;
        assert!(want == have, "node {node}: RNR storage allocated {have} entries, traversal expected {want}");
        have
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        node: u32,
        hero: u8,
        h_off: usize,
        hn: usize,
        r_off: usize,
        f_off: usize,
        on: usize,
        out: usize,
    ) {
        let g = self.game;
        match g.node(node) {
            NodeInfo::Terminal => {
                if self.trust <= 0.0 {
                    let (r, w) = read_write(&mut self.scratch.buf, f_off, on, out, hn);
                    g.terminal_utility(node, hero, r, w);
                } else if self.trust >= 1.0 {
                    let (r, w) = read_write(&mut self.scratch.buf, r_off, on, out, hn);
                    g.terminal_utility(node, hero, r, w);
                } else {
                    let save = self.scratch.top;
                    let mix = self.scratch.alloc(on);
                    let rest = 1.0 - self.trust;
                    let (lo, hi) = self.scratch.buf.split_at_mut(mix);
                    let r_src = &lo[r_off..r_off + on];
                    let f_src = &lo[f_off..f_off + on];
                    let mix_dst = &mut hi[..on];
                    for ((dst, &rv), &fv) in mix_dst.iter_mut().zip(r_src).zip(f_src) {
                        *dst = self.trust * rv + rest * fv;
                    }
                    let (r, w) = read_write(&mut self.scratch.buf, mix, on, out, hn);
                    g.terminal_utility(node, hero, r, w);
                    self.scratch.top = save;
                }
            }
            #[cfg(feature = "parallel")]
            NodeInfo::Chance { num_outcomes } if self.fork && num_outcomes >= PAR_MIN_OUTCOMES => {
                let (read_profile, trust, store, offsets, sizes, floor, stochastic, iteration) = (
                    self.read_profile,
                    self.trust,
                    self.store,
                    self.offsets,
                    self.sizes,
                    self.floor,
                    self.stochastic,
                    self.iteration,
                );
                let parent: &[f32] = &self.scratch.buf;
                let results: Vec<Vec<f32>> = (0..num_outcomes)
                    .into_par_iter()
                    .map_init(
                        || (Scratch::new(), Vec::new()),
                        |(sc, dec), k| {
                            let edge = g.chance_outcome(node, k);
                            let map_h = edge.parent_of_child[hero as usize];
                            let map_o = edge.parent_of_child[(1 - hero) as usize];
                            let (chn, con) = (map_h.len(), map_o.len());
                            sc.top = 0;
                            let ch = sc.alloc(chn);
                            let cr = sc.alloc(con);
                            let cf = sc.alloc(con);
                            let cout = sc.alloc(chn);
                            for (t, &p) in map_h.iter().enumerate() {
                                sc.buf[ch + t] = parent[h_off + p as usize];
                            }
                            for (t, &p) in map_o.iter().enumerate() {
                                sc.buf[cr + t] = parent[r_off + p as usize] * edge.weight;
                                sc.buf[cf + t] = parent[f_off + p as usize] * edge.weight;
                            }
                            let mut ctx = RnrHeroCfr {
                                game: g,
                                read_profile,
                                trust,
                                store,
                                offsets,
                                sizes,
                                scratch: sc,
                                dec,
                                floor,
                                stochastic,
                                iteration,
                                fork: false,
                            };
                            ctx.walk(edge.child, hero, ch, chn, cr, cf, con, cout);
                            sc.buf[cout..cout + chn].to_vec()
                        },
                    )
                    .collect();

                self.scratch.zero(out, hn);
                let out_dst = &mut self.scratch.buf[out..out + hn];
                for (k, vals) in results.into_iter().enumerate() {
                    let map_h = g.chance_outcome(node, k).parent_of_child[hero as usize];
                    for (t, &p) in map_h.iter().enumerate() {
                        out_dst[p as usize] += vals[t];
                    }
                }
            }
            NodeInfo::Chance { num_outcomes } => {
                self.scratch.zero(out, hn);
                for k in 0..num_outcomes {
                    let edge = g.chance_outcome(node, k);
                    let map_h = edge.parent_of_child[hero as usize];
                    let map_o = edge.parent_of_child[(1 - hero) as usize];
                    let (chn, con) = (map_h.len(), map_o.len());
                    let save = self.scratch.top;
                    let ch = self.scratch.alloc(chn);
                    let cr = self.scratch.alloc(con);
                    let cf = self.scratch.alloc(con);
                    let cout = self.scratch.alloc(chn);
                    for (t, &p) in map_h.iter().enumerate() {
                        self.scratch.buf[ch + t] = self.scratch.buf[h_off + p as usize];
                    }
                    for (t, &p) in map_o.iter().enumerate() {
                        self.scratch.buf[cr + t] = self.scratch.buf[r_off + p as usize] * edge.weight;
                        self.scratch.buf[cf + t] = self.scratch.buf[f_off + p as usize] * edge.weight;
                    }
                    self.walk(edge.child, hero, ch, chn, cr, cf, con, cout);
                    for (t, &p) in map_h.iter().enumerate() {
                        self.scratch.buf[out + p as usize] += self.scratch.buf[cout + t];
                    }
                    self.scratch.top = save;
                }
            }
            NodeInfo::Decision { player, num_actions } if player == hero => {
                let store = self.store;
                let off = self.offsets[node as usize] as usize;
                let size = self.region(node, num_actions * hn);
                let locked = lock_of(g, node, size);
                let base = self.scratch.top;
                let sig = self.scratch.alloc(size);
                let evs = self.scratch.alloc(size);
                match locked {
                    Some(lock) => self.scratch.buf[sig..sig + size].copy_from_slice(lock),
                    None => load_current_strategy(
                        store,
                        node,
                        off,
                        size,
                        num_actions,
                        hn,
                        self.dec,
                        &mut self.scratch.buf[sig..sig + size],
                    ),
                }
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    let ch = self.scratch.alloc(hn);
                    {
                        let (lo, hi) = self.scratch.buf.split_at_mut(ch);
                        let h_src = &lo[h_off..h_off + hn];
                        let s_a = &lo[sig + a * hn..sig + (a + 1) * hn];
                        let ch_dst = &mut hi[..hn];
                        for ((dst, &hv), &sv) in ch_dst.iter_mut().zip(h_src).zip(s_a) {
                            *dst = hv * sv;
                        }
                    }
                    self.walk(g.child(node, a), hero, ch, hn, r_off, f_off, on, evs + a * hn);
                    self.scratch.top = save;
                }
                if locked.is_some() {
                    node_value(&mut self.scratch.buf, Slots { sig, evs, out, h_off }, hn, num_actions);
                    self.scratch.top = base;
                    return;
                }
                update_node_storage(
                    store,
                    node,
                    off,
                    size,
                    num_actions,
                    hn,
                    &mut self.scratch.buf,
                    Slots { sig, evs, out, h_off },
                    self.dec,
                    self.floor,
                    self.stochastic,
                    self.iteration,
                );
                self.scratch.top = base;
            }
            NodeInfo::Decision { num_actions, .. } => {
                let store = self.store;
                let off = self.offsets[node as usize] as usize;
                let size = self.region(node, num_actions * on);
                let base = self.scratch.top;
                let locked = lock_of(g, node, size);
                let sig_r = if self.trust > 0.0 {
                    let s = self.scratch.alloc(size);
                    match locked {
                        Some(l) => self.scratch.buf[s..s + size].copy_from_slice(l),
                        None => self.read_profile.strategy_into(node, &mut self.scratch.buf[s..s + size]),
                    }
                    Some(s)
                } else {
                    None
                };
                let sig_f = if self.trust < 1.0 {
                    let s = self.scratch.alloc(size);
                    match locked {
                        Some(l) => self.scratch.buf[s..s + size].copy_from_slice(l),
                        None => load_current_strategy(
                            store,
                            node,
                            off,
                            size,
                            num_actions,
                            on,
                            self.dec,
                            &mut self.scratch.buf[s..s + size],
                        ),
                    }
                    Some(s)
                } else {
                    None
                };
                self.scratch.zero(out, hn);
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    let cr = if let Some(sr) = sig_r {
                        let c = self.scratch.alloc(on);
                        for j in 0..on {
                            self.scratch.buf[c + j] = self.scratch.buf[r_off + j] * self.scratch.buf[sr + a * on + j];
                        }
                        c
                    } else {
                        r_off
                    };
                    let cf = if let Some(sf) = sig_f {
                        let c = self.scratch.alloc(on);
                        for j in 0..on {
                            self.scratch.buf[c + j] = self.scratch.buf[f_off + j] * self.scratch.buf[sf + a * on + j];
                        }
                        c
                    } else {
                        f_off
                    };
                    let tmp = self.scratch.alloc(hn);
                    self.walk(g.child(node, a), hero, h_off, hn, cr, cf, on, tmp);
                    for i in 0..hn {
                        self.scratch.buf[out + i] += self.scratch.buf[tmp + i];
                    }
                    self.scratch.top = save;
                }
                self.scratch.top = base;
            }
        }
    }
}

/// Free Villain's standard CFR traversal against Hero's current strategy.
struct FreeVillainCfr<'a, G: Game> {
    game: &'a G,
    store: Store,
    offsets: &'a [u32],
    sizes: &'a [u32],
    scratch: &'a mut Scratch,
    dec: &'a mut Vec<f32>,
    floor: bool,
    stochastic: bool,
    iteration: u64,
    #[cfg_attr(not(feature = "parallel"), allow(dead_code))]
    fork: bool,
}

impl<G: Game + Sync> FreeVillainCfr<'_, G> {
    #[inline]
    fn region(&self, node: u32, want: usize) -> usize {
        let have = self.sizes[node as usize] as usize;
        assert!(want == have, "node {node}: RNR storage allocated {have} entries, traversal expected {want}");
        have
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(&mut self, node: u32, traverser: u8, h_off: usize, hn: usize, o_off: usize, on: usize, out: usize) {
        let g = self.game;
        match g.node(node) {
            NodeInfo::Terminal => {
                let (r, w) = read_write(&mut self.scratch.buf, o_off, on, out, hn);
                g.terminal_utility(node, traverser, r, w);
            }
            #[cfg(feature = "parallel")]
            NodeInfo::Chance { num_outcomes } if self.fork && num_outcomes >= PAR_MIN_OUTCOMES => {
                let (store, offsets, sizes, floor, stochastic, iteration) =
                    (self.store, self.offsets, self.sizes, self.floor, self.stochastic, self.iteration);
                let parent: &[f32] = &self.scratch.buf;
                let results: Vec<Vec<f32>> = (0..num_outcomes)
                    .into_par_iter()
                    .map_init(
                        || (Scratch::new(), Vec::new()),
                        |(sc, dec), k| {
                            let edge = g.chance_outcome(node, k);
                            let map_h = edge.parent_of_child[traverser as usize];
                            let map_o = edge.parent_of_child[(1 - traverser) as usize];
                            let (chn, con) = (map_h.len(), map_o.len());
                            sc.top = 0;
                            let ch = sc.alloc(chn);
                            let co = sc.alloc(con);
                            let cout = sc.alloc(chn);
                            for (t, &p) in map_h.iter().enumerate() {
                                sc.buf[ch + t] = parent[h_off + p as usize];
                            }
                            for (t, &p) in map_o.iter().enumerate() {
                                sc.buf[co + t] = parent[o_off + p as usize] * edge.weight;
                            }
                            let mut ctx = FreeVillainCfr {
                                game: g,
                                store,
                                offsets,
                                sizes,
                                scratch: sc,
                                dec,
                                floor,
                                stochastic,
                                iteration,
                                fork: false,
                            };
                            ctx.walk(edge.child, traverser, ch, chn, co, con, cout);
                            sc.buf[cout..cout + chn].to_vec()
                        },
                    )
                    .collect();

                self.scratch.zero(out, hn);
                let out_dst = &mut self.scratch.buf[out..out + hn];
                for (k, vals) in results.into_iter().enumerate() {
                    let map_h = g.chance_outcome(node, k).parent_of_child[traverser as usize];
                    for (t, &p) in map_h.iter().enumerate() {
                        out_dst[p as usize] += vals[t];
                    }
                }
            }
            NodeInfo::Chance { num_outcomes } => {
                self.scratch.zero(out, hn);
                for k in 0..num_outcomes {
                    let edge = g.chance_outcome(node, k);
                    let map_h = edge.parent_of_child[traverser as usize];
                    let map_o = edge.parent_of_child[(1 - traverser) as usize];
                    let (chn, con) = (map_h.len(), map_o.len());
                    let save = self.scratch.top;
                    let ch = self.scratch.alloc(chn);
                    let co = self.scratch.alloc(con);
                    let cout = self.scratch.alloc(chn);
                    for (t, &p) in map_h.iter().enumerate() {
                        self.scratch.buf[ch + t] = self.scratch.buf[h_off + p as usize];
                    }
                    for (t, &p) in map_o.iter().enumerate() {
                        self.scratch.buf[co + t] = self.scratch.buf[o_off + p as usize] * edge.weight;
                    }
                    self.walk(edge.child, traverser, ch, chn, co, con, cout);
                    for (t, &p) in map_h.iter().enumerate() {
                        self.scratch.buf[out + p as usize] += self.scratch.buf[cout + t];
                    }
                    self.scratch.top = save;
                }
            }
            NodeInfo::Decision { player, num_actions } if player == traverser => {
                let store = self.store;
                let off = self.offsets[node as usize] as usize;
                let size = self.region(node, num_actions * hn);
                let locked = lock_of(g, node, size);
                let base = self.scratch.top;
                let sig = self.scratch.alloc(size);
                let evs = self.scratch.alloc(size);
                match locked {
                    Some(lock) => self.scratch.buf[sig..sig + size].copy_from_slice(lock),
                    None => load_current_strategy(
                        store,
                        node,
                        off,
                        size,
                        num_actions,
                        hn,
                        self.dec,
                        &mut self.scratch.buf[sig..sig + size],
                    ),
                }
                for a in 0..num_actions {
                    let save = self.scratch.top;
                    let ch = self.scratch.alloc(hn);
                    {
                        let (lo, hi) = self.scratch.buf.split_at_mut(ch);
                        let h_src = &lo[h_off..h_off + hn];
                        let s_a = &lo[sig + a * hn..sig + (a + 1) * hn];
                        let ch_dst = &mut hi[..hn];
                        for ((dst, &hv), &sv) in ch_dst.iter_mut().zip(h_src).zip(s_a) {
                            *dst = hv * sv;
                        }
                    }
                    self.walk(g.child(node, a), traverser, ch, hn, o_off, on, evs + a * hn);
                    self.scratch.top = save;
                }
                if locked.is_some() {
                    node_value(&mut self.scratch.buf, Slots { sig, evs, out, h_off }, hn, num_actions);
                    self.scratch.top = base;
                    return;
                }
                update_node_storage(
                    store,
                    node,
                    off,
                    size,
                    num_actions,
                    hn,
                    &mut self.scratch.buf,
                    Slots { sig, evs, out, h_off },
                    self.dec,
                    self.floor,
                    self.stochastic,
                    self.iteration,
                );
                self.scratch.top = base;
            }
            NodeInfo::Decision { num_actions, .. } => {
                let store = self.store;
                let off = self.offsets[node as usize] as usize;
                let size = self.region(node, num_actions * on);
                let base = self.scratch.top;
                let sig = self.scratch.alloc(size);
                match lock_of(g, node, size) {
                    Some(lock) => self.scratch.buf[sig..sig + size].copy_from_slice(lock),
                    None => load_current_strategy(
                        store,
                        node,
                        off,
                        size,
                        num_actions,
                        on,
                        self.dec,
                        &mut self.scratch.buf[sig..sig + size],
                    ),
                }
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
                        for ((dst, &ov), &sv) in co_dst.iter_mut().zip(o_src).zip(s_a) {
                            *dst = ov * sv;
                        }
                    }
                    self.walk(g.child(node, a), traverser, h_off, hn, co, on, tmp);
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

#[allow(clippy::too_many_arguments)]
#[inline]
fn load_current_strategy(
    store: Store,
    node: u32,
    off: usize,
    size: usize,
    num_actions: usize,
    n_combo: usize,
    dec: &mut Vec<f32>,
    out: &mut [f32],
) {
    // SAFETY: `off..off + size` is exclusively this node's region; parallel tasks operate
    // on disjoint chance subtrees.
    match unsafe { (store.regrets(off, size), store.preds(off, size)) } {
        (Some(regrets), Some(preds)) => regret_matching_predictive(regrets, preds, num_actions, n_combo, out),
        (Some(regrets), None) => regret_matching(regrets, num_actions, n_combo, out),
        _ => {
            if let Some(preds_ptr) = store.preds {
                if dec.len() < 2 * size {
                    dec.resize(2 * size, 0.0);
                }
                let (r, p) = dec[..2 * size].split_at_mut(size);
                // SAFETY: as above.
                unsafe {
                    store.regrets.load(node, off, r);
                    preds_ptr.load(node, off, p);
                }
                regret_matching_predictive(r, p, num_actions, n_combo, out);
            } else {
                if dec.len() < size {
                    dec.resize(size, 0.0);
                }
                // SAFETY: as above.
                unsafe { store.regrets.load(node, off, &mut dec[..size]) };
                regret_matching(&dec[..size], num_actions, n_combo, out);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn update_node_storage(
    store: Store,
    node: u32,
    off: usize,
    size: usize,
    num_actions: usize,
    hn: usize,
    buf: &mut [f32],
    slots: Slots,
    dec: &mut Vec<f32>,
    floor: bool,
    stochastic: bool,
    iteration: u64,
) {
    // SAFETY: disjoint per-node region reached by one task only.
    match unsafe { (store.regrets(off, size), store.strat(off, size), store.preds(off, size)) } {
        (Some(regrets), Some(strat), Some(preds)) => {
            accumulate_pcfr(regrets, strat, preds, buf, slots, hn, num_actions);
        }
        (Some(regrets), Some(strat), None) => {
            accumulate(regrets, strat, buf, slots, hn, num_actions, floor);
        }
        _ => {
            let r_seed = stochastic.then(|| stochastic_seed(iteration, node, SEED_TAG_REGRETS));
            let s_seed = stochastic.then(|| stochastic_seed(iteration, node, SEED_TAG_STRAT));
            if let Some(preds_ptr) = store.preds {
                let p_seed = stochastic.then(|| stochastic_seed(iteration, node, SEED_TAG_PREDS));
                if dec.len() < 3 * size {
                    dec.resize(3 * size, 0.0);
                }
                let (r, rest) = dec[..3 * size].split_at_mut(size);
                let (s, p) = rest.split_at_mut(size);
                // SAFETY: as above.
                unsafe {
                    store.regrets.load(node, off, r);
                    store.strat.load(node, off, s);
                    preds_ptr.load(node, off, p);
                }
                accumulate_pcfr(r, s, p, buf, slots, hn, num_actions);
                // SAFETY: as above.
                unsafe {
                    store.regrets.store(node, off, r, r_seed);
                    store.strat.store(node, off, s, s_seed);
                    preds_ptr.store(node, off, p, p_seed);
                }
            } else {
                if dec.len() < 2 * size {
                    dec.resize(2 * size, 0.0);
                }
                let (r, s) = dec[..2 * size].split_at_mut(size);
                // SAFETY: as above.
                unsafe {
                    store.regrets.load(node, off, r);
                    store.strat.load(node, off, s);
                }
                accumulate(r, s, buf, slots, hn, num_actions, floor);
                // SAFETY: as above.
                unsafe {
                    store.regrets.store(node, off, r, r_seed);
                    store.strat.store(node, off, s, s_seed);
                }
            }
        }
    }
}

#[inline]
fn normalize_strategy_columns(out: &mut [f32], num_actions: usize, n_combo: usize) {
    let uniform = 1.0 / num_actions as f32;
    for i in 0..n_combo {
        let mut total = 0.0f32;
        for a in 0..num_actions {
            total += out[a * n_combo + i].max(0.0);
        }
        if total > 0.0 {
            let inv = 1.0 / total;
            for a in 0..num_actions {
                out[a * n_combo + i] = out[a * n_combo + i].max(0.0) * inv;
            }
        } else {
            for a in 0..num_actions {
                out[a * n_combo + i] = uniform;
            }
        }
    }
}
