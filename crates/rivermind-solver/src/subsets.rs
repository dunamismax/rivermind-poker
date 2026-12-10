//! Canonical weighted flop subsets (`25`, `47`, `95`, `184`, and all `1,755` canonical
//! flops from [`crate::iso::all_canonical_flops`]) and flop board texture classification.
//!
//! # Provenance & methodology (MIT)
//! All subsets are original, deterministic, MIT-licensed quadrature subsets built directly
//! from `engine::iso::all_canonical_flops()` using exact 7-card runout equity features across
//! diverse NLHE matchups, individual hand classes, and board texture strata (see
//! `engine/examples/generate_subsets.rs` and `docs/engine.md`).
//!
//! Every subset's weights sum to `22,100.0` (`C(52, 3)` raw flops), so normalized flop
//! probabilities (`weight / 22_100.0`) sum to `1.0`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::cards::{cards_to_string, parse_cards, rank, suit, Card, RANK_CHARS};
use crate::iso::{all_canonical_flops, canonical_flop};

/// Exact number of unordered 3-card flops in a 52-card deck: `C(52, 3)`.
pub const TOTAL_RAW_FLOPS: f64 = 22_100.0;

/// Supported canonical weighted flop subset sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubsetId {
    /// Fast 25-flop weighted canonical quadrature subset.
    #[serde(rename = "25")]
    Flops25,
    /// Balanced 47-flop weighted canonical subset covering all texture buckets.
    #[serde(rename = "47")]
    Flops47,
    /// Detailed 95-flop weighted canonical subset.
    #[serde(rename = "95")]
    Flops95,
    /// High-accuracy 184-flop weighted canonical subset.
    #[serde(rename = "184")]
    Flops184,
    /// Complete set of all 1,755 suit-isomorphic canonical flops with exact weights.
    #[serde(rename = "1755")]
    All1755,
}

impl SubsetId {
    /// All built-in canonical flop subset identifiers in ascending size order.
    pub const ALL: [SubsetId; 5] =
        [SubsetId::Flops25, SubsetId::Flops47, SubsetId::Flops95, SubsetId::Flops184, SubsetId::All1755];

    /// Parses a subset size string (`"25"`, `"47"`, `"95"`, `"184"`, `"1755"`).
    pub fn parse(s: &str) -> Option<SubsetId> {
        match s.trim() {
            "25" => Some(SubsetId::Flops25),
            "47" => Some(SubsetId::Flops47),
            "95" => Some(SubsetId::Flops95),
            "184" => Some(SubsetId::Flops184),
            "1755" => Some(SubsetId::All1755),
            _ => None,
        }
    }

    /// Returns the canonical string identifier (e.g. `"47"` or `"1755"`).
    pub fn as_str(self) -> &'static str {
        match self {
            SubsetId::Flops25 => "25",
            SubsetId::Flops47 => "47",
            SubsetId::Flops95 => "95",
            SubsetId::Flops184 => "184",
            SubsetId::All1755 => "1755",
        }
    }

    /// Returns a human-readable display label for UI selectors.
    pub fn label(self) -> &'static str {
        match self {
            SubsetId::Flops25 => "25 Flops (Quick)",
            SubsetId::Flops47 => "47 Flops (Standard)",
            SubsetId::Flops95 => "95 Flops (Detailed)",
            SubsetId::Flops184 => "184 Flops (Pro)",
            SubsetId::All1755 => "1,755 Flops (Full Canonical)",
        }
    }

    /// Returns a concise description of the subset's speed/accuracy tradeoff.
    pub fn description(self) -> &'static str {
        match self {
            SubsetId::Flops25 => "Fast exploratory aggregate reports across 25 weighted canonical flops.",
            SubsetId::Flops47 => {
                "Balanced daily study subset reproducing full-1,755 textures (including trips) and range equity."
            }
            SubsetId::Flops95 => "High-resolution 95-flop subset for fine texture and hand-class breakdowns.",
            SubsetId::Flops184 => {
                "Deep 184-flop quadrature subset minimizing out-of-sample range equity and aggregate EV error."
            }
            SubsetId::All1755 => {
                "All 1,755 suit-isomorphic canonical flops with exact combinatorial weights summing to 22,100."
            }
        }
    }

    /// Returns the number of canonical flops in this subset.
    pub fn count(self) -> usize {
        match self {
            SubsetId::Flops25 => 25,
            SubsetId::Flops47 => 47,
            SubsetId::Flops95 => 95,
            SubsetId::Flops184 => 184,
            SubsetId::All1755 => 1755,
        }
    }
}

/// Suit distribution texture of a 3-card flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuitTexture {
    /// All three flop cards share one suit.
    Monotone,
    /// Two flop cards share a suit and the third is offsuit.
    TwoTone,
    /// All three flop cards have distinct suits.
    Rainbow,
}

impl SuitTexture {
    /// Returns the lowercase snake_case identifier for this suit texture.
    pub fn as_str(self) -> &'static str {
        match self {
            SuitTexture::Monotone => "monotone",
            SuitTexture::TwoTone => "two_tone",
            SuitTexture::Rainbow => "rainbow",
        }
    }
}

/// Rank-pairing texture of a 3-card flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingTexture {
    /// Three distinct card ranks.
    Unpaired,
    /// Two cards share one rank and one card is unpaired.
    Paired,
    /// All three flop cards share the same rank.
    Trips,
}

impl PairingTexture {
    /// Returns the lowercase snake_case identifier for this pairing texture.
    pub fn as_str(self) -> &'static str {
        match self {
            PairingTexture::Unpaired => "unpaired",
            PairingTexture::Paired => "paired",
            PairingTexture::Trips => "trips",
        }
    }
}

/// Straight-window connectedness of a 3-card flop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connectedness {
    /// Unpaired flop whose three cards fit inside a single 5-card straight window.
    Connected,
    /// Paired/trips flop or unpaired flop spanning more than a 5-card straight window.
    Disconnected,
}

impl Connectedness {
    /// Returns the lowercase snake_case identifier for this connectedness class.
    pub fn as_str(self) -> &'static str {
        match self {
            Connectedness::Connected => "connected",
            Connectedness::Disconnected => "disconnected",
        }
    }
}

/// Orthogonal board-texture classification of a 3-card flop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlopTexture {
    /// Highest card rank (`0 = 2`, ..., `12 = A`).
    pub high_card_rank: u8,
    /// Single-character high card rank (`"A"`..`"2"`).
    pub high_card: String,
    /// Human-readable high card label (`"A-high"`..`"2-high"`).
    pub high_card_group: String,
    /// Suit distribution (`Monotone`, `TwoTone`, or `Rainbow`).
    pub suit_texture: SuitTexture,
    /// Rank-pairing class (`Unpaired`, `Paired`, or `Trips`).
    pub pairing: PairingTexture,
    /// Straight-window connectedness (`Connected` or `Disconnected`).
    pub connectedness: Connectedness,
}

/// Classifies a 3-card flop along high-card, suit, pairing, and connectedness axes.
///
/// Connectedness is `Connected` when the flop is unpaired and all three cards fit within
/// a single 5-card straight window (`r_hi - r_lo <= 4`, or Ace-low wheel `A` with middle
/// card `<= 5`, e.g. `Ac 5d 2h`).
pub fn classify_flop_texture(flop: [Card; 3]) -> FlopTexture {
    let mut ranks = [rank(flop[0]), rank(flop[1]), rank(flop[2])];
    ranks.sort_unstable_by(|a, b| b.cmp(a));
    let high_card_rank = ranks[0];
    let ch = RANK_CHARS[high_card_rank as usize];

    let mut suit_mask = 0u8;
    for &c in &flop {
        suit_mask |= 1 << suit(c);
    }
    let suit_texture = match suit_mask.count_ones() {
        1 => SuitTexture::Monotone,
        2 => SuitTexture::TwoTone,
        _ => SuitTexture::Rainbow,
    };

    let pairing = if ranks[0] == ranks[2] {
        PairingTexture::Trips
    } else if ranks[0] == ranks[1] || ranks[1] == ranks[2] {
        PairingTexture::Paired
    } else {
        PairingTexture::Unpaired
    };

    let connectedness =
        if pairing == PairingTexture::Unpaired && ((ranks[0] - ranks[2] <= 4) || (ranks[0] == 12 && ranks[1] <= 3)) {
            Connectedness::Connected
        } else {
            Connectedness::Disconnected
        };

    FlopTexture {
        high_card_rank,
        high_card: ch.to_string(),
        high_card_group: format!("{ch}-high"),
        suit_texture,
        pairing,
        connectedness,
    }
}

/// One canonical flop entry inside a weighted subset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeightedFlop {
    /// Canonical 3-card flop sorted by display key.
    pub flop: [Card; 3],
    /// Space-separated board string (e.g. `"Ac Kd 7h"`).
    pub board: String,
    /// Quadrature weight summing to [`TOTAL_RAW_FLOPS`] (`22,100.0`) across the subset.
    pub weight: f64,
    /// Normalized probability (`weight / TOTAL_RAW_FLOPS`).
    pub probability: f64,
    /// Board-texture classification for grouping and filtering.
    pub texture: FlopTexture,
}

/// Summary metadata and measured accuracy bounds for a canonical flop subset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubsetMeta {
    /// Canonical subset identifier string (`"25"`, `"47"`, `"95"`, `"184"`, `"1755"`).
    pub id: &'static str,
    /// Human-readable display label.
    pub label: &'static str,
    /// Concise description of the subset's speed/accuracy tradeoff.
    pub description: &'static str,
    /// Number of canonical flops in the subset.
    pub count: usize,
    /// Sum of quadrature weights (always [`TOTAL_RAW_FLOPS`]).
    pub total_weight: f64,
    /// Worst-case absolute range-equity error (percentage points) across held-out NLHE
    /// matchups vs all 1,755 canonical flops (`docs/engine.md`).
    pub measured_max_holdout_equity_err_pp: f64,
    /// Absolute aggregate Nash-EV error (`% of pot`) on the held-out 1,755-flop CFR
    /// verification benchmark (`docs/engine.md`).
    pub measured_holdout_ev_err_pct_pot: f64,
    /// Weighted percentages `[monotone, two_tone, rainbow]`.
    pub suit_distribution_pct: [f64; 3],
    /// Weighted percentages `[unpaired, paired, trips]`.
    pub pairing_distribution_pct: [f64; 3],
    /// Weighted percentage of connected flops.
    pub connected_pct: f64,
}

fn build_from_table(table: &[(&str, f64)]) -> Vec<WeightedFlop> {
    let raw_sum: f64 = table.iter().map(|&(_, w)| w).sum();
    let scale = TOTAL_RAW_FLOPS / raw_sum;
    table
        .iter()
        .map(|&(board_str, w)| {
            let cards = parse_cards(board_str).expect("embedded canonical flop parses");
            let flop = [cards[0], cards[1], cards[2]];
            let weight = w * scale;
            WeightedFlop {
                flop,
                board: cards_to_string(&flop),
                weight,
                probability: weight / TOTAL_RAW_FLOPS,
                texture: classify_flop_texture(flop),
            }
        })
        .collect()
}

/// Returns the canonical weighted flops for `id`, sorted by canonical display key,
/// with positive weights summing to `22,100.0`.
pub fn canonical_subset(id: SubsetId) -> Vec<WeightedFlop> {
    match id {
        SubsetId::Flops25 => build_from_table(SUBSET_25),
        SubsetId::Flops47 => build_from_table(SUBSET_47),
        SubsetId::Flops95 => build_from_table(SUBSET_95),
        SubsetId::Flops184 => build_from_table(SUBSET_184),
        SubsetId::All1755 => all_canonical_flops()
            .into_iter()
            .map(|cf| {
                let weight = cf.weight as f64;
                WeightedFlop {
                    flop: cf.flop,
                    board: cards_to_string(&cf.flop),
                    weight,
                    probability: weight / TOTAL_RAW_FLOPS,
                    texture: classify_flop_texture(cf.flop),
                }
            })
            .collect(),
    }
}

/// Returns summary metadata, texture distribution, and documented accuracy bounds for `id`.
pub fn subset_meta(id: SubsetId) -> SubsetMeta {
    let flops = canonical_subset(id);
    let total_weight: f64 = flops.iter().map(|f| f.weight).sum();
    let mut suit_pct = [0.0f64; 3];
    let mut pair_pct = [0.0f64; 3];
    let mut conn_pct = 0.0f64;
    for f in &flops {
        let p = (f.weight / total_weight) * 100.0;
        match f.texture.suit_texture {
            SuitTexture::Monotone => suit_pct[0] += p,
            SuitTexture::TwoTone => suit_pct[1] += p,
            SuitTexture::Rainbow => suit_pct[2] += p,
        }
        match f.texture.pairing {
            PairingTexture::Unpaired => pair_pct[0] += p,
            PairingTexture::Paired => pair_pct[1] += p,
            PairingTexture::Trips => pair_pct[2] += p,
        }
        if f.texture.connectedness == Connectedness::Connected {
            conn_pct += p;
        }
    }
    let (eq_err, ev_err) = match id {
        SubsetId::Flops25 => (0.053, MEASURED_EV_ERR_25),
        SubsetId::Flops47 => (0.075, MEASURED_EV_ERR_47),
        SubsetId::Flops95 => (0.075, MEASURED_EV_ERR_95),
        SubsetId::Flops184 => (0.021, MEASURED_EV_ERR_184),
        SubsetId::All1755 => (0.0, 0.0),
    };
    SubsetMeta {
        id: id.as_str(),
        label: id.label(),
        description: id.description(),
        count: flops.len(),
        total_weight,
        measured_max_holdout_equity_err_pp: eq_err,
        measured_holdout_ev_err_pct_pot: ev_err,
        suit_distribution_pct: suit_pct,
        pairing_distribution_pct: pair_pct,
        connected_pct: conn_pct,
    }
}

/// Returns metadata for all five canonical subsets (`25`, `47`, `95`, `184`, `1755`).
pub fn all_subset_metas() -> Vec<SubsetMeta> {
    SubsetId::ALL.into_iter().map(subset_meta).collect()
}

/// Parses, canonicalizes, and weights a caller-supplied list of custom 3-card flops.
///
/// Each flop is mapped to its canonical suit-isomorphic representative and assigned its exact
/// combinatorial orbit weight (`4`, `12`, or `24`) from `all_canonical_flops()`. Duplicate
/// canonical flops are rejected loudly so weights are never accidentally doubled.
pub fn canonicalize_custom_flops(boards: &[String]) -> Result<Vec<WeightedFlop>, String> {
    if boards.is_empty() {
        return Err("custom_flops must contain at least 1 flop".to_string());
    }
    if boards.len() > 1755 {
        return Err("custom_flops cannot exceed 1,755 canonical flops".to_string());
    }

    let orbit_weights: HashMap<[Card; 3], u32> =
        all_canonical_flops().into_iter().map(|cf| (cf.flop, cf.weight)).collect();

    let mut seen: HashSet<[Card; 3]> = HashSet::with_capacity(boards.len());
    let mut parsed: Vec<([Card; 3], f64)> = Vec::with_capacity(boards.len());

    for raw in boards {
        let cards = parse_cards(raw).map_err(|e| format!("invalid flop \"{raw}\": {e}"))?;
        if cards.len() != 3 {
            return Err(format!("flop \"{raw}\" must have exactly 3 cards, found {}", cards.len()));
        }
        let (rep, _) = canonical_flop([cards[0], cards[1], cards[2]]);
        if !seen.insert(rep) {
            return Err(format!(
                "duplicate canonical flop \"{}\" (from \"{raw}\"); each canonical flop may appear once",
                cards_to_string(&rep)
            ));
        }
        let w = *orbit_weights.get(&rep).unwrap_or(&12) as f64;
        parsed.push((rep, w));
    }

    let total_w: f64 = parsed.iter().map(|&(_, w)| w).sum();
    Ok(parsed
        .into_iter()
        .map(|(flop, weight)| WeightedFlop {
            flop,
            board: cards_to_string(&flop),
            weight,
            probability: weight / total_w,
            texture: classify_flop_texture(flop),
        })
        .collect())
}

// Measured out-of-sample Nash EV errors (% of pot) on the 1,755-flop CFR verification
// benchmark (`verify_all_subsets_holdout_nash_ev_vs_1755`, documented in `docs/engine.md`).
const MEASURED_EV_ERR_25: f64 = 1.290;
const MEASURED_EV_ERR_47: f64 = 0.443;
const MEASURED_EV_ERR_95: f64 = 0.362;
const MEASURED_EV_ERR_184: f64 = 0.094;

/// 25-flop canonical weighted subset (generated by `engine/examples/generate_subsets.rs`).
pub(crate) const SUBSET_25: &[(&str, f64)] = &[
    ("Ac Kd 7c", 428.3053),
    ("Ac Qd 2h", 576.5324),
    ("Ac Jd Tc", 595.9096),
    ("Ac Jd 3c", 1013.9002),
    ("Ac 9d 5h", 2108.0737),
    ("Kc Kd Qh", 1177.6832),
    ("Kc Td 8c", 1817.8528),
    ("Kc 7d 5h", 1018.2867),
    ("Qc Jd 9h", 787.7556),
    ("Qc 8c 4d", 2036.8002),
    ("Qc 4c 3c", 495.2830),
    ("Jc 7d 2h", 1525.3012),
    ("Jc 3c 2d", 1190.7916),
    ("Tc 9c 8c", 132.6000),
    ("Tc 6c 6d", 1891.7026),
    ("Tc 6d 5h", 264.0817),
    ("9c 7d 6h", 1028.8857),
    ("9c 3d 2d", 704.5633),
    ("8c 7c 6c", 393.3955),
    ("8c 5c 3c", 171.7861),
    ("8c 5d 4d", 615.2377),
    ("7c 3d 2d", 880.9864),
    ("6c 4c 3d", 561.5360),
    ("4c 3c 3d", 405.6719),
    ("4c 3d 3h", 277.0776),
];

/// 47-flop canonical weighted subset (generated by `engine/examples/generate_subsets.rs`).
pub(crate) const SUBSET_47: &[(&str, f64)] = &[
    ("Ac Ad 9h", 315.9491),
    ("Ac Kd 6h", 551.7918),
    ("Ac Qd Tc", 246.6718),
    ("Ac Qd 7h", 755.8264),
    ("Ac Jd 5h", 297.3582),
    ("Ac Td 7h", 821.4653),
    ("Ac 6c 4c", 327.4661),
    ("Ac 5d 2d", 499.1080),
    ("Ac 4d 3d", 531.6399),
    ("Ac 4d 2c", 476.2511),
    ("Kc Kd 7h", 476.0791),
    ("Kc Jd 5c", 702.7632),
    ("Kc Tc 8d", 809.3407),
    ("Kc Td 9h", 397.5092),
    ("Kc 9c 8d", 964.9106),
    ("Kc 6d 4h", 676.4323),
    ("Qc Qd 2h", 374.4300),
    ("Qc Jd 5d", 831.4151),
    ("Qc 9d 2d", 1060.9127),
    ("Qc 8d 6c", 1087.8821),
    ("Jc Td 8d", 491.5925),
    ("Jc 8d 2c", 676.7768),
    ("Jc 7d 5d", 931.7258),
    ("Jc 5d 3h", 413.9918),
    ("Jc 2c 2d", 233.6457),
    ("Tc Td 8h", 324.9392),
    ("Tc Td 4h", 352.5329),
    ("Tc 4c 3c", 498.5555),
    ("Tc 4d 3d", 993.5478),
    ("9c 9d 2h", 186.8537),
    ("9c 8d 4h", 454.8425),
    ("9c 6c 6d", 714.1054),
    ("9c 3c 2c", 328.9086),
    ("8c 7d 7h", 295.6738),
    ("8c 6d 3h", 475.3249),
    ("8c 5d 4d", 385.8199),
    ("8c 3d 3h", 112.0335),
    ("7c 6d 3h", 352.6502),
    ("7c 4d 2h", 526.4833),
    ("6c 6d 5h", 75.9736),
    ("6c 4c 3d", 393.0123),
    ("6c 4d 3h", 112.1772),
    ("4c 3c 3d", 129.4440),
    ("4c 3d 3h", 77.7806),
    ("4c 3d 2h", 213.5142),
    ("3c 2d 2h", 72.3595),
    ("2c 2d 2h", 70.5319),
];

/// 95-flop canonical weighted subset (generated by `engine/examples/generate_subsets.rs`).
pub(crate) const SUBSET_95: &[(&str, f64)] = &[
    ("Ac Ad 8h", 252.2510),
    ("Ac Kc Qd", 223.5868),
    ("Ac Kd 9d", 506.8676),
    ("Ac Kd 5c", 189.2640),
    ("Ac Qc 4d", 236.5775),
    ("Ac Qd Jc", 302.2231),
    ("Ac Jd 8h", 495.3782),
    ("Ac Tc 6d", 314.1901),
    ("Ac Td Th", 414.0616),
    ("Ac 9d 6d", 457.4760),
    ("Ac 7d 5c", 222.6065),
    ("Ac 6c 4c", 259.5364),
    ("Ac 6d 2d", 372.3483),
    ("Ac 5d 2h", 443.3214),
    ("Ac 4c 4d", 117.3243),
    ("Kc Kd Tc", 53.7244),
    ("Kc Kd 5h", 122.9814),
    ("Kc Kd 3h", 193.1993),
    ("Kc Qc Td", 87.7927),
    ("Kc Qc 7d", 132.8968),
    ("Kc Qc 6c", 84.0151),
    ("Kc Qc 5d", 37.9907),
    ("Kc Qd Jd", 194.8047),
    ("Kc Qd 8h", 199.2299),
    ("Kc Qd 7d", 141.7148),
    ("Kc Jc 4d", 205.7154),
    ("Kc Jd 8c", 160.1902),
    ("Kc Jd 7d", 247.9636),
    ("Kc Tc 8d", 129.8860),
    ("Kc 9d 5c", 276.6945),
    ("Kc 8c 7d", 196.1951),
    ("Kc 8c 6d", 131.6643),
    ("Kc 8d 2h", 366.7006),
    ("Kc 5d 4h", 281.2153),
    ("Kc 5d 2h", 361.0295),
    ("Kc 4c 2d", 268.9220),
    ("Kc 4d 4h", 174.8990),
    ("Qc Qd 4h", 356.8582),
    ("Qc Qd 3c", 189.7011),
    ("Qc Jd 6c", 395.3612),
    ("Qc Tc 5d", 319.8733),
    ("Qc Td 6c", 371.3175),
    ("Qc 9d 2c", 607.7492),
    ("Qc 7d 6h", 510.6360),
    ("Qc 7d 2c", 439.7192),
    ("Qc 4c 4d", 164.4863),
    ("Jc Jd 9c", 189.6923),
    ("Jc Jd 3h", 190.0061),
    ("Jc Td 8h", 373.5731),
    ("Jc 9c 5c", 201.8181),
    ("Jc 8c 7d", 337.0541),
    ("Jc 8d 5h", 253.4544),
    ("Jc 7d 3c", 242.2079),
    ("Jc 6c 2d", 267.4270),
    ("Jc 5c 3d", 154.6777),
    ("Jc 4c 3d", 234.1494),
    ("Jc 4d 2c", 293.8865),
    ("Tc 9d 8h", 287.8556),
    ("Tc 9d 5h", 371.0053),
    ("Tc 8d 4c", 123.4652),
    ("Tc 7d 5c", 132.0865),
    ("Tc 7d 2c", 280.9382),
    ("Tc 7d 2d", 292.8839),
    ("Tc 6c 4d", 185.3024),
    ("Tc 5c 4d", 146.1894),
    ("Tc 5c 3d", 167.8031),
    ("Tc 4c 3c", 187.1905),
    ("9c 9d 3h", 419.7290),
    ("9c 8c 4c", 241.4114),
    ("9c 8d 7h", 379.1859),
    ("9c 7d 7h", 312.4017),
    ("9c 6c 3d", 337.0185),
    ("8c 8d 3h", 112.9014),
    ("8c 6d 3d", 234.0893),
    ("8c 5d 4c", 150.7392),
    ("8c 5d 2h", 364.5208),
    ("8c 4d 3h", 384.7847),
    ("7c 6d 5h", 142.9523),
    ("7c 6d 3c", 127.1147),
    ("7c 6d 3d", 124.5835),
    ("7c 5d 4d", 35.9540),
    ("7c 4d 3h", 266.6223),
    ("7c 4d 2c", 197.8338),
    ("6c 6d 4c", 36.3173),
    ("6c 6d 3h", 99.4930),
    ("6c 4c 3d", 144.1154),
    ("6c 4d 3h", 297.2567),
    ("5c 4c 3c", 64.3679),
    ("5c 4d 4h", 35.8840),
    ("4c 4d 3h", 70.1978),
    ("4c 4d 2h", 127.8885),
    ("4c 3c 3d", 35.4323),
    ("4c 3c 2c", 106.3505),
    ("4c 3d 3h", 69.4531),
    ("2c 2d 2h", 56.5941),
];

/// 184-flop canonical weighted subset (generated by `engine/examples/generate_subsets.rs`).
pub(crate) const SUBSET_184: &[(&str, f64)] = &[
    ("Ac Ad 9c", 305.0884),
    ("Ac Ad 7c", 263.2342),
    ("Ac Kc Qd", 110.6418),
    ("Ac Kc Td", 135.8717),
    ("Ac Kc 9d", 217.3636),
    ("Ac Kd Qc", 109.1424),
    ("Ac Kd 2c", 128.5915),
    ("Ac Qc 7d", 218.5260),
    ("Ac Qd Tc", 174.4283),
    ("Ac Jc Td", 99.7420),
    ("Ac Jc 2d", 250.4085),
    ("Ac Jd 9h", 353.3023),
    ("Ac Tc 8d", 199.7006),
    ("Ac Td Th", 176.0453),
    ("Ac Td 6h", 236.9781),
    ("Ac 9d 2d", 215.0838),
    ("Ac 7d 6h", 249.6165),
    ("Ac 6c 4c", 34.0187),
    ("Ac 6d 3h", 316.0228),
    ("Ac 6d 2c", 234.6493),
    ("Ac 6d 2h", 251.7782),
    ("Ac 5d 4d", 226.8665),
    ("Ac 4c 2d", 148.3819),
    ("Ac 3d 2c", 151.7146),
    ("Kc Kd Kh", 22.9563),
    ("Kc Kd 2c", 96.4189),
    ("Kc Qc 7c", 18.0529),
    ("Kc Qd Tc", 102.0468),
    ("Kc Qd Th", 93.9535),
    ("Kc Qd 9h", 79.9781),
    ("Kc Qd 8h", 97.6345),
    ("Kc Qd 5c", 194.7263),
    ("Kc Qd 2c", 87.2308),
    ("Kc Qd 2h", 80.5720),
    ("Kc Jd 9d", 106.5543),
    ("Kc Jd 9h", 103.9579),
    ("Kc Jd 7h", 128.3146),
    ("Kc Jd 2h", 116.1774),
    ("Kc Tc 7d", 76.6477),
    ("Kc Td 9h", 81.5851),
    ("Kc Td 8c", 79.1098),
    ("Kc Td 7c", 80.6794),
    ("Kc Td 5h", 159.9241),
    ("Kc Td 3c", 111.7111),
    ("Kc 9c 8d", 90.8182),
    ("Kc 9c 7d", 94.3800),
    ("Kc 9c 5c", 18.0680),
    ("Kc 9c 2c", 18.1668),
    ("Kc 9d 3d", 120.4972),
    ("Kc 8c 7d", 52.5579),
    ("Kc 8d 6h", 81.1463),
    ("Kc 8d 5c", 128.5121),
    ("Kc 8d 5h", 130.1413),
    ("Kc 8d 4h", 78.7744),
    ("Kc 8d 3h", 67.2690),
    ("Kc 8d 2c", 19.0169),
    ("Kc 8d 2h", 20.2469),
    ("Kc 7d 5c", 135.4090),
    ("Kc 7d 3c", 97.0849),
    ("Kc 7d 2h", 19.2174),
    ("Kc 6d 3h", 158.6741),
    ("Kc 6d 2h", 97.1396),
    ("Kc 5d 2h", 133.4880),
    ("Kc 4d 3h", 159.5276),
    ("Kc 4d 2h", 92.3762),
    ("Kc 3d 3h", 139.4785),
    ("Kc 3d 2d", 95.1154),
    ("Kc 3d 2h", 94.2390),
    ("Qc Qd 5h", 241.2433),
    ("Qc Jc 5d", 230.6143),
    ("Qc Jc 4c", 20.5555),
    ("Qc Jd 9c", 111.1370),
    ("Qc Jd 8h", 20.9925),
    ("Qc Jd 7h", 137.1052),
    ("Qc Tc 6c", 18.3788),
    ("Qc Tc 6d", 132.7129),
    ("Qc Tc 4d", 121.2840),
    ("Qc Td 7c", 82.0947),
    ("Qc Td 6h", 131.6099),
    ("Qc Td 2c", 56.0692),
    ("Qc 9c 7c", 18.5163),
    ("Qc 9c 6c", 18.4246),
    ("Qc 9c 5d", 189.7095),
    ("Qc 9c 3c", 18.4010),
    ("Qc 9d 7h", 99.4103),
    ("Qc 9d 6c", 137.9381),
    ("Qc 8c 6c", 18.2682),
    ("Qc 8c 5c", 18.7943),
    ("Qc 8c 4c", 18.2720),
    ("Qc 8c 3c", 18.2925),
    ("Qc 8c 2c", 18.2508),
    ("Qc 8d 7c", 70.9900),
    ("Qc 8d 5h", 151.5415),
    ("Qc 8d 4c", 102.3628),
    ("Qc 8d 4h", 101.2042),
    ("Qc 8d 3c", 91.3436),
    ("Qc 8d 3h", 89.1518),
    ("Qc 7c 6c", 18.4775),
    ("Qc 7c 4c", 18.5264),
    ("Qc 7c 3c", 18.5233),
    ("Qc 7d 5h", 160.3025),
    ("Qc 6c 4c", 18.5177),
    ("Qc 6c 3c", 18.5223),
    ("Qc 6d 5h", 206.3971),
    ("Qc 5c 4c", 19.9199),
    ("Qc 5c 3c", 20.0680),
    ("Qc 5d 4d", 192.3242),
    ("Qc 5d 2h", 157.1975),
    ("Qc 4c 2c", 18.4894),
    ("Qc 3c 2c", 18.5195),
    ("Jc Jd Th", 295.7221),
    ("Jc Tc 4d", 243.0853),
    ("Jc Tc 2d", 178.7871),
    ("Jc Td 9c", 64.9465),
    ("Jc Td 4c", 242.1624),
    ("Jc 8c 7d", 122.7869),
    ("Jc 8c 4d", 270.2489),
    ("Jc 8c 3d", 258.9641),
    ("Jc 7c 7d", 245.6644),
    ("Jc 7d 2h", 208.8244),
    ("Jc 4d 4h", 347.8633),
    ("Jc 2c 2d", 261.4045),
    ("Tc Td 6h", 218.3266),
    ("Tc 9c 8d", 183.5393),
    ("Tc 9c 4c", 27.0914),
    ("Tc 9c 3c", 26.5071),
    ("Tc 9d 7c", 122.9236),
    ("Tc 8c 8d", 148.7680),
    ("Tc 8c 7d", 109.7903),
    ("Tc 8c 5c", 24.2509),
    ("Tc 8c 5d", 236.4155),
    ("Tc 8c 4c", 21.1221),
    ("Tc 8c 3c", 20.3215),
    ("Tc 8c 2c", 18.1151),
    ("Tc 8d 6h", 117.5851),
    ("Tc 7c 5c", 25.1852),
    ("Tc 7c 4c", 21.4523),
    ("Tc 7c 3c", 21.3011),
    ("Tc 7c 2c", 18.2568),
    ("Tc 7d 5c", 206.6371),
    ("Tc 7d 3h", 164.2845),
    ("Tc 6c 5c", 26.2478),
    ("Tc 6c 4c", 19.9758),
    ("Tc 6c 2c", 18.1557),
    ("Tc 6d 5d", 247.5414),
    ("Tc 5c 4c", 21.8845),
    ("Tc 5c 3c", 26.4890),
    ("Tc 5c 2c", 20.0865),
    ("Tc 4c 3c", 20.1995),
    ("Tc 4c 2c", 18.2441),
    ("Tc 3c 2c", 18.6801),
    ("9c 8c 3d", 134.9065),
    ("9c 8d 4h", 126.0887),
    ("9c 8d 3c", 129.9624),
    ("9c 8d 3h", 123.6176),
    ("9c 8d 2h", 61.7515),
    ("9c 7c 3d", 133.0816),
    ("9c 6d 6h", 204.0687),
    ("9c 6d 2d", 103.1623),
    ("9c 5c 5d", 274.0479),
    ("9c 5c 3d", 198.7016),
    ("9c 5d 4h", 206.8249),
    ("8c 7c 4d", 190.3753),
    ("8c 7d 5c", 188.7199),
    ("8c 7d 2h", 155.9585),
    ("8c 6c 3c", 61.7299),
    ("8c 6c 2c", 27.2381),
    ("8c 6d 2c", 212.9597),
    ("8c 5c 3c", 79.9124),
    ("8c 4c 3c", 72.6320),
    ("8c 4c 2c", 29.1474),
    ("8c 3c 2c", 31.2628),
    ("8c 3d 2h", 206.9304),
    ("7c 6d 5h", 294.1798),
    ("7c 6d 3h", 282.8648),
    ("7c 4d 2d", 296.5727),
    ("6c 4c 3d", 129.7438),
    ("6c 4d 3h", 141.1129),
    ("6c 3c 2d", 96.0438),
    ("6c 3d 2c", 96.3352),
    ("6c 3d 2d", 99.1299),
    ("4c 3c 3d", 256.4435),
    ("4c 3d 3h", 266.1305),
    ("2c 2d 2h", 41.2977),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::NUM_CARDS;
    use crate::range::{combo_cards, Range, NUM_COMBOS};
    use crate::terminal::{fold_ev, showdown_ev_ranked, Hand, SortedRanks};

    #[test]
    fn all_canonical_subsets_have_valid_unique_representatives_and_weights() {
        for id in SubsetId::ALL {
            let flops = canonical_subset(id);
            assert_eq!(flops.len(), id.count(), "subset {} count mismatch", id.as_str());

            let mut seen = HashSet::with_capacity(flops.len());
            let mut wsum = 0.0f64;
            let mut psum = 0.0f64;
            for wf in &flops {
                let (rep, perm) = canonical_flop(wf.flop);
                assert_eq!(rep, wf.flop, "{} in subset {} is not canonical", wf.board, id.as_str());
                assert_eq!(perm, [0, 1, 2, 3]);
                assert!(seen.insert(wf.flop), "duplicate flop {} in subset {}", wf.board, id.as_str());
                assert!(wf.weight > 0.0, "non-positive weight in subset {}", id.as_str());
                wsum += wf.weight;
                psum += wf.probability;
            }
            assert!((wsum - TOTAL_RAW_FLOPS).abs() < 1e-6, "subset {} weight sum {wsum} != 22100", id.as_str());
            assert!((psum - 1.0).abs() < 1e-9, "subset {} probability sum {psum} != 1", id.as_str());
        }
    }

    #[test]
    fn subset_texture_distributions_match_full_1755_within_tight_bounds() {
        let full = subset_meta(SubsetId::All1755);
        // Exact combinatorial ground truth on 22,100 flops:
        // Monotone 5.18%, Two-Tone 55.06%, Rainbow 39.76%; Unpaired 82.82%, Paired 16.94%, Trips 0.24%.
        assert!((full.suit_distribution_pct[0] - 5.1765).abs() < 0.01);
        assert!((full.suit_distribution_pct[1] - 55.0588).abs() < 0.01);
        assert!((full.suit_distribution_pct[2] - 39.7647).abs() < 0.01);
        assert!((full.pairing_distribution_pct[0] - 82.8235).abs() < 0.01);
        assert!((full.pairing_distribution_pct[1] - 16.9412).abs() < 0.01);
        assert!((full.pairing_distribution_pct[2] - 0.2353).abs() < 0.01);

        for id in [SubsetId::Flops25, SubsetId::Flops47, SubsetId::Flops95, SubsetId::Flops184] {
            let meta = subset_meta(id);
            for s in 0..3 {
                assert!(
                    (meta.suit_distribution_pct[s] - full.suit_distribution_pct[s]).abs() < 0.5,
                    "subset {} suit[{s}] drift: {:.2}% vs {:.2}%",
                    id.as_str(),
                    meta.suit_distribution_pct[s],
                    full.suit_distribution_pct[s]
                );
            }
            for p in 0..3 {
                assert!(
                    (meta.pairing_distribution_pct[p] - full.pairing_distribution_pct[p]).abs() < 0.5,
                    "subset {} pairing[{p}] drift: {:.2}% vs {:.2}%",
                    id.as_str(),
                    meta.pairing_distribution_pct[p],
                    full.pairing_distribution_pct[p]
                );
            }
            assert!(
                (meta.connected_pct - full.connected_pct).abs() < 0.5,
                "subset {} connected drift: {:.2}% vs {:.2}%",
                id.as_str(),
                meta.connected_pct,
                full.connected_pct
            );
            if id != SubsetId::Flops25 {
                assert!(meta.pairing_distribution_pct[2] > 0.0, "subset {} must include trips", id.as_str());
            }
        }
    }

    #[test]
    fn texture_classifier_tags_key_boards_correctly() {
        let check = |s: &str, hi: &str, suit: SuitTexture, pair: PairingTexture, conn: Connectedness| {
            let cards = parse_cards(s).unwrap();
            let tex = classify_flop_texture([cards[0], cards[1], cards[2]]);
            assert_eq!(tex.high_card, hi, "{s}");
            assert_eq!(tex.suit_texture, suit, "{s}");
            assert_eq!(tex.pairing, pair, "{s}");
            assert_eq!(tex.connectedness, conn, "{s}");
        };
        check("Ac Kc Qc", "A", SuitTexture::Monotone, PairingTexture::Unpaired, Connectedness::Connected);
        check("Ac 5d 2h", "A", SuitTexture::Rainbow, PairingTexture::Unpaired, Connectedness::Connected);
        check("Ac 8d 2h", "A", SuitTexture::Rainbow, PairingTexture::Unpaired, Connectedness::Disconnected);
        check("Qs Qd 7s", "Q", SuitTexture::TwoTone, PairingTexture::Paired, Connectedness::Disconnected);
        check("2c 2d 2h", "2", SuitTexture::Rainbow, PairingTexture::Trips, Connectedness::Disconnected);
        check("9c 8d 7h", "9", SuitTexture::Rainbow, PairingTexture::Unpaired, Connectedness::Connected);
    }

    #[test]
    fn custom_flops_canonicalize_and_reject_duplicates() {
        let custom = canonicalize_custom_flops(&["Ah Kh 2c".into(), "7s 5s 2s".into()]).unwrap();
        assert_eq!(custom.len(), 2);
        assert_eq!(custom[0].board, "Ac Kc 2d");
        assert_eq!(custom[0].weight, 12.0);
        assert_eq!(custom[1].board, "7c 5c 2c");
        assert_eq!(custom[1].weight, 4.0);
        assert!((custom[0].probability - 0.75).abs() < 1e-9);
        assert!((custom[1].probability - 0.25).abs() < 1e-9);

        // Isomorphic duplicate must be rejected.
        assert!(canonicalize_custom_flops(&["Ah Kh 2c".into(), "As Ks 2d".into()]).is_err());
        assert!(canonicalize_custom_flops(&[]).is_err());
        assert!(canonicalize_custom_flops(&["As Kd".into()]).is_err());
    }

    /// Exact 7-card runout OOP equity on one flop (fast helper for subset accuracy tests).
    fn exact_flop_equity(flop: [Card; 3], oop: &[f32; NUM_COMBOS], ip: &[f32; NUM_COMBOS]) -> f64 {
        let (f0, f1, f2) = (flop[0], flop[1], flop[2]);
        let is_flop = |c: Card| c == f0 || c == f1 || c == f2;
        let mut live_hands: Vec<Hand> = Vec::with_capacity(1128);
        let mut live_idx: Vec<usize> = Vec::with_capacity(1128);
        for idx in 0..NUM_COMBOS {
            let (a, b) = combo_cards(idx);
            if !is_flop(a) && !is_flop(b) {
                live_hands.push((a, b));
                live_idx.push(idx);
            }
        }
        let n = live_hands.len();
        let ip_w: Vec<f32> = live_idx.iter().map(|&i| ip[i]).collect();
        let mut compat = vec![0.0f32; n];
        fold_ev(&live_hands, &live_hands, &ip_w, 1.0, &mut compat);
        let mut nz_oop = Vec::new();
        let mut pair_mass = 0.0f64;
        for (i, &ci) in live_idx.iter().enumerate() {
            if oop[ci] > 0.0 {
                nz_oop.push((i, oop[ci]));
                pair_mass += oop[ci] as f64 * compat[i] as f64;
            }
        }
        let den = 990.0 * pair_mass;
        let deck: Vec<Card> = (0..NUM_CARDS as u8).filter(|&c| !is_flop(c)).collect();
        let mut ip_masked = vec![0.0f32; n];
        let mut out_eq = vec![0.0f32; n];
        let mut num = 0.0f64;
        for (ti, &t) in deck.iter().enumerate() {
            for &r in deck.iter().skip(ti + 1) {
                let board = [f0, f1, f2, t, r];
                let ranks = SortedRanks::new(&board, &live_hands);
                for i in 0..n {
                    let h = live_hands[i];
                    ip_masked[i] = if h.0 == t || h.1 == t || h.0 == r || h.1 == r { 0.0 } else { ip_w[i] };
                }
                showdown_ev_ranked(&live_hands, &ranks, &live_hands, &ranks, &ip_masked, 1.0, 0.0, 0.5, &mut out_eq);
                for &(i, w) in &nz_oop {
                    let h = live_hands[i];
                    if h.0 != t && h.1 != t && h.0 != r && h.1 != r {
                        num += w as f64 * out_eq[i] as f64;
                    }
                }
            }
        }
        num / den
    }

    #[test]
    fn subset_25_and_47_reproduce_full_1755_holdout_range_equity() {
        // Held-out HJ vs BB SRP matchup: exact 1,755-flop ground truth = 0.565234
        // (verified by `generate_subsets.rs` across all 22,100 raw flops).
        let oop = Range::parse("33+,A2s+,K8s+,Q9s+,J9s+,T8s+,98s,87s,76s,ATo+,KJo+,QJo").unwrap();
        let ip = Range::parse("22-JJ,A2s-AQs,K3s+,Q5s+,J7s+,T7s+,96s+,86s+,75s+,65s,54s,A5o-AQo,K9o+,Q9o+,J9o+,T9o")
            .unwrap();
        let mut oa = [0.0f32; NUM_COMBOS];
        let mut ia = [0.0f32; NUM_COMBOS];
        oa.copy_from_slice(oop.weights());
        ia.copy_from_slice(ip.weights());

        let ground_truth = 0.565234f64;
        for (id, bound_pp) in [(SubsetId::Flops25, 0.15), (SubsetId::Flops47, 0.15)] {
            let flops = canonical_subset(id);
            let est: f64 = flops.iter().map(|wf| wf.probability * exact_flop_equity(wf.flop, &oa, &ia)).sum();
            let err_pp = (est - ground_truth).abs() * 100.0;
            assert!(
                err_pp <= bound_pp,
                "subset {} holdout equity error {err_pp:.4}pp exceeds {bound_pp}pp (est={est:.6} vs {ground_truth:.6})",
                id.as_str()
            );
        }
    }

    /// Full 1,755-flop out-of-sample Nash equilibrium EV verification (`--ignored --nocapture`).
    ///
    /// Solves a held-out flop check-or-shove game across all 1,755 canonical flops with the
    /// real DCFR solver and verifies that every canonical subset (`25`/`47`/`95`/`184`)
    /// reproduces full-1,755 aggregate Nash OOP EV within tight `% of pot` bounds.
    fn solve_holdout_flop_ev(board: &str) -> f64 {
        use crate::cfr::{DcfrParams, Solver, StorageMode};
        use crate::config::{BetSizings, PlayerSizings, Sizings, SolveConfig, StreetSizings};
        use crate::nlhe::NlheGame;

        let flop_jam = StreetSizings {
            bet: Sizings { percents: vec![], allin: true },
            raise: Sizings { percents: vec![], allin: true },
            donk: Sizings::default(),
        };
        let empty = StreetSizings::default();
        let cfg = SolveConfig {
            board: board.to_string(),
            oop_range: "QQ+,AKs,AQs,KQs,JTs,87s".to_string(),
            ip_range: "JJ+,AJs+,KQs,QJs,T9s,76s".to_string(),
            starting_pot: 10.0,
            effective_stack: 10.0,
            raise_cap: 1,
            allin_threshold: 67.0,
            max_iterations: 35,
            target_exploitability: 0.5,
            sizings: BetSizings {
                oop: PlayerSizings { flop: flop_jam.clone(), turn: empty.clone(), river: empty.clone() },
                ip: PlayerSizings { flop: flop_jam, turn: empty.clone(), river: empty },
            },
            ..Default::default()
        };
        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new_with_storage(game, StorageMode::F32);
        let params = DcfrParams::from_config(&cfg);
        solver.run(35, &params, 0, |_, _, _| {});
        let br = solver.exploitability();
        0.5 * (br.br[0] - br.br[1]) as f64
    }

    #[test]
    #[ignore]
    fn verify_all_subsets_holdout_nash_ev_vs_1755() {
        let all = canonical_subset(SubsetId::All1755);
        #[cfg(feature = "parallel")]
        let ev_by_flop: HashMap<[Card; 3], f64> = {
            use rayon::prelude::*;
            all.par_iter().map(|wf| (wf.flop, solve_holdout_flop_ev(&wf.board))).collect()
        };
        #[cfg(not(feature = "parallel"))]
        let ev_by_flop: HashMap<[Card; 3], f64> =
            all.iter().map(|wf| (wf.flop, solve_holdout_flop_ev(&wf.board))).collect();
        let true_ev: f64 = all.iter().map(|wf| wf.probability * ev_by_flop[&wf.flop]).sum();
        eprintln!("Full 1,755-flop holdout Nash OOP EV (pot=10.0): {true_ev:+.6} chips");

        let mut results = Vec::new();
        for id in [SubsetId::Flops25, SubsetId::Flops47, SubsetId::Flops95, SubsetId::Flops184] {
            let sub = canonical_subset(id);
            let est: f64 = sub.iter().map(|wf| wf.probability * ev_by_flop[&wf.flop]).sum();
            let err_pct_pot = (est - true_ev).abs() / 10.0 * 100.0;
            eprintln!("Subset {:>4}: est={est:+.6} chips, err={err_pct_pot:.4}% pot", id.as_str());
            results.push((id, err_pct_pot));
        }
        for ((id, err_pct_pot), max_err_pct_pot) in results.into_iter().zip([1.50, 1.00, 0.75, 0.50]) {
            assert!(
                err_pct_pot <= max_err_pct_pot,
                "subset {} holdout Nash EV error {err_pct_pot:.4}% pot exceeds {max_err_pct_pot}% pot",
                id.as_str()
            );
        }
    }

    #[test]
    fn subsets_reproduce_pinned_1755_holdout_nash_ev_within_bounds() {
        // Ground truth measured across all 1,755 canonical flops by
        // `verify_all_subsets_holdout_nash_ev_vs_1755`: +0.426626 chips on pot = 10.0.
        const TRUE_1755_EV: f64 = 0.426626;

        // Verify 25- and 47-flop subsets directly in normal test runs (~4s in release);
        // full 25/47/95/184 vs freshly-solved 1,755 is verified by the `--ignored` test above.
        let mut unique: HashMap<[Card; 3], String> = HashMap::new();
        for id in [SubsetId::Flops25, SubsetId::Flops47] {
            for wf in canonical_subset(id) {
                unique.entry(wf.flop).or_insert(wf.board);
            }
        }
        let unique_vec: Vec<([Card; 3], String)> = unique.into_iter().collect();
        #[cfg(feature = "parallel")]
        let ev_by_flop: HashMap<[Card; 3], f64> = {
            use rayon::prelude::*;
            unique_vec.par_iter().map(|(f, b)| (*f, solve_holdout_flop_ev(b))).collect()
        };
        #[cfg(not(feature = "parallel"))]
        let ev_by_flop: HashMap<[Card; 3], f64> =
            unique_vec.iter().map(|(f, b)| (*f, solve_holdout_flop_ev(b))).collect();

        for (id, max_err_pct_pot) in [(SubsetId::Flops25, 1.40), (SubsetId::Flops47, 0.55)] {
            let sub = canonical_subset(id);
            let est: f64 = sub.iter().map(|wf| wf.probability * ev_by_flop[&wf.flop]).sum();
            let err_pct_pot = (est - TRUE_1755_EV).abs() / 10.0 * 100.0;
            assert!(
                err_pct_pot <= max_err_pct_pot,
                "subset {} holdout Nash EV error {err_pct_pot:.4}% pot exceeds {max_err_pct_pot}% pot",
                id.as_str()
            );
        }
    }
}
