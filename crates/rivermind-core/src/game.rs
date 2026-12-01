//! The trained game (P9.3c): compiled trees, card buckets and the layout of
//! the flat regret and strategy arrays, as `rivermind/bots/blueprint/game.py`
//! lays them out, and the training document the trainer reads.
//!
//! The slot of action *i* at node *v* for bucket *b* on street *s* of depth
//! class *d* is `base[d][s] + b × width[d][s] + offset[v] + i`.

use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::abstraction::Abstraction;
use crate::mccfr::GAME_KIND;
use crate::parity::hex;
use crate::tree::{Tree, compile_tree};

/// Compiled trees for each depth class, and the buckets on each street.
pub struct Game {
    pub abstraction: String,
    pub trees: Vec<Tree>,
    pub buckets: [usize; 4],
}

impl Game {
    /// Compile `abstraction`'s trees at `depths` (its own depth classes when empty).
    pub fn compile(abstraction: &Abstraction, depths: &[i64], buckets: [usize; 4]) -> Game {
        let depths = if depths.is_empty() { abstraction.depths } else { depths };
        let trees = std::thread::scope(|scope| {
            let handles: Vec<_> = depths.iter().map(|&d| scope.spawn(move || compile_tree(d, abstraction))).collect();
            handles.into_iter().map(|h| h.join().expect("a tree compiles")).collect()
        });
        Game { abstraction: abstraction.name.to_string(), trees, buckets }
    }

    pub fn base(&self) -> Vec<[usize; 4]> {
        let mut at = 0;
        self.trees
            .iter()
            .map(|tree| {
                std::array::from_fn(|s| {
                    let start = at;
                    at += tree.width[s] * self.buckets[s];
                    start
                })
            })
            .collect()
    }

    pub fn size(&self) -> usize {
        self.trees.iter().map(|t| (0..4).map(|s| t.width[s] * self.buckets[s]).sum::<usize>()).sum()
    }

    pub fn info_sets(&self, d: usize) -> usize {
        (0..4).map(|s| self.trees[d].nodes_on(s) * self.buckets[s]).sum()
    }

    /// Each depth class is trained in proportion to its info sets.
    pub fn depth_weights(&self) -> Vec<f64> {
        let counts: Vec<usize> = (0..self.trees.len()).map(|d| self.info_sets(d)).collect();
        let total: usize = counts.iter().sum();
        counts.iter().map(|&c| c as f64 / total as f64).collect()
    }

    /// What `Game.describe()` records in a checkpoint's manifest.
    pub fn describe(&self) -> Value {
        let trees: Vec<Value> = self
            .trees
            .iter()
            .enumerate()
            .map(|(d, tree)| {
                let mut summary = tree.summary();
                summary["info_sets"] = json!(self.info_sets(d));
                summary
            })
            .collect();
        json!({
            "buckets": self.buckets,
            "size": self.size(),
            "base": self.base(),
            "depth_weights": self.depth_weights(),
            "trees": trees,
        })
    }

    /// The training document (`train.training_game`): each tree's walk columns
    /// (a multiway tree's with its contributions, folds and terminal pots and
    /// seats) and the array layout, with what a checkpoint's manifest records.
    pub fn training_document(&self, cards: Value) -> Result<Value, String> {
        let seats = self.trees[0].seats;
        if self.trees.iter().any(|t| t.seats != seats || t.multiway != self.trees[0].multiway) {
            return Err("the game's trees differ in seats or kind".into());
        }
        let trees: Vec<Value> = self
            .trees
            .iter()
            .map(|t| {
                let mut tree = json!({
                    "depth": t.depth,
                    "sha256": t.sha256(),
                    "width": t.width,
                    "player": t.player,
                    "street": t.street,
                    "offset": t.offset,
                    "child_start": t.child_start,
                    "children": t.children,
                    "terminal_fold": t.terminal_kind.iter().map(|&k| k == crate::tree::FOLD).collect::<Vec<_>>(),
                    "terminal_value": t.terminal_value,
                });
                if t.multiway {
                    tree["multiway"] = json!(true);
                    tree["contribution"] = json!(t.contribution);
                    tree["folds"] = json!((0..t.len()).map(|v| t.tokens_of(v)[0] == "f").collect::<Vec<_>>());
                    tree["terminal_pot"] = json!(t.terminal_pot);
                    tree["terminal_live"] = json!(t.terminal_live);
                }
                tree
            })
            .collect();
        Ok(json!({
            "format": 1,
            "kind": GAME_KIND,
            "abstraction": self.abstraction,
            "buckets": self.buckets,
            "size": self.size(),
            "base": self.base(),
            "depth_weights": self.depth_weights(),
            "trees": trees,
            "seats": seats,
            "depths": self.trees.iter().map(|t| t.depth).collect::<Vec<_>>(),
            "describe": self.describe(),
            "cards": cards,
            "engine": engine_identity(),
        }))
    }
}

/// A card table set's buckets on each street and what a manifest records of
/// it (`CardDealer.describe()`): its abstraction, seed and files' SHA-256s.
pub fn table_set(path: &Path) -> Result<([usize; 4], Value), String> {
    let file = path.join("manifest.json");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let settings = &manifest["settings"];
    let count = |street: &str| {
        settings[format!("{street}_buckets")]
            .as_u64()
            .map(|n| n as usize)
            .ok_or(format!("{} names no {street} buckets", file.display()))
    };
    let buckets = [169, count("flop")?, count("turn")?, count("river")?];
    let files = manifest["files"].as_object().ok_or(format!("{} lists no files", file.display()))?;
    let sha: serde_json::Map<String, Value> = files.iter().map(|(k, v)| (k.clone(), v["sha256"].clone())).collect();
    let cards = json!({
        "kind": "card-tables",
        "path": path.display().to_string(),
        "abstraction": settings["abstraction"],
        "seed": settings["seed"],
        "sha256": sha,
    });
    Ok((buckets, cards))
}

/// The code the trees were compiled from: this crate's version and a hash of
/// the engine and tree sources (the Rust counterpart of `engine_identity`).
pub fn engine_identity() -> Value {
    const SOURCES: [(&str, &[u8]); 8] = [
        ("abstraction.rs", include_bytes!("abstraction.rs")),
        ("cards.rs", include_bytes!("cards.rs")),
        ("evaluator.rs", include_bytes!("evaluator.rs")),
        ("game.rs", include_bytes!("game.rs")),
        ("pots.rs", include_bytes!("pots.rs")),
        ("seating.rs", include_bytes!("seating.rs")),
        ("state.rs", include_bytes!("state.rs")),
        ("tree.rs", include_bytes!("tree.rs")),
    ];
    let mut digest = Sha256::new();
    for (name, bytes) in SOURCES {
        digest.update(name.as_bytes());
        digest.update([0]);
        digest.update(bytes);
        digest.update([0]);
    }
    json!({"package": format!("rivermind-core {}", env!("CARGO_PKG_VERSION")), "source_sha256": hex(&digest.finalize())})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abstraction::HU_M1;
    use crate::mccfr::TrainingGame;

    #[test]
    fn the_layout_has_room_for_every_info_set() {
        let game = Game::compile(&HU_M1, &[], [169, 1000, 1000, 1000]);
        assert_eq!(game.size(), 43_937_574);
        assert_eq!([game.info_sets(0), game.info_sets(1)], [5_438_760, 11_671_436]);
        assert_eq!(game.depth_weights()[1], 11_671_436.0 / 17_110_196.0);
        // The last river slot of the deeper tree is the arrays' last slot.
        let tree = &game.trees[1];
        let last = (0..tree.len()).filter(|&v| tree.street[v] == 3).max_by_key(|&v| tree.offset[v]).unwrap();
        let slot = game.base()[1][3] + 999 * tree.width[3] + tree.offset[last] as usize + tree.children_of(last).len();
        assert_eq!(slot, game.size());
    }

    #[test]
    fn the_trainer_reads_the_training_document() {
        let game = Game::compile(&HU_M1, &[50], [169, 12, 12, 12]);
        let doc = game.training_document(json!({"sha256": {"x": "1"}})).unwrap();
        let read = TrainingGame::from_value(doc).unwrap();
        assert_eq!((read.size, read.buckets, read.depths.as_slice()), (game.size(), game.buckets, &[50][..]));
        let (tree, t) = (&read.trees[0], &game.trees[0]);
        assert_eq!(
            (tree.sha256.as_str(), tree.player.len(), tree.children.len()),
            (t.sha256().as_str(), t.len(), t.children.len())
        );
        assert_eq!(read.describe["trees"][0]["info_sets"], json!(game.info_sets(0)));
        let six = Game::compile(&crate::abstraction::SIX_MAX_S1, &[50], [169, 2, 2, 2]);
        let six = TrainingGame::from_value(six.training_document(json!({})).unwrap()).unwrap();
        assert!(six.seats == 6 && six.trees[0].multiway && six.trees[0].folds[0]);
    }
}
