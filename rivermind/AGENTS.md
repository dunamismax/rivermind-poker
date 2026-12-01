# Working in `rivermind/` (engine, bots, training and artifacts)

Scoped invariants split out of [AGENTS.md](../AGENTS.md) (D-28). Read this before editing `rivermind/`, `test/engine/` or Phase 9 Rust crates (`crates/`). All root rules in [AGENTS.md](../AGENTS.md) still apply.

### One engine, two languages

- The Python engine is the reference. A rule change lands in both engines in the same commit, with a hand-worked fixture, and the differential fuzz must pass.
- The TypeScript engine in `web/src/lib/server/engine` must stay byte-identical to the Python one: `dumps` writes what Python’s `json.dumps(..., separators=(",", ":"), sort_keys=True)` writes.
- Keep the engine and bot files free of `$lib` imports and non-erasable TypeScript (enums, parameter properties), and import with relative `.ts` paths, so Node runs the parity and benchmark scripts directly.

### The Rust core (`crates/`, P9.3)

- `crates/rivermind-core` is a third port of the engine. A rule change lands in Python, TypeScript and Rust in the same commit; `cargo test` runs the rule hands of `rules.json` and `target/release/engine-parity` must agree with Python on the differential fuzz.
- `history::dumps` relies on `serde_json` keeping object keys sorted (its default map, no `preserve_order` feature) and on every string the engine writes being ASCII. Never turn that feature on.
- The bundle reader maps files read-only and reads multi-byte values as little-endian, whatever the machine. It does not recompile trees: `trees.json` is trusted only after its SHA-256 matches the manifest, so open a bundle with `verify` wherever it is served. Keep `rivermind.bots.differential buckets` and `lookups` and `bundle.rs`'s `bucket_report` and `lookup_report` drawing the same samples in the same order.
- `policy.rs` and `abstraction.rs` port the heads-up `BlueprintPolicy` and `abstraction.py` (P5.8). A change to the heads-up policy, the size tables or `abstract_actions` lands in Python, TypeScript and Rust in the same commit, with `pnpm bots:parity` and `target/release/policy-parity` on a real heads-up bundle. Keep every draw from `PythonRandom` in Python's order, and keep `serde_json`'s `float_roundtrip` feature on: the mapping compares sizes and stack-to-pot ratios read from `trees.json` exactly.
- The crates are offline tooling and are not distributed, so their dependencies need no notice in `licenses/` until something ships them (a native addon on the site, say).

### Bots in two languages

- The bots in `web/src/lib/server/bots` must play exactly as `rivermind/bots` does, seed for seed. Both draw from CPython’s `random.Random` (ported as `PythonRandom`), so keep every random draw in the same order in both languages, and land a bot change in both in the same commit.
- The multiway policy (`multiway.ts`, `MultiwayBlueprintPolicy` in `policy.py`) is a separate class in both languages, so the heads-up policy the champion plays through stays as it is. A change to either multiway class lands in both, and `pnpm bots:parity` checks them on a synthetic six-seat bundle; `-- --multiway-decisions 20000` is the long run.
- The nine-seat policy (`nine.ts`, `NineSeatPolicy` in `nine.py`, P5.6 option 1) extends the six-seat one in both languages, and a change to either lands in both. `pnpm bots:parity` checks it on a synthetic nine-seat model (`synthetic-nine`); `-- --multiway-bundle <six-seat bundle> --nine-model <its nine-seat bundle> --nine-decisions 20000` is the long run.
- A format 2 bundle's `trees.json` is columns, read into typed arrays (`graphFromDocument`). Never give a graph an array a node: the 100 big blind graph has 654,597 of them.
- A bundle file is read into its own `ArrayBuffer`. `readFileSync` may return a pooled buffer whose offset breaks typed-array views.

### Training and artifacts

- **Nine-seat early tables** (`blueprint nine-train`) learn by plain regret matching from a folding start, on sampled play-outs. A uniform start and regret matching plus both made a wrong table, one that shoved trash under the gun: [docs/bots.md](../docs/bots.md#nine-seats-as-built-option-1-9max-o1) has the measurement. Keep both, and check a changed trainer by the share of hands each early seat enters, against the six-seat champion's first seat (86.5% folds).
- **Card tables** are byte-for-byte reproducible for their seed whatever the worker count. Keep it that way: scikit-learn’s k-means gave slightly different centres between runs, so the build uses its own. After changing the pipeline, compare two builds’ manifests. Tests build a small set with the hidden `--limit` option.
- **Blueprint runs** are byte-for-byte a function of their settings, trees and card tables, whatever the worker count or where they were stopped and resumed. After changing the trainer, compare the `regrets.npy` and `strategy.npy` hashes of two runs with different worker counts.
- **Two walks, one answer.** `mccfr.py` has the heads-up walk and the multiway one (P5.6), which trains any number of seats and merged graphs. On two seats and an unmerged tree the multiway walk must make the heads-up walk's draws and updates exactly; `test_blueprint_multiway.py` checks it. Change either only with the other, and never in a way that moves a `hu-m1` result: the champion's checkpoint is a function of that walk.
- **Tree hashes are pinned.** `test_blueprint.py` and `test_blueprint_multiway.py` hold the node counts of the `hu-m1` trees and the SHA-256s of the `6max-s1` graphs. A change to the engine, the size tables or the merge key that moves one makes every checkpoint trained on it unreadable, so it is a new abstraction name, not an edit.
- **A merged graph's key** (`_merge_key` in `tree.py`) must hold everything that decides a node's actions and the chips at every terminal under it. Leaving something out does not fail: it silently joins states that play differently. `test_merging_keeps_every_line_of_the_betting` walks the unmerged tree against the graph; extend its small abstraction when the key or the size rules change.
- **Compiled multiway trees are cached** in `artifacts/trees/`, in files named by a hash of the abstraction, `tree.py`, `abstraction.py` and the engine's source. `RIVERMIND_TREE_CACHE` names another directory, and set empty turns the cache off. The files are pickles this code wrote; never put one there from elsewhere.
- Every chunk of a batch starts from the same regrets, so the number of batches limits how far the strategy can move. On Kuhn poker ([the test helpers](../test/engine/blueprint_helpers.py)), 25 batches of 64,000 iterations left an exploitability of 0.078, while 750 batches of 400 (300,000 iterations) reached 0.011. Tests train Kuhn poker in small batches; the CLI test uses the real card tables and is skipped without them.
- **Training workers are separate processes**, and macOS starts them with spawn, so pytest monkeypatches do not reach them. Keep a real-worker CLI run for the end-to-end check.
- **Champions.** `docs/models.json` is the registry and `blueprint promote` is the only thing that writes it or the generated part of `docs/models.md`; pytest fails when the page, the registry or a recorded report disagree. Never edit a recorded report: the registry holds its SHA-256. A run prunes its old checkpoints (`--keep`), so a promoted checkpoint lives on in `artifacts/models/<name>/`, and reports name an incumbent by that path. Commit code before evaluating, so a report records a clean commit.
- **Artifacts** (card tables, checkpoints, bundles, local runs) go under the ignored `artifacts/` directory and never into Git. Keep checkpoints paired with the tables that define their buckets.
- **Saved state.** When changing a saved format, check its writer and every consumer (resume, evaluation, export, the site's loader). Exercise existing-format data and document any migration or regeneration it needs. Load only trusted pickle and joblib artifacts.
