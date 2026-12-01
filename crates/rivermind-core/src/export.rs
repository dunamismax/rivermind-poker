//! Serving bundles from checkpoints in Rust (P9.3c): `blueprint export`,
//! replacing `export_bundle` in `rivermind/bots/blueprint/bundle.py`.
//!
//! A bundle is the files `bundle::ServingBundle` and the Node server read:
//! `strategy.u8` (each info set's average strategy as multiples of 1/255),
//! `trees.json` (each depth class's tree, a list a node heads-up and columns
//! for a multiway graph, format 2), the card-table arrays a bucket lookup
//! needs, and `manifest.json`. Every file but the manifest is the same bytes
//! Python's export writes, so a champion re-exported here has the file hashes
//! `champions.json` pins:
//!
//! - `strategy.u8` rounds `255 × sum / total` to even, where each info set's
//!   total is what NumPy's `np.add.reduceat` computes: the first slot, plus
//!   the rest by NumPy's pairwise summation (`numpy_reduce_sum`).
//! - `trees.json` is `json.dumps(..., separators=(",", ":"))` of Python's
//!   documents: keys in Python's order and floats as Python's `repr`.
//! - The card-table arrays are the table set's `.npy` payloads as they are.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::abstraction::abstraction_named;
use crate::bundle::{BundleTables, Mapped, STREETS, ServingBundle, Strategy, layout_of, trees_from_json};
use crate::game::{Game, table_set};
use crate::parity::hex;
use crate::train::{created, file_hashes, read_manifest, software};

pub const FORMAT: i64 = 1;
/// A bundle whose trees are multiway graphs.
pub const GRAPH_FORMAT: i64 = 2;
pub const KIND: &str = "rivermind-serving-bundle";
/// A served probability is a multiple of 1/255.
pub const LEVELS: u8 = 255;
pub const STRATEGY: &str = "strategy.u8";
pub const TREES: &str = "trees.json";

/// Python's `tree_document` keys, in its order.
const TREE_KEYS: [&str; 16] = [
    "abstraction",
    "depth",
    "small_blind",
    "big_blind",
    "sha256",
    "width",
    "history",
    "player",
    "street",
    "offset",
    "tokens",
    "children",
    "terminal_kind",
    "terminal_value",
    "measure",
    "spr",
];

/// Python's `graph_document` keys, in its order.
const GRAPH_KEYS: [&str; 24] = [
    "abstraction",
    "depth",
    "small_blind",
    "big_blind",
    "sha256",
    "width",
    "seats",
    "merged",
    "player",
    "street",
    "offset",
    "contribution",
    "live",
    "token_sets",
    "tokens",
    "children",
    "measure_sets",
    "measure",
    "spr",
    "starts",
    "terminal_kind",
    "terminal_value",
    "terminal_pot",
    "terminal_live",
];

/// A card-table array: its bundle file, the bundle's dtype, its `.npy` in the
/// table set and that file's dtype, in the order Python's `ARRAYS` lists them.
fn arrays() -> Vec<(String, &'static str, String, &'static str)> {
    let mut out = vec![("preflop.u16".to_string(), "<u2", "preflop.npy".to_string(), "<u2")];
    for s in STREETS {
        out.push((format!("{s}_board_class.i32"), "<i4", format!("{s}_board_class.npy"), "<i4"));
    }
    for s in STREETS {
        out.push((format!("{s}_board_perm.u8"), "u1", format!("{s}_board_perm.npy"), "|u1"));
    }
    for s in STREETS {
        out.push((format!("{s}.u16"), "<u2", format!("{s}.npy"), "<u2"));
    }
    out
}

/// NumPy's pairwise summation of doubles (`pairwise_sum` in its loops), as
/// `np.add.reduce` and `reduceat` add a contiguous run.
pub fn numpy_pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        let mut res = 0.0;
        for &x in a {
            res += x;
        }
        res
    } else if n <= 128 {
        let mut r = [a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]];
        let mut i = 8;
        while i < n - n % 8 {
            for j in 0..8 {
                r[j] += a[i + j];
            }
            i += 8;
        }
        let mut res = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            res += a[i];
            i += 1;
        }
        res
    } else {
        let mut n2 = n / 2;
        n2 -= n2 % 8;
        numpy_pairwise_sum(&a[..n2]) + numpy_pairwise_sum(&a[n2..])
    }
}

/// What `np.add.reduceat` gives for one segment: its first value, then the
/// rest added to it by one reduce of the inner loop.
pub fn numpy_reduce_sum(a: &[f64]) -> f64 {
    match a {
        [] => 0.0,
        [first] => *first,
        [first, rest @ ..] => first + numpy_pairwise_sum(rest),
    }
}

/// Average-strategy sums as served bytes, one info set at a time (`bundle.quantize`).
// The street indexes the widths, bases and bucket counts alike.
#[allow(clippy::needless_range_loop)]
pub fn quantize(game: &Game, sums: &[f64]) -> Vec<u8> {
    let size = game.size();
    assert_eq!(sums.len(), size, "the sums are laid out as the game");
    let mut out = vec![0u8; size];
    let base = game.base();
    for (d, tree) in game.trees.iter().enumerate() {
        for s in 0..4 {
            let width = tree.width[s];
            if width == 0 {
                continue;
            }
            let mut nodes: Vec<(usize, usize)> = (0..tree.len())
                .filter(|&v| tree.street[v] as usize == s)
                .map(|v| (tree.offset[v] as usize, tree.children_of(v).len()))
                .collect();
            nodes.sort_by_key(|&(offset, _)| offset);
            for b in 0..game.buckets[s] {
                let row = base[d][s] + b * width;
                for &(offset, n) in &nodes {
                    let seg = &sums[row + offset..row + offset + n];
                    let total = numpy_reduce_sum(seg);
                    if total > 0.0 {
                        for (q, &x) in out[row + offset..row + offset + n].iter_mut().zip(seg) {
                            *q = (f64::from(LEVELS) * x / total).round_ties_even() as u8;
                        }
                    }
                }
            }
        }
    }
    out
}

/// A float as Python's `repr` writes it: shortest round trip, positional
/// from 1e-4 up to 1e16 and with a two-digit signed exponent outside.
pub fn python_float(x: f64) -> String {
    assert!(x.is_finite(), "JSON has no {x}");
    let a = x.abs();
    if a == 0.0 || (1e-4..1e16).contains(&a) {
        let s = format!("{x}");
        if s.contains('.') { s } else { s + ".0" }
    } else {
        let s = format!("{x:e}");
        let (mantissa, exponent) = s.split_once('e').unwrap_or((&s, "0"));
        let e: i32 = exponent.parse().unwrap_or(0);
        format!("{mantissa}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
    }
}

/// `value` as Python's `json.dumps(value, separators=(",", ":"))` writes the
/// same document, objects keyed in the order `keys` gives (strings are ASCII).
fn python_json(out: &mut String, value: &Value, keys: &dyn Fn(&Map<String, Value>) -> Vec<String>) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                write!(out, "{i}").unwrap();
            } else if let Some(u) = n.as_u64() {
                write!(out, "{u}").unwrap();
            } else {
                out.push_str(&python_float(n.as_f64().unwrap_or(f64::NAN)));
            }
        }
        Value::String(s) => {
            assert!(s.bytes().all(|b| (b' '..=b'~').contains(&b) && b != b'"' && b != b'\\'), "{s:?}");
            write!(out, "\"{s}\"").unwrap();
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                python_json(out, item, keys);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, key) in keys(map).iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write!(out, "\"{key}\":").unwrap();
                python_json(out, &map[key], keys);
            }
            out.push('}');
        }
    }
}

/// `trees.json`: each tree's document (`tree::Tree::document`) in Python's bytes.
pub fn trees_json(game: &Game) -> String {
    let documents: Vec<Value> = game.trees.iter().map(|t| t.document()).collect();
    let keys = |map: &Map<String, Value>| -> Vec<String> {
        let order: &[&str] = if map.contains_key("merged") { &GRAPH_KEYS } else { &TREE_KEYS };
        assert_eq!(map.len(), order.len(), "a tree document has Python's fields");
        order.iter().map(|k| k.to_string()).collect()
    };
    let mut out = String::with_capacity(1 << 20);
    python_json(&mut out, &Value::Array(documents), &keys);
    out
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// One SHA-256 naming a table set: over its files' SHA-256s as sorted compact JSON (`table_set_digest`).
pub fn table_set_digest(sha256: &Map<String, Value>) -> String {
    // serde_json's map keeps keys sorted, and its compact form is Python's with these separators.
    hex(&Sha256::digest(serde_json::to_string(&Value::Object(sha256.clone())).unwrap_or_default().as_bytes()))
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut f = fs::File::open(path).map_err(|e| io(path, e))?;
    std::io::copy(&mut f, &mut h).map_err(|e| io(path, e))?;
    Ok(hex(&h.finalize()))
}

/// Where a recorded path is: as given, or from the repository's root.
fn locate(path: &str) -> PathBuf {
    let given = PathBuf::from(path);
    if given.exists() || given.is_absolute() {
        return given;
    }
    let from_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    if from_root.exists() { from_root } else { given }
}

/// The game a checkpoint was trained on, compiled from its own record of its
/// abstraction and depths with `buckets`, and checked against its trees'
/// hashes, bucket counts and size.
fn checkpoint_game(manifest: &Value, buckets: [usize; 4]) -> Result<Game, String> {
    let settings = &manifest["settings"];
    let name = settings["abstraction"].as_str().unwrap_or("hu-m1");
    let abstraction =
        abstraction_named(name).ok_or(format!("the checkpoint's abstraction {name:?} is not compiled here"))?;
    let depths: Vec<i64> = settings["depths"]
        .as_array()
        .map(|d| d.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_else(|| abstraction.depths.to_vec());
    let game = Game::compile(abstraction, &depths, buckets);
    let ours: Vec<Value> = game.trees.iter().map(|t| json!(t.sha256())).collect();
    let theirs: Vec<Value> = manifest["game"]["trees"]
        .as_array()
        .map(|t| t.iter().map(|t| t["sha256"].clone()).collect())
        .unwrap_or_default();
    if ours != theirs {
        return Err("the checkpoint was trained on different betting trees".into());
    }
    if manifest["game"]["buckets"] != json!(buckets) || manifest["game"]["size"] != json!(game.size()) {
        return Err("the card tables' bucket counts differ from the checkpoint's".into());
    }
    Ok(game)
}

/// The card table set a checkpoint was trained with: `tables` if given, else
/// the one it records, and its bucket counts. Its manifest's SHA-256s must be
/// the checkpoint's (`CardTables.sha256`); with `rehash`, every file's too.
fn checkpoint_tables(manifest: &Value, tables: Option<&Path>, rehash: bool) -> Result<(PathBuf, [usize; 4]), String> {
    let cards = &manifest["cards"];
    let recorded = cards["sha256"].as_object().ok_or("the checkpoint records no card tables")?;
    let tables = match tables {
        Some(t) => t.to_path_buf(),
        None => locate(cards["path"].as_str().ok_or("the checkpoint records no card table path")?),
    };
    let (buckets, found) = table_set(&tables)?;
    if found["sha256"].as_object() != Some(recorded) {
        return Err("these card tables are not the ones the checkpoint was trained with".into());
    }
    if rehash {
        for (file, sha) in recorded {
            if Some(file_sha256(&tables.join(file))?.as_str()) != sha.as_str() {
                return Err(format!("{} differs from its SHA-256", tables.join(file).display()));
            }
        }
    }
    Ok((tables, buckets))
}

/// A checkpoint opened as a model the policies play (`blueprint:` in
/// `blueprint evaluate`, P9.3c): its average-strategy sums in place of
/// `strategy.u8`, normalized at each decision as Python's `BlueprintPolicy`
/// did, and the card tables it was trained with (`tables`, or the ones it
/// records, checked by their manifest's hashes, as `CardTables` checked them).
/// The trees are compiled here and read back through `trees.json`'s document,
/// the same trees a bundle exported from the checkpoint carries.
pub fn open_checkpoint(checkpoint: &Path, tables: Option<&Path>) -> Result<ServingBundle, String> {
    let manifest = read_manifest(checkpoint, false)?;
    let (tables, buckets) = checkpoint_tables(&manifest, tables, false)?;
    let game = checkpoint_game(&manifest, buckets)?;
    let strategy = Strategy::average(&checkpoint.join("strategy.npy"), game.size()).map_err(|e| e.0)?;
    let trees = trees_from_json(trees_json(&game).as_bytes()).map_err(|e| e.0)?;
    let (base, size) = layout_of(&trees, buckets);
    if size != game.size() {
        return Err("the compiled trees do not hold the checkpoint's layout".into());
    }
    let format = if game.trees[0].multiway { GRAPH_FORMAT } else { FORMAT };
    let tables = BundleTables::open_table_set(&tables).map_err(|e| e.0)?;
    let mut manifest = manifest;
    manifest["abstraction"] = json!(game.abstraction);
    Ok(ServingBundle { path: checkpoint.to_path_buf(), manifest, format, trees, buckets, base, size, strategy, tables })
}

/// Export `checkpoint` and the card tables it was trained with as a serving
/// bundle in `out` (`export_bundle`), written through `out.partial`. The
/// tables are the checkpoint's own unless `tables` names a copy; either way
/// every table file is checked against the checkpoint's SHA-256s.
pub fn export_bundle(checkpoint: &Path, out: &Path, tables: Option<&Path>) -> Result<Value, String> {
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    let manifest = read_manifest(checkpoint, true)?;
    let cards = &manifest["cards"];
    let recorded = cards["sha256"].as_object().ok_or("the checkpoint records no card tables")?.clone();
    let (tables, buckets) = checkpoint_tables(&manifest, tables, true)?;
    let game = checkpoint_game(&manifest, buckets)?;
    let (mapped, descr, shape) = Mapped::open_npy(&checkpoint.join("strategy.npy")).map_err(|e| e.0)?;
    let bytes = mapped.bytes();
    if descr != "<f8" || shape != [game.size()] || bytes.len() < 8 * game.size() || bytes.as_ptr().align_offset(8) != 0
    {
        return Err("strategy.npy is not the game's float64 sums".into());
    }
    const { assert!(cfg!(target_endian = "little"), "the sums are little-endian") };
    // Safety: the bytes are mapped for the life of `mapped`, aligned to 8
    // (checked above) and hold `size` little-endian float64 values.
    let sums: &[f64] = unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<f64>(), game.size()) };

    let partial =
        out.with_file_name(format!("{}.partial", out.file_name().and_then(|n| n.to_str()).unwrap_or("bundle")));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|e| io(&partial, e))?;
    }
    fs::create_dir_all(&partial).map_err(|e| io(&partial, e))?;
    let written = (|| -> Result<Value, String> {
        fs::write(partial.join(STRATEGY), quantize(&game, sums)).map_err(|e| io(&partial, e))?;
        fs::write(partial.join(TREES), trees_json(&game)).map_err(|e| io(&partial, e))?;
        let mut shapes = Map::new();
        for (file, dtype, source, source_dtype) in arrays() {
            let (data, descr, shape) = Mapped::open_npy(&tables.join(&source)).map_err(|e| e.0)?;
            let width = match dtype {
                "u1" => 1,
                "<u2" => 2,
                _ => 4,
            };
            let len = shape.iter().product::<usize>() * width;
            if descr != source_dtype || data.bytes().len() < len {
                return Err(format!("{source} is not {source_dtype}"));
            }
            fs::write(partial.join(&file), &data.bytes()[..len]).map_err(|e| io(&partial, e))?;
            shapes.insert(file, json!({"dtype": dtype, "shape": shape}));
        }
        let checkpoint_manifest = file_sha256(&checkpoint.join("manifest.json"))?;
        let table_manifest: Value =
            serde_json::from_str(&fs::read_to_string(tables.join("manifest.json")).map_err(|e| io(&tables, e))?)
                .map_err(|e| e.to_string())?;
        let mut software = software();
        software["implementation"] = json!("rust");
        software["crate"] = json!(env!("CARGO_PKG_NAME"));
        software["version"] = json!(env!("CARGO_PKG_VERSION"));
        let manifest = json!({
            "format": if game.trees[0].multiway { GRAPH_FORMAT } else { FORMAT },
            "kind": KIND,
            "abstraction": game.abstraction,
            "checkpoint": {
                "path": checkpoint.display().to_string(),
                "iteration": manifest["iteration"],
                "batch": manifest["batch"],
                "manifest_sha256": checkpoint_manifest,
                "strategy_sha256": manifest["files"]["strategy.npy"]["sha256"],
                "settings": manifest["settings"],
                "engine": manifest["engine"],
            },
            "cards": {
                "path": cards["path"].as_str().map_or_else(|| tables.display().to_string(), str::to_string),
                "seed": cards["seed"],
                "table_set": table_set_digest(&recorded),
                "sha256": recorded,
                "settings": table_manifest["settings"],
                "classes": table_manifest["classes"],
            },
            "game": game.describe(),
            "strategy": {"file": STRATEGY, "levels": LEVELS},
            "arrays": shapes,
            "software": software,
            "created": created(),
            "files": file_hashes(&partial)?,
        });
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
        let path = partial.join("manifest.json");
        let mut f = fs::File::create(&path).map_err(|e| io(&path, e))?;
        f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| io(&path, e))?;
        Ok(manifest)
    })();
    match written {
        Ok(manifest) => {
            fs::rename(&partial, out).map_err(|e| io(out, e))?;
            Ok(manifest)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            Err(e)
        }
    }
}

/// What a checkpoint's bundle serves (`strategy.u8`'s bytes), without its
/// card tables: the game compiled from the checkpoint's own record of its
/// abstraction, depths and bucket counts, checked against its trees' hashes,
/// and its strategy sums rounded (`quantize`). The registry checks a bundle
/// against it (`registry::describe_bundle`).
pub fn served_strategy(checkpoint: &Path) -> Result<Vec<u8>, String> {
    let manifest = read_manifest(checkpoint, false)?;
    let recorded: Vec<usize> = manifest["game"]["buckets"]
        .as_array()
        .map(|b| b.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect())
        .unwrap_or_default();
    let buckets: [usize; 4] =
        recorded.try_into().map_err(|_| "the checkpoint records no bucket counts for its four streets")?;
    let game = checkpoint_game(&manifest, buckets)?;
    let (mapped, descr, shape) = Mapped::open_npy(&checkpoint.join("strategy.npy")).map_err(|e| e.0)?;
    if descr != "<f8" || shape != [game.size()] || mapped.bytes().len() < 8 * game.size() {
        return Err("strategy.npy is not the game's float64 sums".into());
    }
    let sums: Vec<f64> =
        mapped.bytes()[..8 * game.size()].as_chunks::<8>().0.iter().map(|&b| f64::from_le_bytes(b)).collect();
    Ok(quantize(&game, &sums))
}

/// A nine-seat checkpoint's early table as served (`early.u8`'s bytes).
pub fn served_nine(checkpoint: &Path) -> Result<Vec<u8>, String> {
    let (mapped, descr, shape) = Mapped::open_npy(&checkpoint.join("strategy.npy")).map_err(|e| e.0)?;
    let len: usize = NINE_SHAPE.iter().product();
    if descr != "<f8" || shape != NINE_SHAPE || mapped.bytes().len() < 8 * len {
        return Err(format!("strategy.npy is not a {NINE_SHAPE:?} float64 table"));
    }
    let sums: Vec<f64> = mapped.bytes()[..8 * len].as_chunks::<8>().0.iter().map(|&b| f64::from_le_bytes(b)).collect();
    Ok(nine_quantize(&sums))
}

/// A nine-seat checkpoint's kind (`nine.CHECKPOINT_KIND`) and its bundle's.
pub const NINE_CHECKPOINT_KIND: &str = "rivermind-nine-checkpoint";
pub const NINE_BUNDLE_KIND: &str = "rivermind-nine-bundle";
/// The early table's shape: rows (depth class, players, early position and the earlier early seats' actions), hand classes and actions.
pub const NINE_SHAPE: [usize; 3] = [54, 169, 4];

/// A nine-seat early table's sums as served bytes (`nine.quantize`): each
/// row and class over its four actions. The total is a running sum; NumPy's
/// `sum(axis=2)` may add the four in another order, which moves about 1,700
/// totals of each promoted nine-seat table in the last bit but no byte.
pub fn nine_quantize(sums: &[f64]) -> Vec<u8> {
    sums.as_chunks::<{ NINE_SHAPE[2] }>()
        .0
        .iter()
        .flat_map(|w| {
            let total = w.iter().fold(0.0, |a, &x| a + x);
            w.iter().map(
                move |&x| {
                    if total > 0.0 { (f64::from(LEVELS) * x / total).round_ties_even() as u8 } else { 0 }
                },
            )
        })
        .collect()
}

/// Export a nine-seat checkpoint's early table as its serving bundle (`nine.export`): `early.u8` and a manifest.
pub fn export_nine(checkpoint: &Path, out: &Path) -> Result<Value, String> {
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    let text = fs::read_to_string(checkpoint.join("manifest.json")).map_err(|e| io(checkpoint, e))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if manifest["kind"] != NINE_CHECKPOINT_KIND {
        return Err(format!("{} is not a nine-seat checkpoint", checkpoint.display()));
    }
    for (file, entry) in manifest["files"].as_object().ok_or("the manifest lists no files")? {
        if Some(file_sha256(&checkpoint.join(file))?.as_str()) != entry["sha256"].as_str() {
            return Err(format!("{} does not match its manifest", checkpoint.join(file).display()));
        }
    }
    let (mapped, descr, shape) = Mapped::open_npy(&checkpoint.join("strategy.npy")).map_err(|e| e.0)?;
    let len: usize = NINE_SHAPE.iter().product();
    if descr != "<f8" || shape != NINE_SHAPE || mapped.bytes().len() < 8 * len {
        return Err(format!("strategy.npy is not a {NINE_SHAPE:?} float64 table"));
    }
    let sums: Vec<f64> = mapped.bytes()[..8 * len].as_chunks::<8>().0.iter().map(|&b| f64::from_le_bytes(b)).collect();
    fs::create_dir_all(out).map_err(|e| io(out, e))?;
    let early = out.join("early.u8");
    fs::write(&early, nine_quantize(&sums)).map_err(|e| io(&early, e))?;
    let bundle = json!({
        "format": 1,
        "kind": NINE_BUNDLE_KIND,
        "abstraction": manifest["abstraction"],
        "seats": manifest["seats"],
        "builds_on": manifest["builds_on"],
        "rows": manifest["rows"],
        "actions": manifest["actions"],
        "strategy": {"levels": LEVELS, "shape": NINE_SHAPE},
        "checkpoint": {
            "iteration": manifest["iteration"],
            "manifest_sha256": file_sha256(&checkpoint.join("manifest.json"))?,
            "strategy_sha256": manifest["files"]["strategy.npy"]["sha256"],
        },
        "files": file_hashes(out)?,
        "software": {"git_commit": software()["commit"], "implementation": "rust"},
    });
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())? + "\n";
    fs::write(out.join("manifest.json"), text).map_err(|e| io(out, e))?;
    Ok(bundle)
}

/// Export a checkpoint of either kind: a blueprint's (`export_bundle`) or a nine-seat early table's (`export_nine`).
pub fn export_any(checkpoint: &Path, out: &Path, tables: Option<&Path>) -> Result<Value, String> {
    let text = fs::read_to_string(checkpoint.join("manifest.json")).map_err(|e| io(checkpoint, e))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if manifest["kind"] == NINE_CHECKPOINT_KIND {
        if tables.is_some() {
            return Err("a nine-seat checkpoint has no card tables of its own".into());
        }
        return export_nine(checkpoint, out);
    }
    export_bundle(checkpoint, out, tables)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_are_written_as_python_writes_them() {
        for (x, python) in [
            (0.0, "0.0"),
            (1.0, "1.0"),
            (0.75, "0.75"),
            (-2.5, "-2.5"),
            (1.0 / 3.0, "0.3333333333333333"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1.5e-7, "1.5e-07"),
            (1e16, "1e+16"),
            (123456789012345.6, "123456789012345.6"),
            (2.5e100, "2.5e+100"),
        ] {
            assert_eq!(python_float(x), python, "{x}");
        }
    }

    #[test]
    fn sums_follow_numpys_pairwise_order() {
        // Below eight values a running sum from zero; from eight, eight running
        // sums joined in pairs; past 128, halves at a multiple of eight.
        let a: Vec<f64> = (0..300).map(|i| 1.0 / (i as f64 + 1.0) * if i % 3 == 0 { 1e8 } else { 1.0 }).collect();
        assert_eq!(numpy_pairwise_sum(&a[..5]), (((0.0 + a[0]) + a[1]) + a[2] + a[3]) + a[4]);
        let r: Vec<f64> = (0..8).map(|j| a[j] + a[8 + j]).collect();
        let eighteen = (((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7])) + a[16]) + a[17];
        assert_eq!(numpy_pairwise_sum(&a[..18]), eighteen);
        assert_eq!(numpy_pairwise_sum(&a), numpy_pairwise_sum(&a[..144]) + numpy_pairwise_sum(&a[144..]));
        assert_eq!(numpy_reduce_sum(&a[..3]), a[0] + (0.0 + a[1] + a[2]));
    }

    #[test]
    fn an_early_table_rounds_each_row_and_class() {
        let q = nine_quantize(&[1.0, 2.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5]);
        assert_eq!(q, [64, 128, 0, 64, 0, 0, 0, 0, 64, 64, 64, 64]); // 63.75 and 127.5 round to even
    }

    #[test]
    fn quantizing_rounds_each_info_set_to_255ths() {
        let game = Game::compile(&crate::abstraction::HU_M1, &[50], [2, 1, 1, 1]);
        let mut sums = vec![0.0; game.size()];
        let tree = &game.trees[0];
        let n = tree.children_of(0).len();
        // Bucket 1's root: weights 1, 2, 3, ... ; bucket 0's root stays untrained.
        let row = game.base()[0][0] + tree.width[0] + tree.offset[0] as usize;
        for i in 0..n {
            sums[row + i] = (i + 1) as f64;
        }
        let q = quantize(&game, &sums);
        let total = (n * (n + 1) / 2) as f64;
        for i in 0..n {
            assert_eq!(q[row + i], (255.0 * (i + 1) as f64 / total).round_ties_even() as u8);
        }
        assert!(q[..tree.width[0]].iter().all(|&b| b == 0));
    }
}
