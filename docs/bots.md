# RiverMind bot design

This is the design for RiverMind’s trained no-limit bots (P5.1). It fixes the game the first champion plays, its action and card abstractions, how real bets map onto them, the info-set key, and memory and time estimates for training it on this Mac (Q-5). Later steps build it: card tables at P5.2, training at P5.3, evaluation at P5.4, promotion at P5.5 and serving at P5.7a. They change this page when a measurement shows a choice was wrong, and say so in the handoff log. The six-seat format, `6max-s1`, is [below](#6-max-and-9-max) (P5.6).

The engine (Python's `rivermind/engine` when this was written, the Rust core's since P9.3c) is the only source of rules. Every abstract betting tree is built by playing actions through `start_hand`, `legal_actions` and `apply`, so minimum raises, incomplete all-ins and [rule 7.8](rules.md#7-legal-actions-and-amounts) come out exactly as at a live table.

## The first format: `hu-m1`

The first champion plays **heads-up no-limit hold’em without an ante**. Its abstraction is named `hu-m1` (heads-up, medium action abstraction, version 1). Its sizes are fractions of the pot or multiples of the bet faced, so it plays any stakes; stacks are measured in big blinds.

**Stack depth.** Site buy-ins run from 40 to 100 big blinds (`TableConfig`), and practice tables give 100. The tree is built for two **depth classes**, 50 and 100 big blinds, and trained on both (each iteration picks one at random, weighted by the number of info sets in each). At the start of each hand the bot takes the effective stack, the smaller of the two stacks, and uses the 50 class below 71 big blinds (about the geometric midpoint) and the 100 class from 71 up. Deeper stacks play the 100 tree: its all-in is then a larger overbet than it was in training. P5.4 reports results at 40, 100 and 150 big blinds, so this cost is measured, not assumed. A 200 class (or a 25 class) can be added later as a new abstraction version.

Heads-up, the button posts the small blind and acts first before the flop and last after it ([rule 4.2](rules.md#4-heads-up)), so the actor at every node follows from the history alone.

## Action abstraction

At each decision the bot chooses among: fold (only when facing a bet), check or call, a few bet or raise sizes, and all-in (whenever a raise is legal). The sizes depend on the street and on how many bets and raises the street has already seen (its **level**: 0 for the first bet, or the first raise before the flop, where the blinds do not count).

| Street | Level 0 | Level 1 | Level 2 | Level 3 and up |
| --- | --- | --- | --- | --- |
| Pre-flop (multiples of the bet faced) | 2.5×, 4× | 3×, 4.5× | 2.25× | all-in only |
| Flop (fractions of the called pot) | ⅓, ¾, 1¼ | ¾ | ¾ | all-in only |
| Turn | ½, 1, 1½ | 1 | all-in only | all-in only |
| River | ½, 1, 1½ | 1 | all-in only | all-in only |

- **Pre-flop sizes** are “raise to” totals as a multiple of the current bet. An open from the small blind to 2.5× is 250 at 50/100; a 3× three-bet of that is to 750.
- **Post-flop sizes** are fractions of the **called pot**, the pot after the actor calls: a bet or raise of fraction *f* is to `current bet + f × (pot + amount owed)`. A pot-sized bet into 1,000 is 1,000; a pot-sized raise of a 300 bet into 1,000 is to 300 + 1 × 1,600 = 1,900.
- **Legality.** A size below the legal minimum raises to the minimum. A size at or above the actor’s whole stack is dropped, because all-in already covers it. A size that would leave less than 20% of the pot (as it stands once the raise is called) behind is replaced by all-in. Sizes that end up equal are kept once.
- **Order.** A node’s actions are ordered fold, check or call, the sizes in ascending order, all-in. The order fixes action indexes in the info-set key and the stored tables.

**Why this size.** Three candidates were built on the engine at 100 big blinds and timed with a prototype trainer (see [Estimates](#estimates-for-heads-up-on-this-mac)):

| Candidate | Sizes | Decision nodes | Actions per street (pre-flop, flop, turn, river) | Prototype iterations/s, one core |
| --- | --- | --- | --- | --- |
| small | 2.5×, 3×, 2.25× pre-flop; ½ and pot, then pot | 3,772 | 45, 344, 1,904, 7,576 | 39,274 |
| **medium (`hu-m1`)** | as in the table above | **11,708** | **129, 1,332, 6,256, 22,576** | **21,107** |
| large | 3 open sizes, 4 to 5 bet sizes a street, 2 raise sizes | 52,084 | 393, 4,204, 23,408, 110,568 | 10,027 |

The small tree leaves too many real bets far from any abstract size. The large one costs more than twice as much per iteration and needs about five times the iterations to reach the same number of visits per info set. The first champion only has to beat RiverMind Easy and the calling station by a clear margin (P5.5), and medium has room to do that. Large is the next step once there is an incumbent to beat. At 50 big blinds the medium tree has 5,472 decision nodes (117, 812, 3,216 and 9,704 actions per street).

## Mapping real actions onto the tree

Opponents bet any amount; the bot only knows its abstract sizes. Off-tree amounts are mapped to an abstract action, and the bot’s own abstract choices are turned into chips.

**Measuring a size.** At any node, every bet or raise, real or abstract, is measured as *x* = (raise-to total − current bet) / called pot, as above. Pre-flop multiples are converted to this measure at the node, so one rule serves every street.

**Opponent bets and raises.** Let *A* < *B* be the two abstract sizes at the node that bracket the real *x*, all-in included at its own *x*. The bot maps the action to *A* with probability

> *p*(*A*) = (*B* − *x*)(1 + *A*) / ((*B* − *A*)(1 + *x*))

and to *B* otherwise. This is the pseudo-harmonic mapping of Ganzfried and Sandholm (2013), which is hard to exploit by betting just between two sizes. For example, on a flop pot of 500 an opponent bets 250 (*x* = ½) between ⅓ and ¾: *p*(⅓) = (¾ − ½)(1 + ⅓) / ((¾ − ⅓)(1 + ½)) = 0.533, so the bet maps to ⅓ pot 53.3% of the time and to ¾ pot otherwise. The draw uses the bot’s own generator: the table’s `secrets.SystemRandom` live (D-8), a seeded generator in evaluation.

- A bet or raise **smaller than the smallest abstract size** maps to that size. Mapping it to a check would leave the bot facing a bet at a node where it believes it can check. Tiny bets are therefore a known way to probe the blueprint. P5.4 adds a min-betting probe to the report, and real-time search (P5.8) is the real fix.
- A raise **larger than the largest non-all-in size**, or beyond the raise levels the tree has, maps between that size and all-in by the same rule, or straight to all-in if all-in is the only raise left.
- A **real all-in** maps to the abstract all-in, so the bot knows its opponent has nothing behind.
- **Folds, checks and calls** need no mapping. A call of an off-tree bet is the call of the mapped bet.

**The bot’s own sizes.** The chosen abstract size is computed from the **real** pot, current bet and stacks with the size rules above, rounded to whole chips and clamped to the legal minimum and maximum (`LegalActions.min_to` and `max_to`). All-in is `max_to`. If the real stacks drop that size (it would be all-in, or leave too little behind), the bot plays the real size whose *x* is closest.

**Re-entering the tree.** Mapping can leave the abstract history with no decision left while the real hand goes on, for example after a real raise mapped to an all-in that the bot called with chips behind. Then the bot restarts the current street at the abstract node with an empty history on that street whose ratio of stack to pot is closest to the real one (by the absolute difference of their logarithms) and continues from there. Its card bucket does not depend on the history, so nothing else changes. A real action that has no counterpart at the node it reaches also sends the bot back to the start of the street; if the street’s actions do not fit from there either, the bot checks or calls.

**How the bot keeps its place (P5.4).** [`BlueprintPolicy`](../crates/rivermind-core/src/policy.rs) (Python's until P9.3c, now the Rust core's and [`blueprint.ts`](../web/src/lib/server/bots/blueprint.ts) on the site) works from the `SeatView` alone: at each decision it replays the hand’s real actions onto the tree, street by street. It remembers every abstract token it has given a real action, its own choices and its mapping draws alike, so a later decision never draws a mapping again. A table that knows when a hand starts can call `new_hand()`; otherwise the bot tells a hand from an earlier one with the same cards by its actions. It counts its decisions by outcome (`trained`, `borrowed`, `untrained_node`, `lost`) and its mappings (`off_tree`, `below_smallest`, `reentries`, `resized`), and the evaluation reports them.

## Card abstraction

Each player’s cards are reduced to a **bucket** on each street. The bucket depends only on that player’s hole cards and the board, not on earlier buckets: the abstraction has imperfect recall, as Pluribus’s did, which spends the memory on the current street’s cards.

**Pre-flop: 169 lossless classes.** The two hole cards’ ranks are *r*₁ ≥ *r*₂, numbered 0 (deuce) to 12 (ace). The class is `13 × r₁ + r₂` when suited, `13 × r₂ + r₁` when offsuit, and `14 × r` for a pair of rank *r*: the familiar 13 × 13 grid, with pairs on the diagonal and suited and offsuit hands on either side of it. Every one of the 1,326 starting hands falls in exactly one of the 169 classes, and hands in a class are strategically identical before the flop.

**After the flop: clusters of equity distributions.** All three streets cluster on the same quantity: the hand’s **river equity**, its chance of beating one uniformly random opponent hand on the completed board, with ties counting half and the opponent never holding a card already seen.

- **River:** the equity itself, clustered in one dimension into 1,000 buckets.
- **Turn:** a histogram, over the 46 possible river cards, of the river equity, in 50 equal bins from 0 to 1. Turn hands with the same average equity but different spreads, such as a made pair and a flush draw, land apart.
- **Flop:** the same histogram over all 1,081 turn-and-river runouts.
- Turn and flop histograms are clustered by k-means into 1,000 buckets each, on the histograms’ cumulative sums with the Euclidean distance. For one-dimensional histograms the earth mover’s distance is the L1 distance between cumulative sums, so this is a fast, close stand-in for it (Johanson et al., 2013, “distribution-aware” abstraction).
- **Potential-aware** flop clustering, on histograms over turn buckets instead of equity, is usually somewhat stronger and costs an optimal-transport distance in k-means. It is a candidate for a later abstraction version, to keep if P5.4 shows a gain.

**Suit isomorphism.** Hands that differ only by renaming suits are the same hand, so tables are computed and stored once per class. Here the board is a set: the order in which board cards arrived does not matter, which suits an abstraction with imperfect recall. The class counts below were computed by Burnside’s lemma for this page; the pre-flop 169 checks the method.

| Street | Hands (hole + board) | Classes | Boards | Board classes |
| --- | --- | --- | --- | --- |
| Pre-flop | 1,326 | 169 | — | — |
| Flop | 25,989,600 | 1,286,792 | 22,100 | 1,755 |
| Turn | 305,377,800 | 13,960,050 | 270,725 | 16,432 |
| River | 2,809,475,760 | 123,156,254 | 2,598,960 | 134,459 |

Clustering weights each class by the number of raw hands it stands for, so a class with all-distinct suits counts more than a monotone one.

**Reproducibility (P5.2).** Equities are computed exactly by enumeration, with no simulation. River equity ranks all 1,081 hole pairs on a board once, then removes the opponents that share a card by inclusion and exclusion. The turn and flop histograms read those river rows through the board index instead of evaluating again. K-means is RiverMind’s own weighted k-means++ and Lloyd’s iteration, seeded per street. Its centre updates add in a fixed order: scikit-learn’s parallel version gave slightly different centres from run to run. Since P9.3c the build is Rust’s ([below](#card-tables-in-rust-p93c-2026-12-01)), with the same files. The river clusters the 1,981 possible equities with their weights. The flop and turn are fitted on 500,000 hands sampled without replacement (weighted by the raw hands each stands for), and then every hand goes to its nearest centre. Buckets are renumbered so that bucket 0 has the lowest mean equity. A table set is therefore a pure function of its settings and software, whatever the number of threads. Its manifest records the settings, seed, software versions, Git commit, build times and the SHA-256 of every file.

**Storage and lookup.** For each street, an index array maps every board (by its combinatorial rank among 3-, 4- or 5-card sets) to its board class and the suit permutation that maps it there. A bucket array holds, for each board class, a `uint16` bucket for each of the 1,326 hole-card pairs (slots that collide with the board are unused). To look up a hand: rank the board, read its class and permutation, apply the permutation to the hole cards and read the bucket. The arrays are 357 MB for the river, 43.6 MB for the turn, 4.7 MB for the flop, and 15.6 MB of board indexes and class keys: 421 MB in all, as `.npy` files opened memory-mapped, so a server reads only the pages it uses and several processes share them. A lookup takes about 5 µs in Python. `crates/target/release/tables build`, `verify` and `bucket` build a set (by default in `artifacts/tables/hu-m1`), check it against its manifest and print one hand’s bucket; [the table sets](#table-sets) lists the one built.

## Info-set key

An info set is what the acting player knows, as the bot sees it: the abstraction, the depth class, the street, the player’s bucket and the abstract betting history. It has a text form for people and tests, and an integer form for storage.

**Text form:** `<abstraction>|<depth class>|<street>|<bucket>|<history>`

- `<street>` is `P`, `F`, `T` or `R`.
- `<history>` lists each street’s abstract actions, streets separated by `/`. Tokens: `k` check, `c` call, `b0`, `b1`, … bet and `r0`, `r1`, … raise (the index into that street and level’s row of the size table, before merging), `a` all-in. Folds never appear, since they end the hand. Blinds are implied.
- Example: `hu-m1|100|T|412|r0c/kb1c/k` is the small blind to act on the turn with bucket 412 at 100 big blinds. Pre-flop it opened to 2.5× and was called; on the flop the big blind checked, it bet ¾ pot and was called; on the turn the big blind checked.

**Integer form.** The tree for each depth class is compiled in a fixed depth-first order, children in action order, and each decision node gets an offset within its street. A node with *n* actions owns *n* consecutive slots, and a street’s width *W* is the total of its nodes’ actions. The slot of action *i* at node *v* for bucket *b* is `b × W(street) + offset(v) + i` within its depth class and street. Each depth class and street is a block of one flat array, starting at `base[depth class][street]`: one array of regrets and one of average-strategy sums, 43,937,574 slots each for `hu-m1`. Every info set that can occur has room from the start and nothing is hashed during training.

A checkpoint’s manifest records the SHA-256 of the compiled trees (each node’s history and actions), so a checkpoint can never be loaded against a tree that numbers its slots differently. It sits beside the card tables’ hashes (P5.3).

## What training and serving assume

Training is built (P5.3, [below](#training-p53)), and so is the serving code ([below](#serving-p4b6), P4B.6); serving a champion on the site is P5.7a. These choices are fixed enough here to make the estimates meaningful.

- **Trainer:** external-sampling Monte Carlo CFR on the compiled tree: one deal per iteration, every action of the updated player (seat *iteration* mod 2) explored, the opponent’s and chance’s sampled, and the opponent’s current strategy added to its average-strategy sums. It uses linear discounting early and negative-regret pruning later, with a floor on regrets, as in Pluribus. Regrets are `int32` and average-strategy sums `float64`; the sums live only in the main process, where `float32` would lose small additions to large totals.
- **Deals in batches:** cards and their eight bucket lookups (two seats, four streets) are drawn for a thousand iterations at once with NumPy, so a lookup costs about 0.15 µs, not a Python call per card.
- **Exact resume with several cores (RM-02, RM-04):** training runs in batches of chunks (64 chunks of 1,000 iterations by default). Every chunk of a batch starts from the same regrets, the snapshot left by the previous batch, sees its own changes as it goes, and returns them; everything random in a chunk comes from the seed and the chunk’s number. The main process adds the chunks’ changes in chunk order, applies any discount that is due, and may write a checkpoint. A run is then a pure function of its settings, trees and card tables, whatever the number of worker processes, and resumes exactly at any batch boundary.
- **Serving:** the bot plays the average strategy, with probabilities stored as `uint8` (multiples of 1/255, renormalized over legal actions). An info set never reached in training borrows the nearest bucket at the same node that has data; failing that, it checks or calls. P5.4 reports the share of decisions that found trained data, as RM-06 did (71.1% for the prototype).

## Estimates for heads-up on this Mac

Measured on 2026-11-19 on this Mac: an Apple M5 with 4 performance and 6 efficiency cores, 32 GB of memory and 204 GB of free disk, running Python 3.12.15, NumPy 2.5.5 and scikit-learn 1.9.1. The serving host, ubuntu-vm, has 6 vCPUs (Ryzen 7 5800H), 7 GB of memory and a service limit of 2 GB high and 3 GB maximum (`deploy/rivermind-poker.service`). The service was using 154 MB.

**How it was measured.** Throwaway scripts outside the repository did the following:

- built each candidate tree through the engine;
- compiled the tree into flat arrays, with terminal payoffs from the engine’s results;
- ran external-sampling MCCFR on it with `float32` regret and strategy arrays, regret matching and real showdowns from `evaluator.evaluate`;
- counted suit classes by Burnside’s lemma;
- timed the river-equity step on 2,000 random boards.

The bucket lookups were random stand-ins, since the P5.2 tables do not exist yet. The trainer had no pruning, no discounting and no batch merging. The figures below are planning numbers; P5.2 and P5.3 replace them with measured ones.

**Measured.**

- The engine-walking trainer managed about 1,900 iterations a second on one core for the medium tree, and the compiled tree 21,107 at 100 big blinds and 31,130 at 50, so training runs on the compiled tree.
- Ten processes, each with its own copy of the 100 big blind tables, reached 113,567 iterations a second in total: 5.4 times one core. Four processes reached 73,455, and eight 106,454. The six efficiency cores add about 55% to the four performance cores.
- An iteration updates 13.9 info sets of the traversing player at 100 big blinds and 10.8 at 50.
- Ranking all 1,081 hole-card pairs on a river board took 0.51 ms.

**Memory, `hu-m1` with 169, 1,000, 1,000 and 1,000 buckets.**

| Item | 100 bb | 50 bb | Total |
| --- | --- | --- | --- |
| Info sets | 11,671,436 | 5,438,760 | 17,110,196 |
| Info-set actions (table slots) | 30,185,801 | 13,751,773 | 43,937,574 |
| Training tables (regret + average, 8 bytes a slot) | 241 MB | 110 MB | 352 MB |
| Served strategy (`uint8`) | 30 MB | 14 MB | 44 MB |

Training memory is then about 0.35 GB of shared tables, plus 0.42 GB of memory-mapped card tables and about 150 MB per worker process: under 3 GB with ten workers, far inside 32 GB. The same tree with 4,000 buckets a street would need 1.4 GB of tables, and the large tree with 4,000 buckets 4.4 GB at 100 big blinds, so memory does not limit this Mac for heads-up. Serving needs about 44 MB of strategy plus the card tables’ pages in use, inside the unit’s 2 GB high mark. P5.7a measures peak memory on ubuntu-vm.

**Time.**

- **Card tables (P5.2, measured).** A full build takes 3 to 5 minutes and peaks at 2.3 to 3.2 GB summed over its processes, about a tenth of the hour estimated here before P5.2. From commit `401b49e` with ten workers it took 193 s and 3.2 GB: river equities 20 s, turn and flop histograms 5 and 6 s, turn k-means 93 s and flop k-means 66 s. With six workers it took 200 s and 2.3 GB, and a ten-worker build that shared the CPU with a test run took 289 s. The river equity step costs 0.62 ms a board. The histograms are cheap because they reuse the river rows; most of the time is k-means.
- **Training (P5.3).** As a planning rule, aim for an average of 1,000 updates per info set; P5.3 stops on measured progress, not on this number. That is 11,671,436 × 1,000 / 13.9 ≈ 840 million iterations at 100 big blinds and 5,438,760 × 1,000 / 10.8 ≈ 504 million at 50. At the prototype’s ten-process rate that is about 2.1 hours at 100 big blinds and 0.8 hours at 50 (whose iterations are about 1.5 times faster). Allowing three times for the real trainer’s lookups, batch merging, checkpoints and evaluation snapshots, the first heads-up blueprint is **about 9 hours of training: one overnight run**. Budget 24 hours of wall-clock time including restarts. P5.3 measured about twice the time per iteration once strategies are trained, and about 6 GB of memory with ten workers rather than 3 GB ([Training](#training-p53)).
- **Scaling up.** The large tree with 4,000 buckets a street has about 208 million info sets at 100 big blinds and updates 25.2 per iteration. That is about 8.2 billion iterations, around 5 days on this Mac by the same rule. It is a reasonable second run if the first champion leaves visible weaknesses. Neither run needs other machines (Q-5).

**What could make these wrong.** Real regrets concentrate on a few actions, so later iterations visit fewer nodes and run faster, and pruning speeds them up again. Batch merging and shared arrays add overhead that the prototype did not have. Turn and river nodes on rare lines get far fewer than the average number of updates. Each of these is measured at P5.3.

## Table sets

Built sets live under `artifacts/` (ignored by Git), so a checkpoint’s manifest names the set by these hashes. Build one with `crates/target/release/tables build` (from the repository root) and check it with `crates/target/release/tables verify <dir>`.

| Set | Settings | Bucket files (SHA-256) |
| --- | --- | --- |
| `hu-m1`, seed 0 | 169, 1,000, 1,000 and 1,000 buckets; 50 bins; k-means fitted on 500,000 hands, at most 300 iterations; Python 3.12.15, NumPy 2.5.5 | `preflop.npy` `a0a6e5ed…8d8304c9`, `flop.npy` `947731ea…aea03bab`, `turn.npy` `cd14176b…aeb5bc3c`, `river.npy` `756d746b…84eb34ae` |

The full hashes of every file are in the set’s `manifest.json`. Three full builds (10 and 6 workers before commit `401b49e`, and 10 workers from it) gave byte-identical files.

## Training (P5.3)

The Rust core builds the [assumptions above](#what-training-and-serving-assume) (Python's `rivermind/bots/blueprint` until P9.3c, [below](#pythons-trainer-deleted-p93c-2026-12-01)): [`tree.rs`](../crates/rivermind-core/src/tree.rs) compiles the trees from the engine, `CardDealer` in [`mccfr.rs`](../crates/rivermind-core/src/mccfr.rs) buckets whole batches of deals with a table set, `run_chunk` runs a chunk of iterations, and [`train.rs`](../crates/rivermind-core/src/train.rs) runs the batches, discounts and checkpoints. The commands are:

```sh
crates/target/release/blueprint tree                           # node counts and tree hashes (Rust, P9.3c)
crates/target/release/mccfr-train RUN --tables artifacts/tables/hu-m1 --until N   # --resume to continue
crates/target/release/blueprint info RUN --verify
crates/target/release/blueprint strategy RUN AsAh             # or HOLE BOARD --history r0c/
```

**Trees.** The compiled trees match the P5.1 counts exactly: 11,708 decision nodes at 100 big blinds (44, 472, 2,372 and 8,820 by street, widths 129, 1,332, 6,256 and 22,576) and 5,472 at 50 (40, 296, 1,244 and 3,892). With the hu-m1 tables that is 17,110,196 info sets in 43,937,574 slots. Both trees compile in under a second. Their SHA-256s are `378a4e1d…b590613881` (50) and `220a7cab…a61f2287b` (100); every checkpoint records them in full.

**Settings** (the defaults of `mccfr-train`, and of Python's `blueprint train` before it). Batches of 64 chunks of 1,000 iterations; a linear-CFR discount every 1,000,000 iterations up to 40,000,000; pruning from 20,000,000 iterations in 95% of iterations, of the traverser’s actions with regret below −10,000,000 that neither end the hand nor lie on the river; a regret floor of −11,000,000. Depth classes are sampled in proportion to their info sets (68.2% at 100 big blinds).

**Pruning threshold.** Pluribus pruned below −300,000,000 with a floor of −310,000,000, on stacks of 10,000 chips at 50/100, as here. Its run was far longer, and this one’s regrets stay much smaller. A probe scaled the regrets of a checkpoint at 25,728,000 iterations by 50, about their size halfway through a 1.28-billion-iteration run once discounting has stopped, and timed chunks with pruning on. At −300,000,000 pruning skipped nothing (86.4 decision nodes per iteration either way); at −30,000,000 it cut that to 77.4, at −10,000,000 to 59.6 and at −3,000,000 to 38.9. The default is −10,000,000, with the floor 10% beyond it so that an action pruned in error can recover in the 5% of iterations that do not prune.

**Checkpoints.** A run directory holds `live/regrets.i32` (the regrets the workers read), `checkpoints/<iteration>/` and `latest`, which names the newest. A checkpoint has `regrets.npy` (`int32`), `strategy.npy` (`float64` average-strategy sums) and `manifest.json`: the format, the abstraction, the iteration and batch counts, the settings, the layout and each tree’s counts and SHA-256, the card table set’s path, seed and file hashes, the engine (package version and a hash of `rivermind/engine`’s source), the software (Python, NumPy, Git commit and whether the tree was dirty), training time and speed, the share of each street’s info sets updated, and each file’s SHA-256 and size. It is written to a `.partial` directory, hashed and renamed, and only then named in `latest`. Resuming checks every hash and refuses a checkpoint whose trees, layout or card tables differ; a lock keeps two trainers out of one run. Ctrl-C or SIGTERM stops at the end of the current batch and writes a checkpoint. A checkpoint is 527 MB and takes about half a second to write.

**Correctness.** On Kuhn poker, whose equilibrium is known, the trainer reaches an exploitability under 0.02 chips a hand (0.011 in the test) in 300,000 iterations, with or without pruning, and seat 0’s value is within 0.005 of −1/18. A run is byte-identical whatever the number of workers and wherever it is stopped and resumed: through the CLI on the hu-m1 tables, 768,000 iterations with discounts every 128,000 to 384,000 and pruning from 256,000 at −20,000 gave the same `regrets.npy` (`95c35ea3…`) and `strategy.npy` (`becfd950…`) from ten workers straight through as from six workers stopped by Ctrl-C at 448,000 and resumed on three.

**What batching costs.** Every chunk of a batch starts from the same regrets, so the number of batches, not of iterations, limits how far a strategy can move. On Kuhn poker, where every info set is reached many times in every chunk, 25 batches of 64,000 iterations left an exploitability of 0.078, against 0.011 for 750 batches of 400. Letting each chunk see its own updates as it goes helped a little (0.100 to 0.078) and cost no measurable speed. In `hu-m1` a batch reaches a first pre-flop decision a few hundred times per hand class, and nearly every post-flop info set less than once, so 20,000 batches of 64,000 is a long run in CFR terms; the batch is still large enough that merging (about 40 ms) and dispatch stay small beside the chunks’ work.

**Speed and memory on this Mac.**

- One process managed 13,000 to 17,000 iterations a second from uniform strategies, at 38 to 51 decision nodes an iteration; ten workers about 66,000 a second over the first 768,000 iterations and 71,000 at best.
- Trained strategies reach more of the tree: by 25.7 million iterations an iteration visited 86 decision nodes, not the 46 of uniform play, and ten workers slowed to 30,000 to 40,000 a second. The P5.1 estimate assumed the uniform rate, so a run takes about twice as long as estimated, before pruning wins some of that back.
- The Mac was shared with other work during these measurements (load averages up to 120), which cost another factor of two at times; the speeds above are from quieter moments.
- Memory: the main process holds about 0.8 GB and each worker about 0.5 GB (physical footprint), about 6 GB with ten workers. Summed resident sizes read 11 to 14 GB because they count the shared memory-mapped table pages once per process.

## Evaluation (P5.4)

`crates/target/release/blueprint evaluate` ([`duplicate.rs`](../crates/rivermind-core/src/duplicate.rs), Python's `match.py` until P9.3c) plays **duplicate** heads-up matches on the engine. Each deal is one shuffled deck played twice, once with the candidate on the button and once with the opponent there, from fresh stacks each time. A deal’s value is the candidate’s mean winnings over its two hands, and the 95% interval is 1.96 standard errors over deals, which are independent, with both rotations of a deal kept together. Two calling stations score exactly zero. Decks come from the seed and the deal number, and each seat’s policy from its own generator seeded by the seed, the deal, the rotation and the seat. Deals go to threads in fixed blocks of 50 with fresh policies and are added in deal order, so a report is the same whatever the number of threads.

```sh
crates/target/release/blueprint evaluate RUN_OR_CHECKPOINT --name NAME   # writes docs/evaluations/NAME.{md,json}
```

The default plan plays 20,000 deals (40,000 hands) per matchup at 50/100: RiverMind Easy (`heuristic`), the calling station, random and the min-bet probe at 100 big blinds, and RiverMind Easy and the calling station, the two opponents of the P5.5 gate, at 40 and 150. `--against OPPONENT@STACK_BB` replaces the plan, and `blueprint:<checkpoint>` names an incumbent. The **min-bet probe** (`MinBetPolicy`) opens every street with the smallest legal bet or raise and otherwise checks or calls. The **shove probe** (`ShovePolicy`, `shover`, P6A.2) goes all-in whenever it may bet or raise and otherwise checks or calls; it is not in the default plan, so name it with `--against shover@100`. Each report records the game, seed, deals, the candidate checkpoint’s file, tree and card hashes and the commit that trained it, each opponent’s source hash, the engine and software, every result with the candidate’s decision counts and the command that reproduces it. [docs/evaluations](evaluations/) holds the reports. `crates/target/release/blueprint gate REPORT.json` (Rust since P9.3c) applies the P5.5 promotion gate to one: the lower bound of the 95% interval must be above zero against RiverMind Easy and the calling station at 100 big blinds, and, with `--incumbent blueprint:<checkpoint>`, against the champion it would replace, which the report must have played.

## Serving (P4B.6)

The Node server plays the bots in TypeScript ([`web/src/lib/server/bots`](../web/src/lib/server/bots/)): the random, calling-station and RiverMind Easy bots, the min-bet probe, and `BlueprintPolicy`, a line-for-line port of the [mapping](#mapping-real-actions-onto-the-tree). Since P5.7a it serves the registry's heads-up champion as RiverMind Hard, and since P5.7 the six-seat champion beside it ([below](#serving-six-seats-p57)), after checking each bundle against the registry ([CONTRIBUTING](../CONTRIBUTING.md#rivermind-hard-serving-a-champion-p57a)). The Python bots stay the reference. Bots draw from `PythonRandom`, a port of CPython’s `random.Random` (MT19937 with its seeding, `random`, `getrandbits`, `randint` and `choice`), so a bot seeded the same way makes the same draws in both languages; a live table seeds it from the operating system’s randomness, as `serve-nl` seeds its bots’ `random.Random` from `secrets.SystemRandom().getrandbits(64)` (D-8).

A trained blueprint reaches Node as a **serving bundle**, written by `crates/target/release/blueprint export CHECKPOINT --out DIR` (Rust since P9.3c, [below](#bundles-exported-in-rust-p93c-2026-12-01); the same files Python's retired `blueprint export` wrote):

- `strategy.u8`: the average strategy in the checkpoint’s slot layout, each info set rounded to multiples of 1/255 (half-even), so a bot divides each action’s byte by the node’s total; an info set training never reached stays all zero.
- `trees.json`: both depth classes’ compiled trees, with the measures and stack-to-pot ratios the mapping uses. Node recomputes each tree’s SHA-256 from it and compares it with the manifest’s.
- The card-table arrays a lookup needs, as flat little-endian files: `preflop.u16`, and for each post-flop street `<street>_board_class.i32`, `<street>_board_perm.u8` and `<street>.u16`.
- `manifest.json`: the checkpoint (path, iteration, its manifest’s and strategy’s SHA-256s, settings, engine), the game layout, the table set (path, seed, its files’ SHA-256s and `table_set`, one SHA-256 over them as sorted compact JSON), each array’s dtype and shape, and every file’s SHA-256 and size.

`loadBundle` reads every file once, hashing it as it reads, and refuses a bundle with a missing, extra or changed file, a tree or layout that disagrees with the manifest, or, given `tableSet`, another card table set. Python reads a bundle back with `ServingBundle` and plays it with `BlueprintPolicy.from_bundle`, which is what the parity check compares against.

Since P9.3a the live server maps the files instead of reading them (`RIVERMIND_NATIVE`, the Rust addon `crates/rivermind-node` built by `pnpm native`): each file is mapped copy-on-write from the page cache and hashed in full before anything reads it, so the live server, a release candidate beside it and the next restart share one copy, and under memory pressure the kernel drops clean pages rather than throttle the service. The bots read the same bytes through the same typed arrays, so they play the same (`pnpm bots:parity` runs with the bundles mapped in CI). On ubuntu-vm the six-seat bundle maps as 931 MB of shared file pages and 9 MB of private memory, and a second process halves each one's share.

Serving fixed one mapping bug the evaluation could not show: the tree’s seat 0 is the button, but the policy compared the tree’s player with the real seat number, so a bot in seat 1 holding the button found no node and checked or called every decision. P5.4’s matches always put the button in seat 0, so its reports are unaffected; a live table alternates the button. The policy now maps the button to the tree’s seat 0, and measures stacks and the opponent’s bet over the two players dealt in, so a bigger table with empty seats plays the same.

`pnpm bots:parity` (from `web/`, also in CI) runs the Rust core's `bots-reference` (P9.3c; before it Python's `rivermind.bots.differential`, whose bytes it writes) and checks, with the same deals and seeds, that the simple bots play 2,000 fuzz deals at 2 to 9 seats to byte-identical hand records, that the blueprint gives the same probabilities, statistics and hands over 2,000 decisions against each simple bot and itself, and that card buckets agree for every hole-card pair on 200 seeded boards a street. Without `--bundle` it checks a synthetic bundle: the real trees, random strategies with untrained info sets and nodes, and random card tables (`bots-reference synthetic`, a second; six seats and a nine-seat model likewise, then Medium from each). `pnpm bots:bench -- --bundle DIR` times the blueprint’s decisions.

```sh
crates/target/release/blueprint export artifacts/blueprints/hu-m1-s0/checkpoints/000128000000 --out artifacts/bundles/hu-m1-s0-128m
cd web && pnpm bots:parity -- --hands 2500 --bundle ../artifacts/bundles/hu-m1-s0-128m --tables ../artifacts/tables/hu-m1 --decisions 100000 --boards 1000
cd web && pnpm bots:bench -- --bundle ../artifacts/bundles/hu-m1-s0-128m
```

On 2026-11-20, the 128-million-iteration checkpoint of `hu-m1-s0` exported in 12 s to a 450 MB bundle (`strategy.u8` `ec57ac6f…`, table set `4ff8b0ef…`). The long parity run above matched 20,000 simple-bot hands, all 100,002 blueprint decisions (identical probabilities, not merely within 1e-9; 99.9% trained, 630 re-entries, 48 lost) and the buckets on 1,000 boards a street against the original `.npy` tables, in 70 s. On this Mac (Node 26.13, load average about 40 from the training run) the bundle loads in 1 to 2 s and a blueprint decision takes 0.006 ms at the median, 0.04 ms at p95 and 0.46 ms at p99 over 20,003 decisions, with 443 MB of array buffers.

**On ubuntu-vm (P5.7a, 2026-11-21).** `pnpm bots:bench` on the champion `hu-m1-s0-1024m`, from `/srv/rivermind-poker/models/champions`, on the host that serves the site (6 CPUs, 7.4 GB, Node 26.13.1, load average 0.7): the bundle loaded and hashed in 0.8 s, and over 20,003 decisions, every one with trained data, a decision took 0.005 ms at the median, 0.014 ms at p95, 0.034 ms at p99 and 5.8 ms at most. That is four orders of magnitude inside the 200 ms budget, and it does not include the table's 0.6 s thinking delay, which is a presentation setting (`RIVERMIND_BOT_DELAY`). The process peaked at 603 MB resident, 442 MB of it the bundle's arrays; the live service was using 38 MB at the time, so with the champion it should sit near 0.6 GB of its 2 GB `MemoryHigh`. The service's own peak is read from `systemctl show rivermind-poker-web -p MemoryPeak` after the deploy that turns the champion on.

The P5.4 reports evaluate the `float64` checkpoint; the bundle serves its rounding, which moves each probability by about half a level (1/510) before renormalizing. The promotion gate is therefore applied to the bundle as well as the checkpoint ([below](#promotion-and-the-registry-p55)).

## Promotion and the registry (P5.5)

A **champion** is the bot the site serves for a format (heads-up now; 6-max and 9-max at P5.6). [docs/models.md](models.md) lists the champions and every run put to the gate, and [`models.json`](models.json) beside it is the registry that page is generated from ([`registry.rs`](../crates/rivermind-core/src/registry.rs), in Rust since P9.3c).

**The gate.** At 100 big blinds, the lower bound of the 95% interval must be above zero against each of RiverMind Easy and the calling station. A replacement must clear the same bound against the format’s champion, in the same report. The gate is applied twice, to the checkpoint and to the serving bundle exported from it, because the bundle’s rounded strategy is what people play. A run whose interval lies wholly below zero in any of those matches has **failed**; one whose interval spans zero is **inconclusive** and can be put to the gate again with more deals. Both are recorded and leave the champion as it was. Since P9.1 the gate also reads exploitability: where the champion has a recorded LBR of its served bundle, a replacement's served bundle must be measured the same way (same raises, samples, stacks and seats; any deals and seed), and its LBR may not lie above the upper end of the champion's 95% interval ([below](#local-best-response)).

```sh
# 1. Evaluate the checkpoint. A replacement adds every default matchup and the champion, by its kept path:
crates/target/release/blueprint evaluate CHECKPOINT --name NAME \
  [--against heuristic@100 … --against blueprint:artifacts/models/CHAMPION/checkpoint@100]
# 2. Export the bundle and evaluate what the site would serve:
crates/target/release/blueprint export CHECKPOINT --out artifacts/bundles/NAME
crates/target/release/blueprint evaluate artifacts/bundles/NAME --name NAME-served [--against …]
# 3. Put both reports to the gate and record the decision:
#    Where the champion has a recorded LBR, measure the served bundle as it was measured and pass the report:
crates/target/release/blueprint lbr artifacts/bundles/NAME --name NAME-lbr --deals N
crates/target/release/blueprint promote docs/evaluations/NAME.json --served docs/evaluations/NAME-served.json [--lbr docs/evaluations/NAME-lbr.json]
crates/target/release/blueprint champions --verify artifacts/models
```

`blueprint evaluate` takes a bundle wherever it takes a checkpoint, and `bundle:<directory>` wherever it takes `blueprint:<checkpoint>`. A bundle plays through the same `BlueprintPolicy` on its own `uint8` strategy and its own card-table arrays, so its report measures exactly the files Node loads, and it records their SHA-256s. A checkpoint plays the same policy on its `float64` sums, each info set normalized as NumPy added it, on the card tables it records (`--tables` names a moved copy).

`blueprint promote` checks before it records anything that every checkpoint file matches its manifest, that the report evaluated that checkpoint, that the bundle names that checkpoint and holds its card tables, that the bundle’s strategy is a fresh rounding of the checkpoint’s, and that the served report evaluated that bundle. It finds the champion in a report by its file hashes, not its path. It then appends the decision to `models.json`, rewrites the generated part of `models.md` and the site's extract of the registry ([`web/src/lib/champions.json`](../web/src/lib/champions.json), which the Node server checks a bundle against and the `/bots` page shows), and exits 1 unless the run was promoted. A report can be recorded once, and the registry holds each report’s SHA-256, so a recorded report is never edited. The Rust core's registry tests re-render the page, the registry and the site's extract to their bytes and replay every decision, level and LBR entry from its reports (CI's `rust` job runs them when any of those files change).

Commit code changes before evaluating: a report records the commit it ran at and whether `rivermind/` had local changes.

**The first two decisions** (2026-11-21, [docs/models.md](models.md)). `hu-m1-s0-128m` was promoted as the first heads-up champion: its served bundle won +60.74 big blinds per 100 hands (+50.53 to +70.96) against RiverMind Easy and +307.13 against the calling station, against +61.12 and +308.33 for the checkpoint, so rounding to 1/255 moved the results by 0.4 and 1.2, far inside their intervals. `hu-m1-s0-1024m`, the same run at 1.024 billion iterations, then replaced it: +21.38 (+10.71 to +32.05) head to head as checkpoints and +21.14 (+10.45 to +31.84) as bundles. It wins about the same from RiverMind Easy (+59.05) and less from the calling station (+226.66) and the min-bet probe (+267.08, down from +392.41) than the earlier checkpoint did. The gate measures play against these opponents, not exploitability, so the reports do not say why. Each evaluation took about three minutes on this Mac beside the training run. Running the served report of `hu-m1-s0-128m` twice, before and after the commit that added bundle candidates, gave the same JSON apart from the commit and the output directory.

**The end of the run** (2026-11-21). `hu-m1-s0` finished at 1.28 billion iterations, and its last checkpoint, `hu-m1-s0-1280m`, was put to the gate twice. Over the usual 20,000 deals (seed 0) it cleared the gate against both bots and won +7.21 big blinds per 100 hands from the champion as a checkpoint (-2.46 to +16.89) and +6.59 as a bundle (-3.08 to +16.27): inconclusive. One larger evaluation was planned before it ran, 80,000 deals with seed 1, so an independent sample at half the interval: +0.72 (-4.01 to +5.44) as a checkpoint and +1.65 (-3.07 to +6.37) as a bundle. Inconclusive again, and now narrowly: the last 256 million iterations changed head-to-head play by less than about 5 big blinds per 100 hands either way, where the 896 million before them were worth +21. The champion stays `hu-m1-s0-1024m`. More iterations of this abstraction with these settings are unlikely to pay; a stronger heads-up bot needs a finer abstraction, a different training schedule or search at play time, which is for P5.6 to P5.8 to weigh. The two samples also differ against RiverMind Easy (+57.21 with seed 0 and +49.19 with seed 1, whose intervals barely overlap), a reminder that a result against one fixed set of deals carries that set's luck. The 80,000-deal evaluations took under three minutes each with the Mac otherwise idle.

### Where models are kept

Artifacts never go into Git; the registry names them by SHA-256.

- **This Mac** trains and evaluates. A promoted run’s checkpoint and bundle are kept in `artifacts/models/<name>/checkpoint` and `artifacts/models/<name>/bundle`, hard-linked from the run by `blueprint promote`. A training run prunes its older checkpoints (`--keep`), and the links keep a champion’s files when that happens. The card tables are in `artifacts/tables/hu-m1`.
- **ubuntu-vm** holds the second copy, which is also what the site will serve from (P5.7a): `/srv/rivermind-poker/models/champions/<name>/` with the same two directories, and the card tables in `/srv/rivermind-poker/models/tables/hu-m1`. Everything there is owned by root and world-readable, so the sandboxed web service can read it and cannot change it.
- **Backup.** The two machines are each other’s backup. The host’s nightly `ubuntu-vm-backup` covers configuration and databases and does not include `/srv/rivermind-poker/models`: a Git repository is the wrong place for files of this size. Losing both copies costs compute, not the model: the card tables rebuild byte for byte from their seed in about four minutes, and a run is a function of its settings, trees and card tables, so retraining to the champion’s iteration gives the same checkpoint, which the registry’s hashes will confirm.

Copy a champion to the host and check it there (D-10; `COPYFILE_DISABLE=1` keeps macOS from adding `._*` files):

```sh
COPYFILE_DISABLE=1 rsync -a artifacts/models/NAME root@ubuntu-vm:/srv/rivermind-poker/models/champions/
ssh root@ubuntu-vm 'cd /srv/rivermind-poker/models/champions && chown -R root:root NAME && chmod -R u=rwX,go=rX NAME'
ssh root@ubuntu-vm 'cd /srv/rivermind-poker/models/champions/NAME && sha256sum checkpoint/* bundle/*'   # compare with models.json
```

Once the host’s checkout has the registry, `node web/scripts/champions-verify.ts /srv/rivermind-poker/models/champions` (run with `/usr/local/bin/node-26 node` there) does that comparison (`deploy/update.sh` runs it). It is in Node because ubuntu-vm has no Rust toolchain, and since P9.3c no Python registry either: it printed what Python's `rivermind-poker blueprint champions --verify` printed on `artifacts/models` before that was deleted, and `crates/target/release/blueprint champions --verify` is the same check, with the same output, wherever the crates are built.

## Difficulty levels (P5.7)

Each format serves three levels: **Easy** is the heuristic, **Hard** the format's champion, and **Medium** the two mixed. Medium ([`levels.rs`](../crates/rivermind-core/src/levels.rs), [`levels.ts`](../web/src/lib/server/bots/levels.ts); Python's `levels.py` until P9.3c) plays each hand as one bot or the other: at its first decision in a hand it draws one number from the bot's generator and plays the whole hand as the champion's served bundle when the draw is below one half, and as RiverMind Easy otherwise. A hand is told from the next as `BlueprintPolicy` tells them, by the seat, its cards, the blinds, the starting stacks and the button, and by whether the actions seen so far still begin the view's actions.

**Why a hand at a time.** Mixing by decision would play lines neither bot would: the heuristic's open, then the champion's continuation from a history it never trained on. A hand played by one bot is always a line that bot plays, so the champion's mapping never has to account for actions of its own seat that it did not choose. Neither bot adapts to its opponent, so Medium's expected win rate against any fixed opponent is the same mix of the two bots' rates, halfway between them; its own evaluation measures that rather than assuming it.

**Its evaluation.** `blueprint evaluate <bundle> --level medium` plays Medium as the candidate, and `blueprint level <report.json>` records the report under the champion it was made from, after checking that its Medium is made from that champion's registered bundle, with the site's share, and that it played RiverMind Easy, the calling station and the champion itself at 100 big blinds. Medium is not put to a gate: it claims only what its report measured. A new champion has no Medium until its own is evaluated and recorded, and the site offers Medium only for a champion whose Medium is recorded (`MediumPolicy.recorded`).

**The first Medium** ([report](evaluations/hu-m1-s0-1024m-medium.md)), made from `hu-m1-s0-1024m`’s served bundle and recorded on 2026-11-22: 20,000 duplicate deals a matchup at `5a93b0c`, 161 s on three workers. It played 49.8% of its hands as the champion. Halfway is the mean of RiverMind Easy’s and the served champion’s results on the same deals (Easy against itself scores exactly zero, deterministic in both seats, and Hard against itself zero in expectation):

| Against, at 100 bb | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +26.51 (+20.27 to +32.75) | +58.79 | +29.40 |
| Calling station | +324.63 | +261.93 (+246.94 to +276.92) | +224.92 | +274.78 |
| Random | +170.64 | +188.95 (+170.11 to +207.79) | +209.67 | +190.16 |
| Min-bet probe | +80.48 | +167.94 (+148.19 to +187.69) | +268.94 | +174.71 |
| RiverMind Hard | −58.79 | −38.36 (−48.14 to −28.58) | 0 | −29.40 |

So Medium sits between the two levels against every opponent measured, and its own interval holds or touches the halfway point each time. Against the calling station it does better than Hard because RiverMind Easy does: Easy’s +324.63 there is the best result of the three.

**The first six-seat Medium** ([report](evaluations/6max-s1-s0-100m-medium.md)), made from `6max-s1-s0-100m`’s served bundle and recorded on 2026-11-22: 20,000 duplicate deals a matchup at `8eb1988`, each played six times with Medium in every seat against five copies of its opponent, 366 s on four workers beside the training run. Recording it puts six seats into Medium at the site (P5.7): it then plays tables of 2 to 6 seats, as Hard does. Halfway is the mean of RiverMind Easy’s and the served champion’s results on the same deals; Easy’s were measured for this table alone (`run_matchup` with RiverMind Easy as the candidate at six seats, the same seed and deals; they are in no report):

| Against five, at 100 bb | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +11.27 (+6.97 to +15.58) | +21.14 | +10.57 |
| Calling station | +918.61 | +668.49 (+619.11 to +717.88) | +510.84 | +714.73 |
| Random | +146.25 | +432.42 (+402.43 to +462.42) | +669.38 | +407.82 |
| Min-bet probe | +171.97 | +240.57 (+198.98 to +282.16) | +354.63 | +263.30 |
| RiverMind Hard | −11.65 | −10.68 (−18.22 to −3.14) | 0 | −5.83 |

As heads-up, Medium sits between the two levels against every opponent measured, and its interval holds halfway each time (against the calling station at its edge). Against five copies of Hard, Easy and Medium lose about the same: one Easy at a table of five Hards loses little, since Easy folds most hands and the Hards fight one another for the rest.

**The final champion's six-seat Medium** ([report](evaluations/6max-s1-s0-3600m-medium.md)) was made from `6max-s1-s0-3600m`'s served bundle. It played 20,000 duplicate deals a matchup at `6ad4fcb` with a clean tree, on every core, and was recorded with `blueprint level` on 2026-11-23. This is the Medium the site serves at three to six dealt in. RiverMind Easy's results against the calling station, random and the min-bet probe do not depend on the champion and are the ones above. Its result against five copies of this champion was measured the same way: −11.62 (−16.31 to −6.93).

| Against five, at 100 bb | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +9.64 (+5.61 to +13.66) | +20.30 | +10.15 |
| Calling station | +918.61 | +773.54 (+725.49 to +821.58) | +596.27 | +757.44 |
| Random | +146.25 | +338.77 (+311.71 to +365.83) | +514.65 | +330.45 |
| Min-bet probe | +171.97 | +269.01 (+232.35 to +305.68) | +353.99 | +262.98 |
| RiverMind Hard | −11.62 | −5.30 (−9.87 to −0.74) | 0 | −5.81 |

Medium's interval holds halfway against all five opponents. It also won at 40 and 150 big blinds against Easy (+7.68 and +11.01) and against the calling stations (+343.60 and +1,104.23).

**Parity.** `pnpm bots:parity` plays Medium made from the bundle in both languages, heads-up against the simple bots, the blueprint and itself, and compares which bot it chose at every decision, the blueprint's probabilities, the statistics and the hand records. On 2026-11-22 with the champion `hu-m1-s0-1024m`’s bundle (`--decisions 20000`): 20,001 Medium decisions in 9,137 hands, identical.

### RiverMind Easy from `5ab263e` (P6A.2)

**What changed.** Before the flop RiverMind Easy plays its best hands by raising, and only where a raise was legal. Facing a bet it could not raise over, such as a bet that is all-in for it, it called only when the call was at most 15% of its stack after one raise, or 30% after more, and folded the rest, aces included. Heads-up at 100 big blinds against a seat that goes all-in whenever it may, it folded all 22,188 shoves it faced in 40,000 hands at `1a08f0b` and lost 85.9 bb/100. From `5ab263e` it calls with every hand it would have raised with where no raise is legal, and on the river it never folds a hand that no two cards can beat, a tie on the board included (`unbeatable` in both languages); before, it folded a board that plays for everyone to a large bet. Everything else it does is as before. The **shove probe** (`shover`) is the seat that goes all-in whenever it may.

**The benchmark changed at `5ab263e`.** Easy was fixed in place, not kept under a second name: it is the site's practice opponent and half of Medium, and the promotion gate plays candidates against it. So `heuristic` means the old play in every report made before `5ab263e` and the new one after, and each report's `opponents.heuristic.source_sha256` (the hash of `policies.py`) says which. No recorded report was edited. Medium's reports for the three current champions were made again and recorded with `blueprint level` on 2026-11-30 (`-medium-2`); the site reads those. Medium's report for `6max-s1-s0-100m` stays as it was, since that model is no longer a champion and `blueprint level` records a level only for the current one.

**Measured again**, over 20,000 duplicate deals a matchup at 100 big blinds, seed 0, at `5ab263e`. Medium is from its report; RiverMind Easy's and RiverMind Hard's own results were measured on the same deals with `run_matchup` (in no report). A multiway model plays RiverMind Easy's move where its graph has no room, so its results moved too where that happens often (against random at nine seats). Halfway is the mean of the Easy and Hard columns.

| Heads-up, against | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +26.23 (+20.01 to +32.45) | +58.57 | +29.29 |
| Calling station | +324.63 | +261.93 (+246.94 to +276.92) | +224.92 | +274.78 |
| Random | +171.62 | +189.93 (+171.08 to +208.77) | +209.67 | +190.65 |
| Min-bet probe | +80.48 | +167.94 (+148.19 to +187.69) | +268.94 | +174.71 |
| Shove probe | +15.29 (+2.57 to +28.01) | +82.01 (+60.40 to +103.62) | +171.90 | +93.60 |
| RiverMind Hard | −58.57 | −38.36 (−48.14 to −28.58) | 0 | −29.29 |

| Six seats, against five | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +10.05 (+6.06 to +14.03) | +20.05 | +10.03 |
| Calling station | +918.61 | +773.54 (+725.49 to +821.58) | +596.27 | +757.44 |
| Random | +226.34 | +381.05 (+353.19 to +408.90) | +514.65 | +370.50 |
| Min-bet probe | +171.97 | +269.01 (+232.35 to +305.68) | +353.99 | +262.98 |
| Shove probe | +248.57 | +259.79 (+219.97 to +299.61) | +314.84 | +281.71 |
| RiverMind Hard | −10.65 | −4.92 (−9.54 to −0.30) | 0 | −5.33 |

| Nine seats, against eight | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | −0.78 (−4.37 to +2.80) | −4.72 (−9.57 to +0.13) | −2.36 |
| Calling station | +938.28 | +1,125.80 (+1,082.70 to +1,168.91) | +1,254.71 | +1,096.50 |
| Random | +243.57 | +227.82 (+201.98 to +253.66) | +233.65 | +238.61 |
| Min-bet probe | +215.85 | +331.55 (+301.41 to +361.70) | +420.82 | +318.34 |
| Shove probe | +281.44 | +377.32 (+339.93 to +414.72) | +433.07 | +357.26 |
| RiverMind Hard | +18.27 | +7.36 (+0.40 to +14.33) | 0 | +9.14 |

Easy now beats the shove probe in every format, heads-up with an interval above zero on seeds 0 to 3 (+15.29, +14.63, +14.93 and +21.34), and Medium beats it by more. Against RiverMind Easy, Hard does as it did heads-up (+58.79 before) and at six seats (+20.30), but **the nine-seat model no longer beats it**: +6.48 (+2.16 to +10.81) against the old Easy, −4.72 now. The likely cause, not yet measured: its early seats' table and its fallback were tuned against an Easy that folded to every bet it could not raise over. Medium's interval holds halfway against all six opponents in each format. The bots page says that the champions' results against Easy predate the change. P6A.12 measured where the nine-seat model loses and trained it again ([below](#nine-seats-against-the-fixed-easy-p6a12-2026-12-01)).

## 6-max and 9-max

Six seats first (P5.6). The heads-up pipeline carries over: trees compiled from the engine, the same card abstraction, external-sampling MCCFR in deterministic batches, duplicate matches and the promotion gate. Three things change. The betting tree becomes a graph of merged betting states, because six seats' histories are too many to hold; the card tables get 200 buckets a street; and the bot has to find its seat at a real table, which may have fewer than six players, short stacks and side pots. The code is built and tested, and the first six-seat run trained from 2026-11-22 to 2026-11-23, reaching 3.6 billion iterations, and its final checkpoint is the six-seat champion. What follows is the design, what was measured in building it, and the estimates and settings for the run.

### The format: `6max-s1`

`6max-s1` (six seats, small action abstraction, version 1) is no-limit hold’em without an ante for six players with equal stacks, in the same two depth classes as `hu-m1`, 50 and 100 big blinds. Seat 0 is the button, seat 1 the small blind, seat 2 the big blind, and seats 3, 4 and 5 are under the gun, the hijack and the cutoff; seat 3 acts first before the flop and seat 1 first after it.

| Street | Level 0 | Level 1 | Level 2 | Level 3 and up |
| --- | --- | --- | --- | --- |
| Pre-flop (multiples of the bet faced) | 2.5× | 3× | 2.25× | all-in only |
| Flop, turn and river (fractions of the called pot) | ¾ | 1 | all-in only | all-in only |

Fold, check or call, and all-in are there as in `hu-m1`, with the same legality rules (a size under the minimum raises to the minimum, one leaving less than 20% of the called pot behind becomes all-in) and the same order. A raise is judged against one caller, the seat with the most in on the street. All-in stays available at every decision that allows a raise: without it an opponent’s shove would map to a small raise, and keeping it costs about a tenth of the graph.

**Why the states are merged.** Built the heads-up way, with a node for every history, even the smallest table of sizes is out of reach. Throwaway scripts counted the trees through the engine at 100 big blinds, for one size a level and all-in only when facing a raise:

| Seats | Decision nodes, every history its own node |
| --- | --- |
| 3 | 7,659 |
| 4 | 96,923 |
| 5 | 997,474 |
| 6 | 8,465,576 |

With 200 buckets a street that is 1.7 billion info sets and 42 GB of training tables at six seats, before a second size anywhere. Pluribus’s blueprint had 665 million action sequences and took 12,400 core-hours in C++; this trainer is Python on ten cores.

So a `merged` abstraction compiles a graph. Two histories are one node when they leave the same seats in the hand with the same chips in the pot, the same bets on the street, the same seat to act and the same rights to raise: the engine’s `acted_at` and `min_raise` (rules 7.4 and 8.1), the street’s level, and the pot, in which the chips of seats that folded count only as a total. Everything that decides the actions at a node and the chips at every terminal beneath it is in that key, so the merged graph plays exactly the lines of the unmerged tree (`test_merging_keeps_every_line_of_the_betting` walks both). What is lost is memory: on the flop the bot no longer knows who raised before it, only who is still in and what the pot is. The abstraction already has imperfect recall of cards; this gives it imperfect recall of betting, and with it no proof of convergence, as for Pluribus’s card abstraction. P5.4-style evaluation measures what it costs.

Because stacks start equal, a seat that is all-in has everything in, and so does anyone who calls it: every showdown is for one pot among seats that put in the same amount, and a terminal is four numbers (fold or showdown, what each remaining seat has in, the pot, and who remains).

**Candidates**, all merged, six seats, counted through the engine; info sets and memory are for 200 buckets a street after the flop:

| Candidate | Sizes | States at 100 bb | Info sets at 100 bb | Training tables, both depths |
| --- | --- | --- | --- | --- |
| A | pre-flop 2.5×, 3×; one ¾-pot bet, every raise all-in; all-in only against a raise | 210,155 | 41.6 million | 1.8 GB |
| A1 | A, with a pot-sized raise after the flop | 510,802 | 101.8 million | 3.8 GB |
| **`6max-s1`** | A1, with a 2.25× four-bet before the flop and all-in at every decision | **654,597** | **129.9 million** | **5.3 GB** |
| B2 | three pre-flop levels; two bet sizes on every street after the flop (½ and pot) and a pot-sized raise; all-in only against a raise | 1,394,401 | 277.9 million | 10.1 GB |

A cannot raise after the flop except by moving all-in, which is crude at 100 big blinds and looks it to anyone playing against it. B2 doubles the info sets for a second bet size. `6max-s1` is the middle: the bot can open, three-bet and four-bet before the flop, and bet, raise and re-raise all-in after it.

**The graphs as compiled** ([`tree.py`](../rivermind/bots/blueprint/tree.py), and in Rust, `tree.rs`: `crates/target/release/blueprint tree --abstraction 6max-s1`):

| Depth | Decision nodes | By street | Width by street | Terminals | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| 50 | 345,581 | 33,163, 68,927, 117,180, 126,311 | 79,677, 152,895, 254,203, 272,733 | 15,179 | `cc952203…c7383f59` |
| 100 | 654,597 | 33,163, 120,616, 234,861, 265,957 | 79,677, 273,876, 519,398, 584,447 | 29,103 | `2da67faf…4392b4e3` |

With the `c200` card tables that is 68,088,147 and 129,891,347 info sets, 197,979,494 in all, in 438,441,226 slots. The engine takes 30 s and 38 s to walk the two graphs, so `compile_tree` keeps each in `artifacts/trees/`, in a file named by a hash of the abstraction, the tree and abstraction modules and the engine’s source; a change to any of them compiles again. Reading one back takes half a second. A multiway tree’s SHA-256 covers each node’s seat, street, offset, actions, children, the acting seat’s chips in the pot and the seats still in, and each terminal; the `hu-m1` trees hash as they always did (`220a7cab…` and `378a4e1d…`).

A node’s **history** in an info-set key is the one the depth-first walk met first: `6max-s1|50|P|168|ffffc` is the big blind’s option after four folds and the small blind’s call. `Tree.node` finds a node from any of its histories by walking the tokens, and folds appear in them as `f`.

### Card tables: `c200`

The same pipeline as `hu-m1`’s tables ([card abstraction](#card-abstraction)) with 200 buckets on the flop, turn and river, as Pluribus used: 169 classes before the flop.

```sh
crates/target/release/tables build --out artifacts/tables/c200 --name c200 \
  --flop_buckets 200 --turn_buckets 200 --river_buckets 200
```

Built on 2026-11-22 from `3888572` (whose card code the build used unchanged) with ten workers in 181 s, with a peak of 3.1 GB summed over processes, at a load average near 30: 401 MB in 16 files. `preflop.npy` is `hu-m1`’s (`a0a6e5ed…`); `flop.npy` is `b245fe1e…916929ee`, `turn.npy` `2765327c…f2bfacee` and `river.npy` `2c89cf94…4f16ae3a`. A second build from `ca7965d` with six workers (218 s, 2.1 GB peak) gave byte-identical files on 2026-11-22.

### Training six seats

[`_run_chunk_multiway`](../rivermind/bots/blueprint/mccfr.py) is the heads-up walk with three changes. The traverser is seat *iteration* mod 6. Every other seat’s action is sampled and its current strategy added to its average-strategy sums, as the one opponent’s is heads-up. And the walk stops where the traverser folds: the hand goes on without it, but it can lose nothing more, so the fold is worth minus what it has put in. At a showdown the traverser wins the pot divided among the best hands still in, less its own chips; chips are not rounded as the engine rounds an odd chip. The dealer deals six hands and a board and ranks each hand once.

**Correctness.** On two seats and an unmerged tree the multiway walk makes the same draws and returns the same regret and strategy changes as the heads-up walk, slot for slot: with the `hu-m1` trees and tables, six chunks of 1,000 iterations with pruning on were identical, and the test repeats it on stand-in cards. A three-seat graph played to its terminals on the engine with real cards pays every seat what the graph says, to within the engine’s odd chip. A three-seat run is byte-identical on one worker and three, and stopped and resumed. Trained for 60,000 iterations on a game where each seat holds one of six strengths, the small blind folds its worst hand to an all-in more than 90% of the time and its best less than 5%.

**Measured on this Mac** (2026-11-22, one probe of 2,560,000 iterations through the CLI with ten workers, from uniform strategies, while other projects held the load average at 35 to 47):

- 23,000 to 24,000 iterations a second once running; the first batch took 34 s while ten workers started and read the graphs.
- About 23 decision nodes an iteration, 5 of them the traverser’s (the prototype’s count; heads-up visits 46 and updates 14).
- Memory: 14.4 GB summed over processes at the peak, which counts shared pages once a process. The arrays themselves are 1.75 GB of regrets and 3.5 GB of average-strategy sums, and a checkpoint is 5.3 GB.
- After those iterations 27% of the pre-flop info sets at 100 big blinds had been touched, 6.5% of the flop’s, 2.5% of the turn’s and 1.5% of the river’s.

**Estimate.** The first heads-up champion had about 90 updates an info set (128 million iterations, 13.9 updates each, 17 million info sets). The same average here is 198 million × 90 / 5 ≈ 3.6 billion iterations: **about 43 hours at the probe’s rate**, on a Mac shared as it was that day. An idle Mac should be faster, by how much is not measured; heads-up lost a factor of two to load and another once strategies were trained, and gained some back from pruning. The run can be put to the gate at any checkpoint on the way. If two days is too long, the 100 big blind class alone is two thirds of the work, and candidate A a fifth of it.

**Settings.** A run this long keeps Pluribus’s proportions as `hu-m1` did: a linear-CFR discount every 4,000,000 iterations until 160,000,000, and pruning from 80,000,000.

**The pruning threshold**, from a probe as for P5.3 (2026-11-22). A scratch run trained 24,000,000 iterations with the schedule above on eight workers (19,175 a second at a load average near 100, 12.9 GB peak summed over processes). Its regrets were then scaled to their size later in the run and 16,000 iterations were played with pruning in every one, at several thresholds. With a linear-CFR discount every *P* iterations, an action losing *r* chips an iteration has regret *rP·D*/2 after *D* discounts, so the checkpoint holds about 12 million *r*; at iteration *T* after the last discount it is 80 million *r* plus *r*(*T* − 160 million). That gives the scales 3.3 (80 million, where pruning starts), 27 (400 million), 143 (1.8 billion, mid-run) and 293 (3.6 billion). The probe’s regrets were already larger than expected: the most negative was −9.4 million, and 1% of negative slots were below −189,000, since six-seat pots are larger and every folded hand is a loss to someone. Decision nodes visited per iteration (39.6 unpruned):

| Threshold | at 80 million | 400 million | 1.8 billion | 3.6 billion |
| --- | --- | --- | --- | --- |
| −1,000,000 | 24.8 | 12.8 | 8.7 | 8.2 |
| −10,000,000 (`hu-m1`’s) | 38.0 | 26.3 | 16.0 | 12.5 |
| −30,000,000 | 39.0 | 32.6 | 22.8 | 18.3 |
| **−60,000,000** | **39.6** | **35.9** | **27.1** | **22.7** |
| −100,000,000 | 39.6 | 38.5 | 30.0 | 25.7 |
| −300,000,000 | 39.6 | 39.6 | 36.0 | 32.3 |

`hu-m1`’s threshold cut 31% of visits at its mid-run; −60,000,000 cuts 32% at this run’s, nothing where pruning starts and 43% by the end, so it is the choice, with the floor 10% beyond it as before. The probe’s scaling assumes a losing action keeps losing at the same rate, which pruning itself stops; it sets an order of magnitude, as P5.3’s did. Its script and output are kept in `artifacts/blueprints/` (`prune_probe.py`, `prune_probe.out`).

```sh
nice -n 19 crates/target/release/mccfr-train artifacts/blueprints/6max-s1-s0 \
  --abstraction 6max-s1 --tables artifacts/tables/c200 --until 3600000000 \
  --discount-every 4000000 --discount-until 160000000 --prune-after 80000000 \
  --prune-threshold -60000000 --regret-floor -66000000 --checkpoint-every 100000000 --keep 4 --workers 8
```

The run `artifacts/blueprints/6max-s1-s0` started on 2026-11-22 from `ca7965d` with the same settings through Python's `blueprint train` (deleted at P9.3c), whose options had underscores (`--iterations`, `--discount_every` and so on); `mccfr-train` computes the same run.

### Playing at a real table

`MultiwayBlueprintPolicy` (Python's until P9.3c; now [`multiway.rs`](../crates/rivermind-core/src/multiway.rs) and [`multiway.ts`](../web/src/lib/server/bots/multiway.ts)) keeps the heads-up mapping (the pseudo-harmonic rule, remembered tokens, its own sizes from the real pot) and adds what a table needs.

- **Seats.** A real seat takes its tree seat by position: the button 0, the blinds 1 and 2, and the rest counting back from the button, so the seat before the button is always the cutoff.
- **Fewer than six dealt in.** The hand starts at the node where the tree’s first seats to act have folded: five players start after one fold, three after three. Folding in turn puts no chips in the pot, so this is the six-seat game with those hands gone. Two players are different: heads-up the button posts the small blind and acts last after the flop, which no six-seat hand does. The policy refuses a hand of two, and the site gives those hands to the heads-up champion ([below](#serving-six-seats-p57)).
- **Depth class.** By the bot’s own stack, or the largest stack against it if that is smaller: under 71 big blinds the 50 tree.
- **Seats that cannot act.** Real stacks differ, so a player can be all-in at the table while the tree, where stacks are equal, waits for it. The tree checks or calls for that seat and moves on (`passed` in the statistics).
- **A raise the graph cannot hold.** The graph may have a seat all-in, or a street’s raises spent, where the real table goes on raising. Such a raise maps to the call at that node: the raiser has at least matched the bet (`capped`).
- **Re-entering the graph.** When a street’s real actions do not fit from the node the hand reached, the bot restarts the street at the node that opens it for exactly the seats still in, with the stack-to-pot ratio closest to the real one, and replays the street. Because states are merged, such a node is very nearly where the hand is.

Six blueprints playing each other with equal stacks at the depth class never leave the graph: every decision finds its own node with no mapping, re-entry or passed seat, at six, five, four and three dealt in (`test_blueprints_playing_each_other_stay_on_the_graph`). Against two random bots, the calling station and RiverMind Easy over 3,000 hands at three to six players with stacks from 7 to 150 big blinds, every action was legal and 97 of 5,661 decisions (1.7%) found no node and checked or called. Every one came after the graph’s hand had ended while the real one went on: a raise far over the largest size had mapped to all-in and been called. Before the rule for raises the graph cannot hold it was 142 of 5,679. Tables without a bot that raises a third of the time at any size should lose far fewer, and each evaluation reports its own share.

### Evaluating a full table

`blueprint evaluate` reads the table size from the candidate’s abstraction. At six seats a **deal** is one deck played six times: the candidate sits in each seat in turn against five copies of the opponent, the button staying in seat 0, from fresh stacks. The deal’s value is the candidate’s mean winnings over the six hands, and the interval is over deals, as heads-up. Five calling stations and a sixth score exactly zero. The report adds the candidate’s result in each position. The gate is unchanged: at 100 big blinds the lower bound of the 95% interval must be above zero against a table of RiverMind Easy and against a table of calling stations, for the checkpoint and for the bundle. A replacement plays alone against five copies of the champion.

One bot against five copies of another is the only arrangement measured. It answers “does this bot win at a table of those?”, which is what a guest sitting with bots meets; it does not rank two trained bots against a mixed field.

### The first six-seat champion (2026-11-22)

`6max-s1-s0`’s first checkpoint, at 100,032,000 iterations (67 minutes on eight workers at 24,770 a second, with half the pre-flop info sets and a tenth of the river’s touched), passed the gate as checkpoint and as served bundle and was promoted as **`6max-s1-s0-100m`** ([checkpoint report](evaluations/6max-s1-s0-100m.md), [served](evaluations/6max-s1-s0-100m-served.md), [registry](models.md)). Over 20,000 deals a matchup (120,000 hands), at `6d93580`, the served bundle won +21.14 big blinds per 100 hands (+15.46 to +26.83) against a table of five RiverMind Easy and +510.84 (+452.95 to +568.73) against five calling stations, at 100 big blinds; the checkpoint’s results differ from the bundle’s by under 2 big blinds per 100 everywhere. The two evaluations took 301 s and 248 s on four workers beside the training run.

What the numbers say about this early blueprint: against RiverMind Easy it loses in the small blind (−13.5) and wins most on the button (+65.8), and it wins at 40 and 150 big blinds too (+12.5 and +26.3). Its own info set had trained data in 99.9% of its decisions against Easy, which folds most hands, but only 75.9% against five calling stations, whose pots go to the river five or six handed, where a tenth of the info sets had been reached; the rest borrowed the nearest bucket or checked and called. Later checkpoints are put to the gate as replacements: they must also beat five copies of this one. The code that serves a six-seat champion ([below](#serving-six-seats-p57)) was built and tested against this one; it was not deployed with it, by the owner's decision to go live with six seats only once the run's final checkpoint has been through the gate.

### Later checkpoints at the gate

**`6max-s1-s0-1000m`** (2026-11-23), the run's checkpoint at exactly 1 billion iterations (8.7 hours on eight workers, 31,700 iterations a second by then, with this Mac quieter), was put to the gate as a replacement over 20,000 deals a matchup at `99c0a23` and **promoted**, replacing `6max-s1-s0-100m`: as served it won +16.37 big blinds per 100 hands (+8.78 to +23.96) at a table of five copies of the champion, +18.08 (+12.66 to +23.51) against five RiverMind Easy and +567.65 against five calling stations, at 100 big blinds; the checkpoint's results were within 0.6 of the bundle's ([checkpoint report](evaluations/6max-s1-s0-1000m.md), [served](evaluations/6max-s1-s0-1000m-served.md)). Against Easy it is a little below the 100 million checkpoint's +21.14, inside both intervals; against five calling stations it wins more (+567.65 against +510.84), against random less (+558.02 against +669.38) and against the min-bet probe the same (+355.06 against +354.63); the gate measures play against these opponents, not exploitability, and head to head it beats the earlier champion. As served it had trained data in 99.9% of its decisions against Easy and 80.5% against the calling stations (75.9% at 100 million). By position against Easy: button +63.4, cutoff +20.0, hijack +19.7, UTG +10.1, big blind +2.5, small blind −7.3, where the 100 million checkpoint lost 13.5 in the small blind. The long parity run on its bundle (`--multiway-decisions 20000`) was identical for 20,001 blueprint decisions and 20,003 Medium decisions. It was copied to ubuntu-vm the same day (all 15 files matching the registry), since a deploy checks every registered champion. Its Medium is not recorded, so until the final champion's is, a server built from this registry plays Medium at two seats only.

**`6max-s1-s0-3600m`** (2026-11-23), the run's final checkpoint at 3.6 billion iterations, is **the six-seat champion**. The run finished at 20:19 on 2026-11-23 after 26 hours on eight workers (38,100 iterations a second at the end, with this Mac quiet; 17.7 GB peak summed over processes). Its checkpoint was evaluated at `e9562af` with a clean tree, over 20,000 deals a matchup, in 172 s on every core. It was put to the gate as a replacement of `6max-s1-s0-1000m` and **promoted** (`6ad4fcb`). As served it won, at 100 big blinds:

- **+7.35** (+2.34 to +12.37) at a table of five copies of the champion.
- **+20.30** (+15.02 to +25.59) against five RiverMind Easy.
- **+596.27** against five calling stations.

The checkpoint's results were within 0.1 of the bundle's ([checkpoint report](evaluations/6max-s1-s0-3600m.md), [served](evaluations/6max-s1-s0-3600m-served.md)).

Against Easy it beats the 1 billion checkpoint's +18.08, though inside both intervals. It also wins more against the calling stations (+596.27 against +567.65) and less against random (+514.65 against +558.02). Against Easy it wins at 40 and 150 big blinds too (+14.60 and +27.60).

As served it had trained data in 99.9% of its decisions against Easy, and in 82.6% against the calling stations (80.5% at 1 billion). By position against Easy:

| Button | Cutoff | UTG | Hijack | Big blind | Small blind |
| --- | --- | --- | --- | --- | --- |
| +68.2 | +24.5 | +14.9 | +14.7 | +7.1 | −7.5 |

The long parity run on its bundle (`--multiway-decisions 20000`) was identical for 20,002 blueprint decisions and 20,005 Medium decisions. It was copied to ubuntu-vm the same evening. The 15 files the registry records all match there, and the bundle's `manifest.json` is byte for byte this Mac's. Its Medium is recorded ([below](#difficulty-levels-p57)), so the site's Medium plays six seats with it.

### Serving bundles for a graph

A multiway bundle is **format 2**. Its `strategy.u8` and card-table arrays are as before. Its `trees.json` stores each graph in columns, since a list per node would make Node hold a million small arrays: `player`, `street`, `offset`, `contribution` and `live` (a bit mask of seats) a node; `children` as one flat list, each node’s run following the last, with its length the size of the node’s token set; `tokens` and `measure` as indexes into `token_sets` (6 of them) and `measure_sets` (about 2,000); `spr`; the nodes that open each street; and the terminals’ kind, chips each, pot and seats. A reader rebuilds the graph’s SHA-256 from those columns alone, which `test_a_six_seat_bundle_is_format_two_and_plays` does.

**In TypeScript (P5.7).** [`loadBundle`](../web/src/lib/server/bots/bundle.ts) reads format 2 into typed arrays and checks each graph’s recomputed SHA-256 against the manifest, and [`MultiwayBlueprintPolicy`](../web/src/lib/server/bots/multiway.ts) is a port of the Python policy. [`compileGraph`](../web/src/lib/server/bots/tree.ts) compiles the graphs from the TypeScript engine, in 2.4 s and 5.8 s, to the same SHA-256s as Python: the two engines agree on every betting state of the six-seat game. `pnpm bots:parity` plays a format 2 bundle in both languages at tables of three to six with the blueprint in one or more seats, at random stacks and blinds, and RiverMind Medium made from it the same way; without `--multiway-bundle` it uses a synthetic bundle of the 50 big blind graph. On 2026-11-22, over 20,005 decisions in 4,357 hands, the probabilities, statistics and hand records were identical (`--multiway-decisions 20000`; 179 decisions lost, 0.9%).

### Serving six seats (P5.7)

The Node server loads the registry's six-seat champion beside the heads-up one ([CONTRIBUTING](../CONTRIBUTING.md#six-seats-p57)). RiverMind Hard is then one bot at every table size it has a model for, and each table's policy chooses the model by the players dealt in when a hand starts:

- **Two dealt in** go to the heads-up champion, at any table: heads-up is its own game, and the six-seat policy refuses it. A six-seat table where four have left plays heads-up against the heads-up champion.
- **Three to six dealt in** go to the six-seat champion.
- **Tables of three to five seats** are offered, not only six. The six-seat policy plays a hand of four as the six-seat game in which the first two seats to act have folded, and that is the same game exactly: folding in turn puts no chips in the pot, so the four players face the same pot, stacks and options. Such hands already come up at a six-seat table whenever seats are empty, so a smaller table asks nothing of the bot that a six-seat table does not. What differs is the card removal of the folded seats, which the six-seat game has and a four-seat table does not, and which a blueprint with bucketed cards hardly sees. The evaluation is at full six-seat tables, and `/bots` says so; `blueprint evaluate --seats N` measures the six-seat bot at a smaller table. The final champion's results at three, four and five seats are in the table below.
- **Medium** plays six seats only where the six-seat champion's own Medium is recorded, and both formats' Medium then mix a hand at a time as heads-up's does. Without a recorded six-seat Medium it stays at two seats.
- **Seven to nine dealt in** go to the nine-seat model, which plays on the six-seat champion it was trained on ([nine seats as built](#nine-seats-as-built-option-1-9max-o1)). Without a registered nine-seat model built on the served six-seat champion, the bots play at most six seats.

`GET /api/config` lists each trained bot with every table size it plays and, in `champions`, each model with its sizes; `champion` stays the heads-up model, as pages from before read it.

**At smaller tables** (2026-11-23): the champion `6max-s1-s0-3600m`'s served bundle with `--seats 3`, `4` and `5`. Each ran 20,000 duplicate deals at `6ad4fcb`, with the candidate once in every seat against copies of the opponent, at 100 big blinds. These reports have no format, so they are never put to the gate. They show the six-seat bot winning at every size the site offers it:

| Seats | Against RiverMind Easy | Against calling stations | Trained data (Easy, calling) | Reports |
| --- | --- | --- | --- | --- |
| 3 | +24.00 (+17.43 to +30.58) | +282.84 (+263.29 to +302.38) | 100.0%, 100.0% | [at 3](evaluations/6max-s1-s0-3600m-at-3.md) |
| 4 | +32.91 (+26.54 to +39.28) | +788.36 (+752.07 to +824.64) | 99.9%, 100.0% | [at 4](evaluations/6max-s1-s0-3600m-at-4.md) |
| 5 | +22.82 (+17.20 to +28.44) | +807.22 (+751.47 to +862.97) | 99.9%, 92.8% | [at 5](evaluations/6max-s1-s0-3600m-at-5.md) |
| 6 | +20.30 (+15.02 to +25.59) | +596.27 (+540.14 to +652.41) | 99.9%, 82.6% | [served](evaluations/6max-s1-s0-3600m-served.md) |

The rows are not comparable as a strength order, since each table size is its own game with its own opponents. Trained data rises as seats fall because a smaller table is the six-seat game with its early seats folded, and those lines were trained most.

**Decision time and memory on ubuntu-vm** (2026-11-22, `pnpm bots:bench` with both champions' bundles from `/srv/rivermind-poker/models/champions`, in a transient unit with the web unit's sandbox; 8 CPUs, 15 GB, load average 0.3): the six-seat champion `6max-s1-s0-100m` loaded in 2.1 s and over 20,004 decisions at tables of three to six took 0.005 ms at the median, 0.015 to 0.016 ms at p95, 0.039 ms at p99 and 0.85 ms at most; the heads-up champion beside it 0.009 ms at p95. Both bundles held together are 1,351 MB of array buffers and 1.6 GB resident; the unit's memory peaked at 1.5 GB with room, and sat at the 2 GB `MemoryHigh` when held to it. So the web unit's limits went from 2 GB and 3 GB to 3 GB and 4 GB, by the owner's decision that they may be raised or removed as needed (the host has 15 GB, 11 GB of it available). The 6-max bundle is 873 MB: 438 MB of strategy, 400 MB of card tables and the graphs.

The same check was repeated with the final champion `6max-s1-s0-3600m` on 2026-11-23, under the web unit's new limits of 3 GB and 4 GB (load average 0.9):

- **The six-seat champion** loaded in 1.8 s. Over 20,000 decisions at tables of three to six, it took 0.005 ms at the median, 0.012 ms at p95, 0.033 ms at p99 and 0.74 ms at most.
- **The heads-up champion** took 0.009 ms at p95.
- **Memory:** 1,351 MB of array buffers and 1,661 MB resident. The unit's peak, page cache included, was 1.9 GB, under the 3 GB `MemoryHigh`.

### Nine seats

`6max-s1`’s sizes will not stretch to it, which is why nine seats is option 1 below, built on the six-seat champion. The merged graph grows by a factor of four to five a seat at 100 big blinds: 3,762 states at three seats, 28,964 at four, 152,981 at five and 654,597 at six. At seven seats it is 2,417,164: 479 million info sets with 200 buckets and 11.7 GB of training tables for the 100 big blind class alone, more than both of six seats’ classes together (one process, 148 s). The factor falls as seats are added (7.7, 5.3, 4.3, 3.7), and if it keeps falling that way nine seats is on the order of 20 to 25 million states: four to five billion info sets, over 100 GB of tables and a run some twenty-five times the six-seat one. That does not fit this Mac’s 32 GB, whatever the patience (Q-5).

So the nine-seat design has a real choice to make, and it is not made here. The options to weigh, each with a measurement to take first: (1) play the last six positions of a nine-seat hand on the six-seat blueprint, which is exact once the first three seats have folded, and train only a small pre-flop strategy for those three seats; (2) a coarser nine-seat graph of its own, with candidate A’s sizes and 50 buckets a street, which is about a tenth of the tables above and still far more than six seats; (3) merge further, treating seats that have only called as interchangeable. The first is the cheapest and reuses a champion that will already have passed its gate; its cost is every hand in which an early seat stays in.

**Recommended: option 1** (2026-11-22; the owner approved it on 2026-11-24, and it is built: [below](#nine-seats-as-built-option-1-9max-o1)). Its measurement is how often an early seat stays in, and what the hand looks like when one does. A throwaway probe (`nine_probe.py`, not kept) played 10,000 hands at 100 big blinds each way:

| | First seat to act folds | First three to act all fold | Flops with more than six players |
| --- | --- | --- | --- |
| `6max-s1-s0-100m` against itself, six seats | 86.5% | 45.9% (UTG, hijack and cutoff) | none (53% of hands see a flop two-handed, 12% three-handed, 0.5% four-handed) |
| RiverMind Easy against itself, nine seats | | 84.6% (UTG to UTG+2) | none |

At nine seats each of the first three faces more players behind it than a six-seat UTG does, so each should fold at least as often as 86.5%: if they fold independently, all three fold in at least 0.865³ ≈ 65% of hands, and option 1 then plays the rest of the hand on the six-seat blueprint exactly. In the other hands, the measurement says the flop is still small (never more than six, nearly always two or three), so the six-seat graph's flop nodes for the seats still in, which the policy already re-enters by its live-seat mask, cover them. What option 1 then has to learn is small: the pre-flop decisions of the three early seats (169 hand classes over a few dozen betting states), trained by MCCFR on a nine-seat pre-flop walk whose later seats and post-flop play are the six-seat champion, fixed. That is minutes to hours of training, not the weeks and hundreds of gigabytes of options 2 and 3, and it serves no new large bundle (the six-seat one plus a small pre-flop table). Its costs: early seats that enter are played post-flop by a blueprint that never saw nine-seat ranges, and the walk's later seats do not adapt to the early seats' new strategy (so it is a best response to a fixed six-seat field, not an equilibrium). Both are measurable with the nine-seat harness against five-plus-three copies of RiverMind Easy and of itself. To redo the measurement on a later champion, play its bundle against itself at six seats and count first-to-act folds and flop sizes.

Option 2 (a coarser nine-seat graph) and option 3 (merging callers) both need a new abstraction measured first and a run well beyond this Mac (Q-5); neither is recommended before option 1 has been tried and measured.

### Nine seats as built: option 1 (`9max-o1`)

The owner approved option 1 on 2026-11-24. The model was `nine.py` in Python (deleted at P9.3c) and is [`multiway.rs`](../crates/rivermind-core/src/multiway.rs) and [`nine.rs`](../crates/rivermind-core/src/nine.rs) in Rust and [`nine.ts`](../web/src/lib/server/bots/nine.ts) on the site, and it plays on the six-seat champion's served bundle.

**Who plays what.** At a table of seven to nine dealt in, the first `k − 6` players to act before the flop are the **early seats**: under the gun to UTG+2 at nine, under the gun alone at seven.

- **An early seat's first decision** comes from the **early table**. It has a row for each depth class (50 or 100 big blinds, chosen as the six-seat policy chooses), players dealt in, early position, and what the early seats before it did (fold, call, raise or all-in). Each row has weights over fold, call, the abstraction's raise and all-in for each of the 169 pre-flop hand classes. That is 54 rows, 36,504 weights, 36 KB.
- **Every other decision** is the six-seat policy's. The players are placed on the graph's seats in their order of play: the early players who put chips in first, then the later ones, with the blinds on the blinds. The graph has room for four players besides the blinds. When more are in, a later player who folded without putting chips in makes way, or failing that one still to act. A graph seat nobody is placed on folds at its turn. After the flop the players still in re-enter the graph by who is in and the stack-to-pot ratio, as at a six-seat table.
- **When no placement fits** (five or more players in besides the blinds) or the mapping finds no node, the decision is RiverMind Easy's (`_lost`, `lost` in TypeScript). The first gate evaluation at `5de896f` measured why: against eight calling stations, who all limp, 85% of the model's decisions found no room on the graph. It then checked and called as the six-seat policy does when lost, so in its later seats it broke even at every stack depth (+0.73 on the button). The six-seat policy keeps checking or calling, which it needs in fewer than one decision in a thousand.
- **When every early seat folds**, the hand is the six-seat game among the last six, node for node: `test_a_nine_seat_hand_whose_early_seats_fold_is_the_six_seat_hand` replays 40 hands each way and finds every decision at the same graph node.

**Training** (`blueprint nine-train`, in Rust since P9.3c: `crates/rivermind-core/src/nine.rs`). Monte Carlo CFR over the early seats' first decisions alone:

1. **A deal:** a depth class, a table size, an early position and a hand class, drawn uniformly so every class gets the same share of the work, then a deck.
2. **Before the traverser:** the earlier early seats play the current strategy.
3. **The traverser's choices:** each is valued by playing the hand out with the nine-seat policy, the six-seat champion everywhere and the current table for the later early seats, on the same deck and the same random draws for every choice. A fold is worth 0.

The run is batches of 16 chunks of 125 deals from one current strategy, so its files are a function of its settings and the six-seat bundle, whatever the worker count (checked with one worker and four). The rest of the table never adapts to the early seats, so the table is the early seats' answer to a fixed six-seat field, not an equilibrium.

**What the first run found, and what changed** (2026-11-24). A first run of 3 million deals with the textbook settings produced a table whose under-the-gun seat folded only 46.5% of hands at nine seats and went all-in with 22%, though trash still folded 85 to 90%. Measured directly, the six-seat field answers an early all-in sensibly when the other early seats fold: it folds 91% of the time, and jacks under the gun win +0.97 big blinds by shoving. Two settings made the table wrong:

- **The uniform start.** Regret matching plays uniformly where no regret is positive, so every early seat began by entering three hands in four, and a quarter of those all-in. The play-outs filled with multiway raised and all-in pots the six-seat field has rarely met: after an under-the-gun limp, 68% of hands saw an all-in and 13% of the field's decisions lost their place on the graph. The table now folds where no regret is positive, so training starts at the six-seat game exactly and leaves it only for a hand whose own values say so.
- **Regret matching plus.** Flooring each info set's sampled regrets at zero after every batch is sound when a batch's regret is an expectation, but here it is one sample. A trash shove wins the blinds nine times in ten and loses about 100 big blinds the tenth, about −4 on average. The floor turns each loss into a reset to zero, so a few small wins make the shove positive again and it is played. Regrets are now summed as sampled, which is unbiased. A sum then takes a few thousand visits to outgrow its noise (a mean of −4 against a spread near 100), so the run is ten times longer and batch *b* counts *b*² in the average.

### The first nine-seat champion (2026-11-24)

**Training.** `artifacts/nine/9max-o1-s0`, trained from `233b9c6` with a clean tree on the six-seat champion `6max-s1-s0-3600m`'s served bundle: 15,000 batches of 16 chunks of 125 deals, 30,000,000 deals and 88,146,482 play-outs, in 6,756 s (1 h 53 min) on ten workers. The discarded first run (3 million deals with the settings above) took 766 s. **Compute for nine seats:** those two runs and the evaluations below. No new card tables and no new graph: the model adds a 36 KB early table to the six-seat bundle.

**At the gate.** Evaluated as checkpoint and as served bundle over 20,000 duplicate deals a matchup at `ba1bba9`, each deal played nine times with the candidate once in every seat against eight copies of its opponent, and **promoted as `9max-o1-s0`** (`e5e7353`). As served, at 100 big blinds, it won +6.48 (+2.16 to +10.81) against eight RiverMind Easy and +1,254.71 (+1,207.46 to +1,301.95) against eight calling stations; +123.13 against random and +420.82 against the min-bet probe; and against Easy at 40 and 150 big blinds +7.43 and +12.25 ([checkpoint](evaluations/9max-o1-s0.md), [served](evaluations/9max-o1-s0-served.md)). The registry records that it builds on `6max-s1-s0-3600m`. `blueprint champions --verify artifacts/models` passes. The long nine-seat parity run (`pnpm bots:parity -- --multiway-bundle ../artifacts/models/6max-s1-s0-3600m/bundle --nine-model ../artifacts/models/9max-o1-s0/bundle --nine-decisions 20000`) was identical on 2026-11-24: 20,004 nine-seat decisions in 3,679 hands and 20,001 Medium decisions in 4,513 hands.

**Its Medium** ([report](evaluations/9max-o1-s0-medium.md)) was made from the model's served bundle, evaluated over 20,000 deals a matchup at `e5e7353` with a clean tree, and recorded with `blueprint level` on 2026-11-24. RiverMind Easy's own nine-seat results were measured for this table alone, with `run_matchup` and RiverMind Easy as the candidate on the same seed and deals (they are in no report):

| Against eight, at 100 bb | RiverMind Easy | Medium (95% interval) | Hard (served) | Halfway |
| --- | --- | --- | --- | --- |
| RiverMind Easy | 0 | +4.78 (+1.49 to +8.07) | +6.48 | +3.24 |
| Calling station | +938.28 | +1,125.80 (+1,082.70 to +1,168.91) | +1,254.71 | +1,096.50 |
| Random | +97.35 | +101.49 (+78.43 to +124.55) | +123.13 | +110.24 |
| Min-bet probe | +215.85 | +331.55 (+301.41 to +361.70) | +420.82 | +318.34 |
| RiverMind Hard | −4.82 | −3.12 (−9.61 to +3.38) | 0 | −2.41 |

Medium's interval holds halfway against all five opponents. It also won against Easy at 40 and 150 big blinds (+5.18 and +7.51) and against the calling stations (+503.23 and +1,530.68).

**What the numbers say about option 1.** The model's margin over RiverMind Easy is smaller than the six-seat champion's at six seats (+6.48 against +20.30 bb/100), and the two are different games, so this measures no loss of strength. Its known limits are the ones above: the early seats' table answers a fixed six-seat field rather than being an equilibrium, and the six-seat graph has room for four players besides the blinds. Against eight calling stations, who all limp, only 26% of its decisions found trained data, and most of the rest found no room on the graph and were RiverMind Easy's (`lost`). Against the opponents the site seats it with, RiverMind Easy and itself, 99.8 to 99.9% of its decisions had trained data.

**Decision time and memory on ubuntu-vm** (2026-11-24, `pnpm bots:bench -- --bundle hu-m1-s0-1024m --bundle 6max-s1-s0-3600m --nine 9max-o1-s0` from `aa7f15c`'s sources, every model from `/srv/rivermind-poker/models/champions`, in a transient unit with the web unit's sandbox and its limits of 3 GB and 4 GB; 8 CPUs, load average 0.2). The table's thinking delay (`RIVERMIND_BOT_DELAY`, 0.6 s) is not part of these times:

| Format | Decisions | p50 | p95 | p99 | Max |
| --- | --- | --- | --- | --- | --- |
| Heads-up (`hu-m1-s0-1024m`) | 20,003 | 0.005 ms | 0.009 ms | 0.022 ms | 2.3 ms |
| Three to six dealt in (`6max-s1-s0-3600m`) | 20,000 | 0.005 ms | 0.012 ms | 0.033 ms | 0.77 ms |
| Seven to nine dealt in (`9max-o1-s0`) | 20,001 | 0.007 ms | 0.019 ms | 0.046 ms | 1.1 ms |

Every format is four orders of magnitude inside the 200 ms budget. With all three held, as the server holds them, the process had 1,351 MB of array buffers and 1,612 MB resident: the nine-seat model adds nothing measurable to the six-seat bundle it plays on. The unit's peak, page cache included, was 2.6 GB, under the 3 GB `MemoryHigh` and the 4 GB `MemoryMax`. The live web unit, serving heads-up and six seats since 2026-11-24 02:03 UTC, peaked at 1.6 GB.

### Nine seats against the fixed Easy (P6A.12, 2026-12-01)

**Where the nine-seat model lost.** Played again as served against eight RiverMind Easy from `5ab263e`, over the same 20,000 deals at 100 big blinds, `9max-o1-s0` won −4.72 (−9.57 to +0.13). Its later seats did exactly as before (button +35.58, cutoff +17.86, hijack +13.34, lojack +16.72, against +36.87, +17.96, +13.16 and +16.91), and only 10 of its 227,446 decisions were Easy's fallback. The whole loss was in the three early seats: under the gun −18.86, UTG+1 −34.82 and UTG+2 −25.82, against +14.33, +7.62 and −3.98 before. Split by the early table's choice over 4,000 deals, the early seats' all-ins lost 2.9 to 5.4 big blinds each, 44 bb/100 of the three seats' results together, and they were 2 to 6% of their hands: the six-seat field folds to an early all-in nine times in ten, and the fixed Easy calls one with every hand it would raise. The early seats folded 79.5 to 89.4% of hands, against the six-seat champion's first seat's 86.5%, and under the gun at nine seats went all-in with 5.5% of hands at 100 big blinds.

**The change.** `blueprint nine-train --easy SHARE` plays that share of deals against a table of RiverMind Easy, every seat but the traverser, instead of the six-seat field, from a random draw of its own, so a run without it is byte for byte the run it was (checked against the old trainer on a synthetic bundle). Training on both fields answers the one that folds to an early all-in and the one that calls it.

**The run.** `artifacts/nine/9max-o1-e50-s0`, from `7b1cc30` on `6max-s1-s0-3600m`'s served bundle, with `--easy 0.5` and the first run's other settings (15,000 batches of 16 chunks of 125 deals, seed 0): 30,000,000 deals and 89,583,144 play-outs in 7,946 s on ten workers at `nice -n 19`, beside other sessions' work. Its early seats almost never go all-in (0 to 2.3% of hands) and raise more instead; they fold 76.2 to 83.2% of hands.

**At the gate** ([checkpoint](evaluations/9max-o1-e50-s0.md), [served](evaluations/9max-o1-e50-s0-served.md), at `a68e30e`, 20,000 deals a matchup). As served it won +9.13 (+4.61 to +13.64) against eight RiverMind Easy, with its early seats at +17.58, +13.59 and +13.93 and every later seat as before; +1,219.28 against the calling stations; +6.73 and +16.14 against Easy at 40 and 150 big blinds, and +352.15 against the shove probe. Against eight copies of the champion it won +0.22 (−7.38 to +7.81), **inconclusive**, so `blueprint promote` recorded it and left `9max-o1-s0` the champion. That was to be expected: the two differ only in the early seats' first decision, and the champion's table is the better answer to a field of the six-seat champion, which is what eight copies of it are. More deals would not change the point estimate. Whether to replace a champion that no longer beats Easy with one that does but is even with it head to head is a change to the gate, so it is the owner's (Q-20). Until then the bots page and the app say that the nine-seat model, at seven to nine seats, no longer beats RiverMind Easy.

**Its LBR, and the owner's decision** (2026-12-01). The owner answered Q-20 yes (D-30), passing over the gate's head-to-head rule. Since the run was put to the gate, P9.1 added the LBR rule, which `9max-o1-s0` now has a recorded LBR for. Measured the same way ([report](evaluations/9max-o1-e50-s0-lbr.md), at `977251f`, 100,000 deals, 567 s), LBR wins **+56.53 bb/100 (+54.31 to +58.76)** against `9max-o1-e50-s0` as served, against the champion's +50.68 (+48.46 to +52.90): its whole interval lies above the champion's, so the LBR rule **fails**. The extra comes from the early seats that the two tables decide: UTG+1 +47.79 against +23.76, UTG+2 +48.35 against +36.23, and the big blind, which faces their opens, +151.17 against +139.57; every other seat is within a few big blinds. The run enters more hands from the early seats, which beats Easy, and LBR finds those hands easier to exploit heads-up. `blueprint override` (the owner's promotion of a run that was inconclusive against the champion alone) refuses a run that fails the LBR rule unless the owner waives it too. Told both figures, the owner did (D-30, extended the same day): `9max-o1-e50-s0` is the nine-seat champion, promoted with `--waive-lbr`, and the registry, `docs/models.md` and the bots page say that it is about 6 bb/100 easier to exploit by LBR than the model it replaced. Its Medium ([report](evaluations/9max-o1-e50-s0-medium.md)) beats Easy, +4.38 (+0.96 to +7.80), and is even with its own Hard, +0.06 (−5.58 to +5.70).

## Stronger bots (Phase 9)

Research done on 2026-11-28 for [Phase 9](../BUILD.md#phase-9--much-stronger-bots-after-10), the phase after 1.0 that makes the bots much stronger. It says where the bots stand, what the field has shown works, and why the phase comes in its order.

**Where the bots stand.** Every champion is a blueprint alone, an MCCFR average strategy played with no search. Each was measured against RiverMind Easy, the calling station, random, the min-bet probe and earlier champions, and nothing else. There is no measure of exploitability and no result against an outside bot.

- **Heads-up** (`hu-m1`) has 1,000 buckets a street and a medium tree. Training has plateaued at this abstraction: 1.28 billion iterations was +0.72 bb/100 (−4.01 to +5.44) over 1.024 billion.
- **Six seats** (`6max-s1`) have 200 buckets, one ¾-pot bet after the flop, a pot-sized raise and then all-in. Its merged graph forgets who raised.
- **Nine seats** reuse the six-seat bundle with a small table for the first seats' first decision, and RiverMind Easy plays the hands that fit neither.
- **Medium** plays each hand as Hard or as Easy, at even odds.
- **The trainer** was Python on this Mac's ten cores when this was written; it is Rust since P9.3b and P9.3c, about 15 to 28 times faster. Pluribus's blueprint took 12,400 core-hours in C++.

**What the field has shown.**

- **Abstraction bots without search are far from equilibrium.** Local best response (LBR) is a cheap lower bound on exploitability. With it, the best bots of the 2016 computer poker competition proved exploitable by several big blinds a hand, some of them by more than folding every hand would lose, though they differed from each other by tiny fractions of a blind. The paper put more of the error down to card abstraction than to betting abstraction (Lisý and Bowling, 2017).
- **Search is what closes the gap, and it needs little compute.** Depth-limited solving with continuation strategies at the leaves let Modicum, on a 4-core CPU with 16 GB of memory, beat Slumbot, which had taken about 250,000 core-hours and 2 TB of memory to compute. Its blueprint alone lost to Slumbot (Brown, Sandholm and Amos, 2018). Libratus's nested, safe subgame solving answers off-tree bets at the size they were made, which removes the translation leak that action mapping leaves (Brown and Sandholm, 2017). Pluribus used depth-limited search at six seats over a 200-bucket blueprint (Brown and Sandholm, 2019).
- **Learned values go further.** ReBeL (Brown et al., 2020) and Student of Games (Schmid et al., 2023) combine self-play learning with search over public belief states. Student of Games beat Slumbot2019, which was then the strongest openly available heads-up agent. Both take far more compute than a blueprint, so for this project they are a stretch, kept only if they win.
- **Training schemes.** Discounted CFR and predictive CFR+ converge faster than CFR+ when the game is traversed in full. Under sampling, linear CFR does well where CFR+ and DCFR do poorly (Brown and Sandholm, 2019, "Solving imperfect-information games via discounted regret minimization"; Farina, Kroer and Sandholm, 2021). The trainer already uses linear CFR, so its speed and the abstraction are the levers, not the update rule.
- **Card abstraction.** Potential-aware buckets, which cluster histograms over the next street's buckets by earth mover's distance, beat distribution-aware ones like today's in the published comparisons (Ganzfried and Sandholm, 2014).
- **Measuring with fewer hands.** AIVAT is an unbiased variance-reduction estimator for poker matches (Burch et al., 2018). The GTO Wizard Benchmark reports it cuts the standard deviation threefold, about ten times fewer hands for the same interval.
- **Outside benchmarks.** Slumbot, the 2018 competition champion, has a public API. The GTO Wizard Benchmark (Solinas et al., 2026) is a public heads-up API with AIVAT built in. Its opponent beat Slumbot by 19.4 ± 4.1 bb/100 over 150,000 hands, and the paper puts strong professionals' win rates around 5 bb/100. It plays 200 big blind stacks, a minimum of 2,500 hands to rank and at most 100,000 a month. Published results against Slumbot run from about +4 to +19 bb/100 for the agents listed. They mix hand counts, stack depths and variance reduction, so they compare only roughly.
- **Human-like levels.** KL-regularized search toward a model of human play (piKL) gave agents that were both stronger and more human-like in chess, Go, Diplomacy and Hanabi, with a variant for imperfect information (Jacob et al., 2022). The regularization's weight works as a skill dial (Hu et al., 2022). No poker application was found, so for Easy and Medium this is a design to try and measure, not a known result.
- **Open-source code to learn from.** `robopoker` (Rust, MIT) describes MCCFR, optimal-transport abstraction and safe, depth-limited subgame solving for no-limit hold'em. `postflop-solver` (Rust, AGPL-3.0, development suspended in 2023) is a DCFR post-flop solver with no abstraction. Neither has been checked for quality. Any code taken from either has its license recorded (AGENTS.md section 12), and AGPL code stays out of anything the site serves unless its terms are met.

**Why this order.** Measurement comes first (P9.1, P9.2), so that every later change is judged by exploitability and an outside opponent, not by beating Easy. A Rust trainer (P9.3) comes next, because Python's speed limits every abstraction worth training, and at heads-up training has already plateaued. Finer abstractions (P9.4) give search a better blueprint to start from. Search (P5.8, P9.5) is the largest expected gain, and the published results reach it on modest hardware, which fits serving on ubuntu-vm. Easy and Medium (P9.7, P9.8) come last, because the best way to make good weaker players is from a strong searching bot pulled toward how people actually play.

## Measuring exploitability and luck (P9.1)

### Local best response

`blueprint lbr` ([`lbr.rs`](../crates/rivermind-core/src/lbr.rs), in Rust since P9.3c) plays a local best response (LBR; Lisý and Bowling, 2017) against a heads-up serving bundle, in duplicate: each deal is played twice, LBR on the button and in the big blind. LBR never sees the policy's cards. It keeps a weight for each of the 1,326 pairs the policy might hold, even over what its own cards and the board leave, and multiplies it by the probability the policy's info set gives each action the policy takes. At its own decisions it chooses among fold, check or call, raises of half and the whole called pot, and all-in, before the flop as after it. Each choice is valued by its equity against the range if the hand were then checked or called down, and a raise by the share of the range that folds to it (read from the policy's strategy) plus its equity against the rest. Lisý and Bowling valued a raise by its equity against the whole range; against a policy that folds its weak hands that overrates raising, so this LBR is a little stronger than theirs. Whatever LBR plays, it is a strategy that sees only its own cards and the public actions, so what it wins is a lower bound on what a best response would win: the policy is at least that exploitable.

```sh
crates/target/release/blueprint lbr artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-lbr --deals 200000
```

- **Equity** is exact on the flop (all 1,081 runouts), turn and river, and from 1,000 random boards before the flop (`--samples`), drawn as NumPy's `Generator.choice` draws them. `evaluator::Ranker` ranks a seven-card hand in one table lookup, with the engine's evaluator's values (a flush by its suit's rank mask, anything else by its rank multiset), and an exact board's showdowns are kept for the hand's later decisions on that street.
- **Known advantage.** LBR reads the node the policy is at after the policy's own random mapping of off-tree sizes (`policy.py`), so it knows how its own bets were read, which a strict LBR would average over. That is information about the policy's coin flips, never its cards; it is recorded in every report.
- **Correctness.** On Leduc hold'em `lbr.rs`'s tests compute the exact best response against 12 random policies in both seats: LBR wins against every one and never more than the best response (Python's test, now deleted, found 1.40 to 5.08 chips a hand against 2.66 to 5.09). Against a policy that only checks or calls, LBR equals the best response.

**The heads-up champion (2026-12-01).** Against the served bundle of `hu-m1-s0-1024m`, over 200,000 deals (400,000 hands, 20 minutes on nine workers), LBR won **+126.52 big blinds per 100 hands (+120.41 to +132.63)**, 1,265 milli-big-blinds a hand ([report](evaluations/hu-m1-s0-1024m-lbr.md)): +101 on the button and +152 in the big blind. Folding every hand loses 750, so, as Lisý and Bowling found of the 2016 competition's bots, the blueprint alone is more exploitable than folding. LBR raises before the flop in nearly every hand (420,924 pre-flop raises in 400,000 hands). On the button that is to two big blinds, half the called pot, a size the tree does not have: the policy maps every open below its smallest, 2.5 big blinds, onto it and answers as if it were that. How much of LBR's win comes through that translation leak, which P5.8's search is meant to close by solving an off-tree bet at the size it was made, this report does not separate. Against the earlier champion `hu-m1-s0-128m`, over 100,000 deals, LBR won +111.89 (+103.25 to +120.53, [report](evaluations/hu-m1-s0-128m-lbr.md)): 896 million more iterations, worth +21 head to head, left the blueprint no less exploitable by LBR, and if anything more. Head-to-head results and exploitability measure different things, which is why the raised gate asks for both.

**In the registry and the gate.** `blueprint record-lbr <report.json>` records an LBR report against the model it measured, found by its files, and [docs/models.md](models.md) shows it with the champion; the registry's tests replay every entry. When a format's champion has a recorded LBR of its served bundle, `blueprint promote` needs the replacement's served bundle measured the same way (`--lbr`): the same raises, samples, stacks, blinds and seats, any deals and seed. It passes when its LBR is at most the upper end of the champion's 95% interval, fails when its whole interval lies above that, and is inconclusive otherwise; the report is recorded with the decision whatever it shows. `crates/target/release/blueprint gate --lbr <report> --incumbent-lbr <report>` applies the same rule without recording. Every current champion's LBR was recorded on 2026-12-01, so from now on a replacement at any format is held to it.

### Six and nine seats: LBR from heads-up

A best response at a table of more than two is a strategy for one seat while the others keep theirs, and LBR's equity calculation needs a single opponent range. So at six and nine seats `blueprint lbr` sits LBR in one seat beside copies of the model, and LBR plays **the model's own strategy until every opponent but one has folded**, then the local best response against that opponent from there to the end of the hand. It keeps a range for every opponent from the deal, multiplied at each of that opponent's decisions by the model's probability of the action taken (the nine-seat early table by preflop class, the six-seat graph by bucket), without the card removal of the other opponents' hands. A decision the nine-seat model hands to RiverMind Easy leaves that opponent's range as it was. Each deal is played once with LBR in every seat, the button at seat 0.

Whatever it plays, LBR is a strategy for its seat that sees only its own cards and the public actions, so its gain is a lower bound on what the best deviation for one seat gains. The model against copies of itself wins nothing on average over the seats of a deal, so a deal's value is LBR's winnings less those of the same seat in the same hand played by the model in every seat with the same random draws. Until LBR takes over the two hands are the same hand, draw for draw, so the paired hand is replayed only when LBR took over. The plain winnings are reported beside the paired ones and agree with them.

This is a weaker probe than heads-up LBR. It never deviates in a pot of three or more, so it misses whatever a pre-flop or multiway deviation would find, and the numbers compare only with other LBR-from-heads-up reports at the same table size, never with heads-up LBR.

```sh
crates/target/release/blueprint lbr artifacts/models/6max-s1-s0-3600m/bundle --name 6max-s1-s0-3600m-lbr --deals 100000
crates/target/release/blueprint lbr artifacts/models/9max-o1-s0/bundle --name 9max-o1-s0-lbr --deals 100000
```

**The six- and nine-seat champions (2026-12-01).** Over 100,000 deals each (600,000 and 900,000 hands, six to seven minutes each on nine workers at `nice -n 19`):

| Champion (served bundle) | LBR from heads-up, bb/100 | LBR took over | Best seat for LBR |
| --- | --- | --- | --- |
| `6max-s1-s0-3600m` | **+77.14** (+73.92 to +80.35) | 26.3% of hands | big blind, +176.89 |
| `9max-o1-s0` | **+50.68** (+48.46 to +52.90) | 16.1% of hands | big blind, +139.57 |

([six-seat report](evaluations/6max-s1-s0-3600m-lbr.md), [nine-seat report](evaluations/9max-o1-s0-lbr.md)). The gain concentrates in the big blind, where LBR most often meets a single raiser heads-up and raises against a range that folds too much to it, as heads-up LBR does. At nine seats LBR takes over less often, since more players see the flop, which is part of why the number is smaller; it is not evidence that the nine-seat model is the stronger player. The paired value narrowed the nine-seat interval from ±3.8 to ±2.2 and changed the six-seat one little.


### AIVAT

`crates/target/release/blueprint evaluate --aivat` ([`aivat.rs`](../crates/rivermind-core/src/aivat.rs), Python's `aivat.py` until P9.3c) adds an AIVAT estimate (Burch et al., 2018) beside each heads-up result, from the same hands; it changes no hand (the plain results match the earlier report to the chip). From each hand's winnings it subtracts, at every flop, turn and river (a board run out after an all-in included), the button's check-down value after the cards less its value before them: its showdown equity against the other hand, both known, times the matched pot, less its matched chips. Each term has expectation zero, because the value before a card is the exact mean of the values after it (`aivat.rs`'s tests check this by enumeration), so the estimate stays unbiased; a mirror match, a model against itself, whose value is zero, is estimated at zero. Its interval is narrower on a synthetic bundle's mirror (0.53 of the width over 400 deals) but not on the heads-up champion's (1.04, 400 deals, seed 1), whose mirror hands are decided more by its own mixed decisions than by the cards. The deal itself is left to the duplicate format.

AIVAT can also correct a known player's decisions, the value after the action taken less its expectation over the player's strategy. Python built that (`correct_actions`, tested unbiased) but left it off, and it was not ported to Rust: with a check-down value, which takes every raise as called, it made the estimate worse between two blueprints. On 4,000 deals of the champion's bundle, the chance corrections alone kept 66% of the variance against `hu-m1-s0-128m` and 63% against RiverMind Easy; with the decisions corrected too, 95% and 58%. A better value function (a policy's fold probability after a raise, or a learned value) would make them pay.

**On the champion's matches (2026-12-01,** [report](evaluations/hu-m1-s0-1024m-served-aivat.md), 20,000 deals each): AIVAT kept 64% of the variance against RiverMind Easy, 80% against the calling station and 68% against `hu-m1-s0-128m`, which narrows each interval by 10 to 20%, worth 1.25 to 1.6 times as many hands. That is far from the threefold narrowing the GTO Wizard Benchmark reports for its AIVAT, which corrects decisions with a learned value function; the duplicate format already removes the luck of the deal, the largest part of what AIVAT can take out.

### Outside benchmarks (P9.2)

`crates/rivermind-benchmark` plays a heads-up bundle against [Slumbot](https://slumbot.com) and the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) over their APIs ([CONTRIBUTING.md](../CONTRIBUTING.md#the-rust-core-p93) has the commands). Neither service sends the hand's state, so at each of the bot's decisions the client deals the hand they describe into the Rust engine (the bot's cards and the board where the engine deals them, the opponent's from cards nobody has seen), replays their betting through it, which checks every action, and lets the policy decide from the engine's seat view, exactly as at the site's tables. Only a hand's cards and actions are exchanged. Slumbot is played without logging in, so no run is on its leaderboard; the GTO Wizard Benchmark publishes every hand on its leaderboard, as the owner accepted when applying for the key, and its data is used for evaluation only.

**The champion's baselines (2026-12-02).** `hu-m1-s0-1024m`'s served bundle, the blueprint alone, both at 200 big blinds:

| Opponent | Hands | bb/100 | 95% interval | Report |
| --- | --- | --- | --- | --- |
| GTO Wizard AI (AIVAT) | 6,000 | **−22.50** | −29.30 to −15.70 | [GTO Wizard](evaluations/hu-m1-s0-1024m-gtowizard.md) |
| Slumbot | 20,000 | −10.35 | −36.09 to +15.39 | [Slumbot](evaluations/hu-m1-s0-1024m-slumbot.md) |

GTO Wizard AI beats the champion clearly; the leaderboard's agents with tens of thousands of hands sat between about +2 and −5 bb/100 AIVAT that day. Against Slumbot the result is inconclusive (Slumbot's own baseline, subtracted, gives +18.37, −4.91 to +41.65). Two things weigh on both: the stacks are twice the deepest tree's, so the bot plays the 100 big blind tree with an all-in twice the size it trained on, and the opponents bet sizes the tree lacks. A bet below the tree's smallest size met 17 to 19% of the bot's decisions, against 0.1% from RiverMind Easy at 100 big blinds (actions with no abstract match, 11 to 16%, are as common against Easy, 15.6%). Those are the leaks P5.8's search (off-tree bets solved at their real size) and P9.4's deeper tree with more sizes are meant to close, and these two reports are what they are measured against.

## The Rust core (P9.3)

`crates/rivermind-core` holds what P5.8's search and P9.3b's trainer build on, each part held to the Python reference byte for byte ([CONTRIBUTING.md](../CONTRIBUTING.md#the-rust-core-p93) has the commands):

- **The engine.** A port of `rivermind/engine` with the same states, legal actions, pots, documents and text. `engine-parity` replayed `rivermind.engine.differential`'s fuzzed hands and compared each hand's record, final state and the digest of every state, legal-action set and text history. On 2026-12-01 it agreed on 800,000 hands (100,000 at each of 2 to 9 seats), on 10 million sampled hands of five, six and seven cards and on all 2,598,960 five-card hands.
- **The engine's reference** (P9.3c, 2026-12-01). The Rust core now writes the differential outputs itself: `fuzz.rs` ports `fuzz.py` with every draw from `PythonRandom` in Python's order (`PythonRandom::from_text` seeds from text as CPython does: the UTF-8 bytes and their SHA-512 as one big-endian number), and `engine-reference hands`, `evaluator` and `fuzz` write what `differential.py` and `fuzz.py` wrote. Before Python's writer was deleted, Rust's 800,000 hands at `--hands 100000` were Python's bytes (one SHA-256 over the whole output), the evaluator digests matched on 10 million hands of each size and on all five-card hands, and the fuzz's counts matched on 20,000 hands at each seat count (Rust 9.2 s, Python 47.4 s, both at `nice`). `pnpm engine:parity` replays Rust's output; `engine-parity` and `differential.py` are deleted, and the first hand's digest and the evaluator's sample digests are pinned in `tests/engine.rs`.
- **Card tables and bundles.** `ServingBundle::open` reads a bundle's manifest and `trees.json`, checks every file's SHA-256 against the manifest, and maps the card-table arrays and `strategy.u8` read-only, so a second process opening the same bundle shares its pages and reads nothing more (P9.3a). `bucket` is `CardTables.bucket`; `probabilities` is an info set's bytes at `Game.slot`, for heads-up trees and six-seat graphs alike. The trees are not recompiled: `trees.json` is checked by its hash, and each tree's SHA-256 against the manifest's game. `bundle-parity` agreed with Python on every pair's bucket on 200 boards a street and on 20,000 seeded lookups a tree, for `hu-m1-s0-1024m` (opened and verified in 1.6 s) and `6max-s1-s0-3600m` (654,597 nodes in its 100 big blind graph, 3.8 s).

- **The heads-up policy (P5.8, first part).** `BlueprintPolicy` in `policy.rs` ports Python's heads-up policy whole: the depth class from the effective stack, the replay of the real actions onto the tree with the pseudo-harmonic mapping and re-entry at a street's start, the per-hand memory, the served probabilities with the nearest trained bucket borrowed, and the real size for an abstract choice (`abstraction.rs`, with the sizes as exact fractions). It draws from `pyrandom.rs`, CPython's generator, and reads `children`, `measure`, `spr` and the street starts from `trees.json`, which `serde_json` must parse exactly (its `float_roundtrip` feature). `locate` gives the depth class and node the mapping puts a decision at, which is where search starts. `policy-parity` plays `rivermind.bots.differential decisions`' hands, the blueprint drawing from a generator of its own so the opponents' recorded actions can be replayed, and compares every blueprint action, its probabilities and the statistics. On 2026-12-01 it agreed on 100,001 decisions of `hu-m1-s0-1024m` (35,288 hands; 59 lost, 268 resized, 3,908 off the tree, 536 re-entries) and 100,002 of a synthetic bundle, at 1.1 µs a decision in Rust. The six-seat and nine-seat policies and the simple bots followed in P9.3c ([below](#the-bots-and-the-nine-seat-trainer-in-rust-p93c-2026-12-01)).

### River search (P5.8)

- **River search (P5.8, second part, 2026-12-01).** `search.rs` re-solves every heads-up river decision. It rebuilds the hand at the river's start from what the seat may see (the other seat's cards are stand-ins, read for nothing but the betting) and builds the river's tree with the engine's own rules: bets of 1/3, 2/3, 1 and 3/2 of the pot, raises of 1/2 and 1 of the called pot, a re-raise of the pot, then all-in only (`SEARCH_RIVER`), plus every real river action at the size it was made, so an off-tree bet is solved as it was made, not mapped. Each player's range over the 1,081 hands the board leaves comes from the blueprint: the probabilities the bundle serves each hand's bucket for that player's pre-river actions on the path the mapping walked (`BlueprintPolicy::last_path`, bookkeeping that changes no decision or draw), floored at 0.002 so no hand is ruled out. CFR+ (alternating updates, linear averaging, single-precision vectors over hands) solves it for 400 iterations, with the bot's earlier river actions held for its real hand, as Pluribus did; the bot plays the average strategy. Showdowns and folds count card removal exactly, from prefix sums per card. It is re-solving without the safety gadget (Brown and Sandholm, 2017): the opponent's range at the river's start is the blueprint's.
- **Measured.** `search-match` plays it against the blueprint alone in Python's duplicate format, on Python's decks and seat seeds, with a paired control: the same deals and draws with the blueprint in the candidate's seat, so every hand without a river search cancels exactly. Over 60,000 deals (seeds 0 and 1, 42,716 searches) search won **+11.84 bb/100 (+6.30 to +17.37)**, **+7.93 paired (+3.74 to +12.12)**: a significant gain from the river alone ([report](evaluations/hu-m1-s0-1024m-river-search.md)). A solve of the 60-decision river tree takes about 0.9 ms an iteration on one core here; a search took 0.39 s on average and 0.59 s at the 95th percentile on an idle core, 0.8 s and 1.3 s with ten running at once.

### Turn search (P5.8)

- **Depth-limited turn search (P5.8, third part, 2026-12-01).** `turn.rs` solves every heads-up turn decision to a depth limit, the method of Brown, Sandholm and Amos (2018) that Pluribus used. It rebuilds the hand at the turn's start as the river search does, and builds the turn's tree with bets of 1/2 and 1 of the pot, a raise of the called pot, then all-in only (`SEARCH_TURN`), plus every real turn action at the size it was made. Ranges over the 1,128 hands the board leaves come from the blueprint's play before the turn, as on the river. Folds are valued exactly, all-ins by dealing out the river. Where the turn's betting closes with chips behind is the depth limit: there each player chooses, per hand and without seeing the other's choice, one of four continuations for the rest of the hand, the blueprint as trained, or with its probabilities of folding, of checking or calling, or of betting and raising multiplied by 5 and renormalized. A leaf's value is the river played out under the two continuations: the blueprint's river tree entered as the policy re-enters a street (the start whose stack-to-pot ratio is closest), its sizes played at the leaf's real chips, each hand's river bucket read from the bundle. Being able to answer with any of the four keeps the solve from leaning on the other player keeping to the blueprint after the turn. The bot's earlier turn actions are held for its real hand, and it plays the average strategy.
- **Sampled rivers, discounted CFR.** Valuing every leaf on all 48 river cards each iteration costs too much, so each iteration takes 3 of them, in a fixed shuffled order, scaled to stay unbiased; everything above the leaves is exact. With sampled values, discounted CFR (Brown and Sandholm, 2019: α 1.5, β 0, γ 2) converges far better than CFR+: on a checked turn with a 1,000-chip pot, 100 iterations of 3 cards left a best response 7.7 chips a hand in the depth-limited game (every river counted), against 21 for CFR+, and 200 iterations 4.4 against 10.8 (`time_a_turn_solve`). The search runs 100. The subgame on that turn has 20 decisions and 9 leaves, whose continuations have 221 river terminals between them.
- **Checked.** `turn.rs`'s tests hold the leaf values to a brute-force sum over every river card and every pair of hands, each continuation's probabilities to a distribution over the river's terminals for every pair of buckets, the served rows to `policy::served`, and the solve's convergence to the exact exploitability; they read a bundle from `RIVERMIND_TEST_BUNDLE` (CI's synthetic one). River-only search is unchanged: `search-match` without `--turn` reproduces the earlier binary's results exactly.
- **Measured: inconclusive.** Over 20,000 deals (seed 0) the bot searching the turn and the river won +7.08 bb/100 (−2.97 to +17.12), **+0.58 paired (−9.08 to +10.24)** against the blueprint alone ([report](evaluations/hu-m1-s0-1024m-turn-search.md)), with 20,110 turn searches and no fallback. River search alone was inconclusive on the same deals too (+2.43 paired), so the turn's own effect is unmeasured; this run shows no gain from it. The report lists what may hold it back: the river search ignores the turn solve's ranges, the turn has fewer sizes than the blueprint and its leaves value the river by the blueprint's coarser one, and 100 sampled iterations leave the turn short of converged. Under the match's load a turn search took 2.1 s on average and 3.7 s at the 95th percentile.
- **The river carries the turn's ranges (2026-12-02).** The river search no longer reads the bot's turn range from the blueprint's mapping of actions the turn solve chose. The policy keeps the hand's last turn solve, and the river starts from `TurnSolve::ranges_after`: the turn's start ranges times each hand's average-strategy probability of every real turn action, floored at 0.002 as before. That solve's tree holds every real turn action: the bot's own, and the opponent's at their real sizes, since the opponent's last turn action (a check or a call) closes the turn and any earlier one made the bot re-solve. `--carry` chooses where the ranges come from: `both` (the default) assumes each player played the turn as the solve did, as Pluribus updates its beliefs; `own` carries the bot's range only; `blueprint` plays as the first turn report did. River search alone is unchanged. `ranges_after_split_each_range_over_the_actions_taken` holds a range to the sum of its parts over each node's actions, and `the_river_search_carries_the_turn_solves_ranges` plays whole hands. `search-match --control turn --control-carry blueprint` measures carrying alone: both arms solve the same turns, drawing the same numbers, so every hand without a river search cancels exactly. `--turn-sizes search-turn-wide` gives the turn search the blueprint's three bet sizes (a 3/2-pot bet beside 1/2 and 1), to be measured the same way.
- **Threads for the leaves (2026-12-02).** Valuing the leaves on each iteration's sampled river cards is most of a turn search's time, and the cards are independent, so `turn_threads` (`search-match --turn-threads`) values them on threads of their own and adds their values in the draw's order: a solve is the same to the bit on any number of threads (`threads_change_no_bit`). It shortens one search; a match already uses every core.
- **Search in the evaluation tools (2026-12-02).** `blueprint evaluate` plays `search:<bundle>` and `turn-search:<bundle>` (as an opponent, or the candidate with `--level search` or `--level turn-search`) with the default settings and no time limit, so a report repeats exactly; it records the settings and the SHA-256 of `search.rs` and `turn.rs` beside the bundle's identity, and counts the searches with the blueprint's decisions. This is how the gate will read a searching candidate. LBR cannot yet play against search: its model reads a blueprint's rows for every hand, where search would solve a subgame at each of LBR's probes.
- **The serving budget, a first look on ubuntu-vm (2026-12-02).** `search-match --turn` at `8a192fd`, built on the host from `origin/main` and run at `nice -n 19` beside the idle live site, on the served `hu-m1-s0-1024m` (100 deals, 107 turn and 79 river searches; 200 deals for eight at once). One table on one thread: a turn search took **3.62 s** on average and 5.29 s at the 95th percentile, a river search 1.06 s and 1.60 s, four to five times this Mac's lightly loaded times. With `--turn-threads 3` the turn search took **1.69 s** and **2.25 s** at the 95th percentile, with the same decisions. Eight tables at once (the host's 8 threads are 4 cores with SMT) took 5.77 s and 10.54 s for a turn search and 1.73 s and 3.63 s for a river one. Built for the host's CPU (`RUSTFLAGS="-C target-cpu=native"`, AVX2, the same results) a river search took 0.80 s and a turn search 3.31 s on one thread. So river search alone fits two seconds at the 95th percentile for a table or two; the turn search does not yet, even on three threads, and several tables searching at once need a time limit that falls back to the blueprint, fewer turn iterations, or a cheaper leaf. The raw reports are kept in `artifacts/search/ubuntu-vm-8a192fd/` (not in Git).

### The trainer in Rust (P9.3b, first part)

- **One walk, one answer (2026-12-01).** `mccfr.rs` ports `run_chunk`'s heads-up walk and `CardDealer`, and `train.rs` the `Trainer`: batches of chunks from one snapshot of the regrets, run on threads, merged in chunk order with the regret floor, linear-CFR discounts and checkpoints in Python's format (`np.save`'s exact headers, the same manifest, `trainer: rust`). Everything random comes from the same generators in the same order: NumPy's `SeedSequence` and PCG64 (`nprandom.rs`, held to values NumPy printed) for the depth classes, deals and sampler seed, and CPython's Mersenne Twister for pruning and sampled actions. Sums are taken in Python's order in `f64`, and rounding is NumPy's (ties to even), so the regrets and sums are the same bytes. Since P9.3c's first part the trees compile in Rust too (`tree.rs`, below), and `mccfr-train` compiles its own.
- **Checked.** `chunk-parity` compares the SHA-256s of each chunk's changes with Python's: identical on `hu-m1` from zero regrets and from the champion's, with pruning on and off, at several seeds and chunk indices (87 chunks). `train-parity` trains a short run (51,200 iterations, four discounts, pruning from 19,200) in Python on one worker and in Rust on four threads, straight and stopped and resumed: every checkpoint the same bytes. At full scale, from `hu-m1-s0-1024m`'s checkpoint, Rust on seven threads and Python on ten each trained 640,000 more iterations and wrote the same `regrets.npy` and `strategy.npy`, and the same coverage. Python reads, verifies and resumes a Rust checkpoint, and the other way round. CI's `rust` job runs both checks on a synthetic table set (`differential synthetic-tables`).
- **Measured** on this Mac (10 cores, load 13 to 19 from other work), resuming from `hu-m1-s0-1024m` with pruning on: the Rust trainer ran 6,400,000 iterations in 16.2 s on ten threads, **about 395,000 iterations a second**; the Python trainer ran 640,000 in 24.5 s on ten workers, about 26,100 a second (14,190 over the champion's whole run). That is about **15 times** on the same cores. On one core, chunks ran 16 to 38 times Python's speed.
- **Trees in Rust (P9.3c, 2026-12-01).** `tree.rs` compiles `hu-m1`'s trees and `6max-s1`'s merged graphs from the Rust engine as `tree.py` does: the same node numbering, offsets, terminals and merge key, and the same SHA-256s (pinned in its tests), and `game.rs` lays out the arrays and writes the training document. `blueprint tree --against <bundle>` checks every compiled tree against a bundle's `trees.json` field for field, sizes and stack-to-pot ratios included: identical for `hu-m1-s0-1024m` and `6max-s1-s0-3600m` at both depths. The training document equals Python's in everything but `engine`, which names the Rust sources, and a run from it is the same bytes; Python reads and resumes it. The six-seat graph at 100 big blinds compiles in about 2 seconds, where Python took tens of seconds and kept a cache. Python's `blueprint tree` and `blueprint game` are deleted.
- **The multiway walk (2026-12-01).** `run_chunk_multiway` ports `_run_chunk_multiway`: the traverser is seat `iteration % seats`, the others' actions are sampled, the walk stops where the traverser folds, and a showdown splits the pot among the best hands still in. It draws as Python does (`CardDealer::deal_seats` deals `seats` hands from the same rows of 52 doubles), so it needed no new Python to check: a short `6max-s1` run on `c200` (192,000 iterations, discounts every 32,000, pruning from 64,000 at a threshold of −500) wrote the same `regrets.npy` and `strategy.npy` as Python's `blueprint train`, and each trainer resumed the other's checkpoint to the same bytes 64,000 iterations later. `mccfr.rs`'s tests hold it to the heads-up walk on a two-seat tree compiled the multiway way (four chunks, pruning on and off) and check split pots by hand; CI compares a short `6max-s1` run in both trainers on its synthetic table set.
- **Measured on `6max-s1`** (2026-12-01, this Mac, load 15 to 33 from other work), each resumed from `6max-s1-s0-3600m`'s checkpoint with pruning on, on ten cores: Rust ran 6,400,000 iterations in 13.0 s, **about 494,000 iterations a second**; Python ran 640,000 in 35.8 s, about 17,900 a second. That is about **28 times** under the same load, and 12.9 times the 38,400 a second Python averaged over the champion's whole run on a quiet Mac. Loading the checkpoint and writing a new one (5.3 GB) took longer than the training: 62 s in all for Rust.
- **Kuhn poker in Rust (2026-12-01).** `kuhn.rs` builds Kuhn poker for any number of players (a deck of one card more, an ante each, one round of check or bet one chip, then call or fold), its dealer (`KuhnDealer`, the rows of doubles Python's draws) and an exact NashConv: each seat's best response over every deal, chosen backwards node by node and checked against every pure strategy at two and three players. The two-player tree is Python's `kuhn_tree`, node for node, and the multiway walk plays it to the same bytes as the heads-up walk. With Python's Kuhn settings (batches of 400), the trainer reaches an exploitability of **0.01093** chips a hand in 300,000 iterations, Python's recorded 0.011, with seat 0's value −0.0556 (−1/18 is −0.0556); with pruning it stays under 0.02 and the regret floor holds. On three-player Kuhn poker the multiway walk's NashConv falls from 0.029 at 300,000 iterations to 0.013 at a million and 0.0054 at ten million (seat values −0.029, −0.019, +0.049); MCCFR guarantees nothing past two players, so this is measured, not promised. On both, a run is the same bytes on one thread or three, and stopped at 6,000 and resumed on four.
- **Discounted CFR measured on Kuhn (2026-12-01).** `mccfr-train --scheme dcfr` discounts as discounted CFR does (Brown and Sandholm, 2019; α 1.5, β 0, γ 2): at each discount step *d*, positive regrets by *d*^1.5 / (*d*^1.5 + 1), negative ones by ½, the average-strategy sums by (*d* / (*d* + 1))²; linear CFR stays the default, and a checkpoint names the scheme only when it is not linear (Python can neither read nor resume a DCFR run). Mean NashConv over five seeds, batches of 400, at 100,000, 300,000 and 1,000,000 iterations:

  | Kuhn | Discounts | Linear | DCFR | None |
  | --- | --- | --- | --- | --- |
  | 2 players | every batch | 0.0254, 0.0119, 0.0063 | **0.0149, 0.0086, 0.0044** | 0.0200, 0.0110, 0.0053 |
  | 2 players | every 2,000 to 40,000 (Python's Kuhn settings) | 0.0227, 0.0117, 0.0052 | **0.0141, 0.0097, 0.0047** | as above |
  | 3 players | every batch | 0.0560, 0.0310, 0.0162 | **0.0304, 0.0165, 0.0098** | 0.0452, 0.0252, 0.0135 |
  | 3 players | every 2,000 to 40,000 | 0.0467, 0.0256, 0.0136 | **0.0359, 0.0220, 0.0122** | as above |

  DCFR is the best of the three in every cell, by 28 to 47% below linear where discounting runs throughout; linear discounting at every batch does worse than none on Kuhn. `kuhn.rs` holds DCFR below 85% of linear's NashConv at 300,000 iterations, two and three players. Kuhn's info sets are reached many times a batch, unlike `hu-m1`'s, so whether it helps a real blueprint is P9.4's to measure with a run head to head; the criterion's caution that DCFR suits sampling less well is why linear stays the default until then.
- **Left (P9.3b):** predictive CFR+ on small games; DCFR on a real abstraction (P9.4); card tables build in Rust since P9.3c ([below](#card-tables-in-rust-p93c-2026-12-01)). The nine-seat early tables (`blueprint nine-train`) train in Rust since P9.3c ([below](#the-bots-and-the-nine-seat-trainer-in-rust-p93c-2026-12-01)).

### Bundles exported in Rust (P9.3c, 2026-12-01)

`blueprint export CHECKPOINT --out DIR` (`export.rs`) writes a serving bundle from a checkpoint and the card tables it names (`--tables` for a copy elsewhere), checking every table file and the trees' SHA-256s against the checkpoint. Every file but the manifest is the bytes Python's export writes: `strategy.u8` rounds `255 × sum / total` to even with each info set's total summed as NumPy's `np.add.reduceat` sums it (the first slot plus NumPy's pairwise sum of the rest: a running sum instead changed 963 of the heads-up champion's 44 million bytes), `trees.json` is `json.dumps` with Python's key order and float `repr`, and the card arrays are the table set's `.npy` payloads. All five promoted heads-up and six-seat runs (`hu-m1-s0-128m`, `hu-m1-s0-1024m`, `6max-s1-s0-100m`, `-1000m`, `-3600m`) re-export with the file hashes their bundles record, the heads-up champion in 4 s and the six-seat one in 27 s. CI's `rust` job compared both exports of short Rust-trained heads-up and six-seat checkpoints file for file until Python's export was deleted; it now holds the bundle exported from each to the checkpoint's own sums ([below](#the-duplicate-match-in-rust-p93c-2026-12-01)). The same command exports a nine-seat checkpoint (`nine-train`) as its early table, `early.u8`: both promoted nine-seat models (`9max-o1-s0`, `9max-o1-e50-s0`) re-export with their bundles' hashes, manifests equal but for `software`. Python's `export_bundle` and `nine.export` are deleted (the registry, in Rust, re-rounds a checkpoint itself). Training the nine-seat early tables moved to Rust next ([below](#the-bots-and-the-nine-seat-trainer-in-rust-p93c-2026-12-01)).

### The bots and the nine-seat trainer in Rust (P9.3c, 2026-12-01)

- **The simple bots** (`simple.rs`): random, the calling station, the min-bet and shove probes and RiverMind Easy (`Heuristic`: Chen's score before the flop, hand strength against every holding after it, raised to the number of opponents with the C library's `pow` as Python's `**` does). They draw from `PythonRandom`, which now has CPython's `getrandbits` to 64 bits, `_randbelow`, `randint`, `randrange`, `choice` and `shuffle`, held to values CPython printed.
- **Medium** (`levels.rs`, `Mixed`): `MixedPolicy`, one draw at a hand's first decision for the champion or Easy, remembered per hand as the policies remember hands. Every bot is a `Bot` (`act`, `new_hand`, its statistics and last probabilities), the heads-up `BlueprintPolicy` included.
- **The six-seat policy and the nine-seat model** (`multiway.rs`, `MultiwayPolicy`): `MultiwayBlueprintPolicy` and `NineSeatPolicy` in one type, the nine-seat part (the early table, placing players on the graph, a graph seat nobody holds folding at its turn, and Easy where no placement fits) present when the policy is made with an early table. It shares the heads-up policy's mapping, memory and sizing (`policy.rs`). An early table's row sums are NumPy's `.sum()` of four values, which adds them in order, unlike `reduceat` (`sum4`).
- **Checked hand for hand.** `bots-parity` runs `rivermind.bots.differential`'s existing writers and plays each recorded hand again with the Rust bots, every seat drawing from one generator seeded as Python's was; the hand record must be the same bytes, and a blueprint's probabilities at every decision and its statistics after each hand the same. On 2026-12-01: `policies`, 10,400 hands at 2 to 9 seats (seeds 0 and 2); `blueprint` (the heads-up policy among the simple bots, on one generator) on `hu-m1-s0-1024m`, 5,000 decisions; `medium` on `hu-m1-s0-1024m` (20,002 decisions), `6max-s1-s0-3600m` (5,002) and `9max-o1-e50-s0` (20,004); `multiway` on `6max-s1-s0-3600m`, 20,006 decisions (seed 3) and 5,009 (seed 0), and on `6max-s1-s0-100m`, 20,002; `nine` on `9max-o1-e50-s0`'s bundle, 20,003 decisions in 4,077 hands (431 of them Easy's, 1,856 early), on `9max-o1-s0`'s bundle, 20,010 (seed 1), and on its checkpoint, 10,001. CI's `rust` job ran every mode on synthetic bundles. Since then the Rust bots are the bots' reference: `bots-reference` (`reference.rs`) writes the hands Python's writers wrote, identical on 2026-12-01 in every mode (`policies`, `blueprint`, `medium`, `multiway`, `nine`, `nine --medium`, and `buckets`) on synthetic heads-up, six-seat and nine-seat models at seed 0 and on `hu-m1-s0-1024m`, `6max-s1-s0-3600m` and `9max-o1-e50-s0` at seed 7 with 6,000 decisions, before Python's writers and `bots-parity` were deleted; `pnpm bots:parity` holds TypeScript to it.
- **The trainer** (`nine.rs`, `blueprint nine-train`): `nine.train`, deal for deal. Each deal's generators are seeded from the SHA-256 of the Python `repr` of its parts, as `_seed` does; chunks run on threads and merge in chunk order. The expected value of the traverser's choices is `s @ values`, which NumPy computes on this Mac through Accelerate's `ddot`, adding the products in two lanes, (0 + 2) + (1 + 3) (it matched 200,000 random cases of 200,000); `dot4` adds them so. A Python run on a Linux NumPy with another BLAS may differ in the last bit, so the recorded runs, made here, are the reference. `nine.rs`'s tests hold a run to the same bytes on one, two and three threads, with and without Easy deals, and its averages to the rows and classes visited; they read `RIVERMIND_TEST_SIX_BUNDLE`.
- **Measured.** Short runs (4 batches of 4 chunks of 25 deals, and 40 batches of 16 chunks of 125, with `--easy` 0 and 0.5) wrote the same `regrets.npy`, `strategy.npy` and `visits.npy` as Python's `nine-train`. At full scale, `blueprint nine-train` re-ran the nine-seat champion `9max-o1-e50-s0` from its recorded settings (15,000 batches of 16 chunks of 125 deals, `--easy 0.5`, seed 0, on `6max-s1-s0-3600m`'s served bundle): 30,000,000 deals and 89,583,144 play-outs, Python's count, and its `regrets.npy`, `strategy.npy` and `visits.npy` have the champion's recorded hashes. It took 2,235 s on ten threads at a load average of 150 to 240 from other work; Python's run took 7,946 s. On ten threads at a load average near 30 from other work, Rust trained about 22,500 deals a second (400,000 in 17.7 s, with Easy deals); Python on ten workers under the same load about 3,000 (80,000 in 27 to 33 s, start-up included), so about seven times as fast. Python's `blueprint nine-train` is deleted, and with the evaluation in Rust its `nine.train` and `nine.export` went too.

### The duplicate match in Rust (P9.3c, 2026-12-01)

`crates/target/release/blueprint evaluate MODEL --name NAME` (`duplicate.rs`) is `blueprint evaluate` for a checkpoint (or a run's latest), a serving bundle or a nine-seat model (checkpoint or bundle), with `--against OPPONENT@STACK_BB` (a simple bot, `blueprint:<checkpoint>`, `bundle:<directory>`, `nine:<directory>` or `medium:` before any of them), `--level medium`, `--seats`, `--aivat`, `--tables`, `--deals`, `--seed` and `--threads` (default every core). It deals as `match.py` did: deal *i*'s deck from `Random(_seed_int("deck", seed, i))`, each seat's generator from `_seed_int("seat", seed, deal, rotation, seat)`, fresh bots for every block of 50 deals, blocks summed in deal order, and Python's rounding (`round` to the exact decimal, ties to even), so a report is the same whatever the threads. It writes the report and its Markdown as Python's does; the simple bots and Medium name their Rust sources, and `software` names the crate instead of Python and NumPy.

- **Reproduced.** Every recorded evaluation made since RiverMind Easy last changed (`5ab263e`, P6A.2) came out the same, result for result (each interval, showdown share, per-seat result and decision count) with the same candidate description: the three Medium reports `hu-m1-s0-1024m-medium-2`, `6max-s1-s0-3600m-medium-2` and `9max-o1-s0-medium-2`, `9max-o1-e50-s0-medium`, the nine-seat champion's checkpoint and served reports (`9max-o1-e50-s0`, `-served`) and the plain results of `hu-m1-s0-1024m-served-aivat`. Older reports differ only where Easy's call of a shove plays: `hu-m1-s0-1024m-served` matches in eight of its nine rows, all but Easy at 40 big blinds.
- **Speed.** The heads-up champion's Medium report (ten matchups of 20,000 deals) took 46.6 CPU-seconds (9.5 s on ten threads) against Python's 261 (50 s on ten workers) at a load average near 90, the same results; the nine-seat Medium report about 74 s.
- **AIVAT** (`aivat.rs`, `--aivat`): the check-down value with chance corrections, the equity before the flop from 1,000 boards drawn as NumPy's `Generator.choice` draws them (Floyd's algorithm and a shuffle on PCG64's buffered 32-bit draws, `Pcg64::choice_without_replacement`, held to values NumPy printed), so `hu-m1-s0-1024m-served-aivat` reproduced to the last digit, its AIVAT estimates and variance ratios included, in 16.7 s on ten threads. Python's `aivat.py` and `test_aivat.py` are deleted, and Python's `blueprint evaluate` lost `--aivat`; Rust's tests hold the corrections' zero mean by enumeration, a fold's value, unchanged play and an unbiased mirror match (with `RIVERMIND_TEST_BUNDLE`, a blueprint's too).
- **A checkpoint's float strategy** (`blueprint:<checkpoint>`, 2026-12-01): `export::open_checkpoint` opens a checkpoint as a model the policies play, its `float64` sums (`strategy.npy`, memory-mapped) in place of `strategy.u8` (`bundle::Strategy`), the trees compiled in Rust and read back through `trees.json`'s document, and the card tables it records, checked by their manifest's hashes as `CardTables` did. Each decision normalizes the info set's sums by their total as NumPy's `.sum()` adds a row (pairwise, so in order below eight values), which is how `BlueprintPolicy` divided them, and borrows the nearest trained bucket as before; LBR and the turn search read the same accessor, so they take a checkpoint too. The three recorded checkpoint reports whose checkpoints are kept, `hu-m1-s0-1024m`, `hu-m1-s0-128m` and `6max-s1-s0-3600m`, came out the same in every matchup but Easy's (which changed after them, P6A.2), decision counts included and the incumbent checkpoint `blueprint:…hu-m1-s0-128m` among them, in 4.0 s, 3.6 s and 26.7 s on ten threads at `nice -n 19`; against today's Python on 200 and 300 deals (heads-up and six seats, Easy and the bundle included) every result was the same. Python's `match.py`, its `blueprint evaluate`, `test_match.py` and the match tests in `test_blueprint_multiway.py` and `test_nine.py` are deleted, and so are Python's export (`export_bundle`, `blueprint export`, `nine.export`, `nine-export`) and `nine.train` with their tests; `deck_for` moved to the test helpers for the tests that deal with it.
- **Checked in CI.** The `rust` job runs `a_checkpoint_plays_its_average_strategy` on its short heads-up and six-seat runs (the checkpoint against the bundle exported from it: the same trees, layout and tables, every sampled info set's normalized sums within the rounding of the bundle's, and a match whatever the threads), evaluates a checkpoint and the synthetic heads-up, six-seat and nine-seat models (the last at seven seats), and runs the AIVAT tests on the synthetic heads-up bundle.

### LBR in Rust (P9.3c, 2026-12-01)

`crates/target/release/blueprint lbr MODEL --name NAME` (`lbr.rs`) is local best response for a serving bundle or a nine-seat model, with `--deals`, `--seed`, `--stack`, `--size` (repeatable), `--samples`, `--seats` and `--threads` (default every core). It plays as `lbr.py` did: the policy's, probe's and cards' generators seeded from `_seed_int("lbr-policy" | "lbr-probe" | "lbr-cards", seed, deal, seat)` (at a table each seat's from `"lbr-seat"`), the pre-flop boards drawn from PCG64 as NumPy's `Generator.choice` draws them, a fresh policy every 25 deals and blocks summed in deal order, so a report is the same whatever the threads. The policy is modelled through `probe` (`policy.rs`, `multiway.rs`): the node the policy's own mapping puts a decision at, with the tokens and statistics it touched put back, as `PolicyModel.node` did. Reports keep Python's `method` text word for word, since the gate compares a replacement's report with the champion's recorded one.

- **Reproduced.** All five recorded LBR reports came out the same, result for result (the interval, every seat's value, the showdown and take-over shares, LBR's action counts and the policy's decision counts), with the same policy description: `hu-m1-s0-128m-lbr` (100,000 deals, 8.1 minutes on ten threads at `nice -n 19`), `hu-m1-s0-1024m-lbr` (200,000 deals, 15.6 minutes; Python took 20 on nine workers), `6max-s1-s0-3600m-lbr` (4.2 minutes), `9max-o1-s0-lbr` and `9max-o1-e50-s0-lbr` (3.4 and 3.2 minutes; Python took six to seven on nine workers). Heads-up LBR is about 15 ms of CPU a hand, as in Python: most of it is the pre-flop equity, a thousand sampled boards against every live pair at each pre-flop decision.
- **The gate.** `crates/target/release/blueprint gate REPORT [--incumbent SPEC] [--lbr R --incumbent-lbr R]` gives Python's verdicts and exit codes on recorded reports, with and without the LBR rule. `blueprint promote` and `override` apply the same rule (`registry::check`), in Rust since the registry was ported ([below](#the-registry-in-rust-p93c-2026-12-01)).
- **Tests.** Leduc hold'em's exact best response, against 12 random policies in both seats and a policy that only calls; the Showdowns against brute force on the flop; `Ranker` against `evaluate` on 200,000 random hands; with `RIVERMIND_TEST_BUNDLE` and `RIVERMIND_TEST_SIX_BUNDLE`, the model's row for the policy's own cards against the probabilities it played, and runs the same on one thread or several. CI runs them on the synthetic bundles and a short `blueprint lbr` at two, six and seven seats.
- **Deleted:** Python's `lbr.py`, `cards/ranks.py`, `test_lbr.py`, and its `blueprint lbr` and `blueprint gate` commands.

### Card tables in Rust (P9.3c, 2026-12-01)

`crates/target/release/tables build`, `verify` and `bucket` (`tables.rs`) replace `rivermind-poker tables`, with the same options (`--threads` for `--workers`; `--keep_work` went, since the work stays in memory). The build writes the files Python's wrote, byte for byte: the board indexes (each board's canonical key over the 24 suit permutations, the first permutation reaching the smallest), the exact river equities (every pair's rank on a board, opponents sharing a card removed by inclusion and exclusion), the turn and flop histograms read through the river rows, and the k-means with NumPy's draws (`default_rng([seed, salt])`, `Generator.choice` with and without weights, the sample drawn by NumPy's tail shuffle) and NumPy's sums (pairwise for `.sum()`, running for `bincount` and `cumsum`, a column added point by point for `np.average` over wider rows). The one sum NumPy hands to the BLAS, `_nearest`'s `(2x) @ centersᵀ`, is a fused multiply-add per feature in order on this Mac's Accelerate; with it every nearest centre came out as Python's.

- **Reproduced.** A full rebuild of `hu-m1` and of `c200` (with 200 buckets a street) gave all 16 files the SHA-256s their manifests record, on ten threads at `nice -n 19`: `hu-m1` in 67 s with a peak of 2.2 GB (Python: 193 s and 3.2 GB summed over its workers), `c200` in 36 s. A limited set (`--limit 300`, a 30,000-hand sample, 50, 60 and 40 buckets) matched Python's in 1.7 s against 18. The manifest keeps Python's fields but names the Rust crate and toolchain under `software` and the threads under `build`; the files, settings and classes are the same.
- **Tests.** The class counts against Burnside's, every board mapped onto its class's representative, river equity against enumerating every opponent hand (and a royal board's ties, quads' wins), a hand's equity read through its class row, the turn histogram against counting every river, the k-means seeded and renumbered by mean, and a limited set held to the SHA-256s Python's build wrote for it (`PYTHON_LIMITED`), the same on one thread or four, verified, with a damaged and a stray file caught and an existing set never overwritten.
- **Deleted:** Python's `cards/build.py`, `cards/equity.py`, the board index and the pre-flop classes in `cards/iso.py`, the `rivermind-poker tables` commands and their tests. `CardTables` and the set indexes stay, read by the Python trainer and differential writers until those go.

### The registry in Rust (P9.3c, 2026-12-01)

`crates/target/release/blueprint promote`, `level`, `record-lbr`, `override` and `champions` (`registry.rs`) replace Python's, with the same options, checks, messages, outputs and exit codes. They write `docs/models.json`, the generated part of `docs/models.md` and `web/src/lib/champions.json` as Python did, byte for byte: `pyjson.rs` keeps a dict's insertion order (which `serde_json`'s sorted map cannot), integers apart from floats, floats as Python's `repr` and strings escaped as `json.dumps` escapes them.

- **Reproduced.** The published registry, page and extract re-render to their bytes. Replayed from empty, every decision, level and LBR entry recorded again from its reports gives `models.json` byte for byte (the gate's checks, the incumbent found by its files, the D-30 override and its waived LBR rule included). `describe_checkpoint` and `describe_bundle` of all seven kept champions give the registry's records key for key, the served strategy checked against a fresh rounding of the checkpoint's. Through the commands, in a copy of `docs/`: `promote` of `hu-m1-s0-1024m` from its reports and kept files onto the registry before it wrote the published `models.json`, page and extract, and the five `record-lbr`s, the `override` of `9max-o1-e50-s0` and its `level` onto the registry before them wrote all three published files; `champions --verify artifacts/models` prints what Python's printed.
- **Tests.** The gate's rules on made-up runs, as `test_registry.py` held them (a first champion, misses that leave the format open, a replacement against the champion's checkpoint or bundle, refused inputs, Medium, LBR recorded and required, the owner's override and its waiver), kept files checked by hash, and with `RIVERMIND_TEST_MODELS=$PWD/artifacts/models` the kept champions described and a changed nine-seat file refused.
- **Deleted:** Python's `promote`, `level`, `record-lbr` and `override` commands, the registry's writing, gating and rendering, `test_registry.py` and the registry tests in `test_nine.py` and `test_blueprint_multiway.py`. `registry.py` keeps only `load`, `champions` and `verify_kept`, for `rivermind-poker blueprint champions --verify`, which `deploy/update.sh` runs on ubuntu-vm.

### Python's bots and bundle reader deleted (P9.3c, 2026-12-01)

With the bots' reference in Rust, Python's simple bots (`policies.py`), Medium (`levels.py`), the blueprint policies (`blueprint/policy.py`), the nine-seat model (`blueprint/nine.py`) and the serving-bundle reader (`blueprint/bundle.py`) went, with their tests and the differential commands that read them (`decisions`, `buckets`, `lookups`), and Rust's `policy-parity`. What they last produced is pinned first:

- **The bundle reader.** Python's `buckets` and `lookups` reports (200 boards a street, 20,000 lookups a tree, seed 0) of the five kept heads-up and six-seat champions and of the synthetic heads-up and six-seat bundles `bots-reference synthetic` writes at seed 0 are in `crates/rivermind-core/src/bundle-digests.json`, keyed by each bundle's identity (the SHA-256 of its files' names and hashes, which leaves out the manifest's commit and date). `bundle-parity <bundle>` compares the Rust reader with them (a kept champion in 2 to 5 s; it refuses a bundle with no record), and `synthetic_bundles_read_as_python_read_them` writes the synthetic bundles and compares them in `cargo test`. Every one agreed when recorded; the nine-seat models are not serving bundles and have no record.
- **The policies.** `the_blueprints_play_as_pythons_did` writes the `blueprint` hands on the synthetic heads-up bundle and the `multiway` hands on the synthetic six-seat one (600 decisions, seed 0) and pins their SHA-256s, which Python's last writer (run from its last commit, no new Python) gave too. With `the_policy_hands_are_the_ones_python_wrote`, the Rust bots are held to what Python played, and `pnpm bots:parity` holds the TypeScript bots to the Rust ones.

What is left for P5.8: a turn search that measurably beats the blueprint and river search alone (the carried ranges and the blueprint's turn sizes are built and being measured: `search-match --turn --control river`, `--control turn`, `--turn-sizes search-turn-wide`), the flop and pre-flop (deeper depth limits), the safety gadget, a turn search that fits the serving budget on ubuntu-vm (above: 1.69 s on three threads for one table, far more for several), LBR against a searching policy (the duplicate match plays search since 2026-12-02), the gate, and serving from Node through the addon P9.3a built.

### Python's trainer deleted (P9.3c, 2026-12-01)

With training, export and evaluation in Rust, Python's trainer went: `mccfr.py`, `train.py`, `deals.py`, `game.py`, `tree.py`, `abstraction.py`, `blueprint.py`, the card-table reader (`cards/`), `differential.py`, the `rivermind-poker` command (`blueprint train`, `info`, `strategy`) and its tests (`test_blueprint.py`, `test_blueprint_multiway.py`, `test_card_tables.py`, `test_rust_trainer_inputs.py` and their helpers), with NumPy and click from `uv.lock`. What it last wrote is pinned first, from `ea9eec9`, with no new Python:

- **The synthetic table set.** `tables synthetic OUT --seed N` (`tables::write_synthetic`) writes the files Python's `differential synthetic-tables` wrote, byte for byte at seeds 0 and 3: NumPy's `default_rng(seed).integers` draws (Lemire's method on PCG64's 32-bit halves, `Pcg64::bounded`).
- **Chunks and runs.** `crates/rivermind-core/src/trainer-digests.json` holds Python's chunk digests on the synthetic set from zeros (4 of 1,000 and 3 of 500 iterations) and from a run's regrets, and on `hu-m1` from zeros and from `hu-m1-s0-1024m`'s regrets (chunk 1,000,000, pruning on), and the checkpoint hashes of a heads-up run (51,200 iterations, four checkpoints, one worker) and a `6max-s1` run (32,000 iterations, four checkpoints, two processes) on the synthetic set. `chunk-parity` and `train-parity` (`--abstraction 6max-s1` for the six-seat run) now check against it, refusing anything unrecorded, and CI runs both on `tables synthetic`; all five chunk recordings and both runs, straight and resumed, came out Python's bytes.
- **Reading a checkpoint.** `blueprint info` and `blueprint strategy` (Rust) print what Python's did: `info` equal key for key on `hu-m1-s0-1024m`, and `strategy` equal on four heads-up info sets and two six-seat ones of the champions.
- **Stopping.** `mccfr-train` now stops at the end of a batch on Ctrl-C or SIGTERM and writes a checkpoint, as Python's `blueprint train` did. A synthetic run stopped by SIGTERM at 3,008,000 iterations and resumed on two threads ended with the bytes of the run never stopped (12,800,000 iterations).

### Python's engine deleted (P9.3c, 2026-12-01)

The last Python went with the engine. Its rule hands moved to `crates/rivermind-core/rule-hands.toml`, still written by hand from the rules' worked examples; `engine-reference rules` (`rules.rs`) deals and plays them through the Rust engine and writes `rules.json`, which came out byte for byte as Python's exporter wrote it, but for its note, and `cargo test` fails while it is stale. `engine-reference bench` replaces `bench.py` (about 105,000 six-seat hands a second on one core, against the target of 2,000). The CI and deploy scripts, `ci-changes` and `ci-status`, are plain JavaScript now, run by Node with `node --test` tests in CI's `changes` job; the port gave the Python script's jobs for all 906 tracked files. CI's `test` job, `update.sh`'s Python suite, `pyproject.toml`, `uv.lock` and `.python-version` are gone. The TypeScript engine's Vitest files are the ports of Python's engine tests (rules, payouts, history, views, evaluator, fuzz), and the Rust core keeps the rule hands, payouts and an invariant fuzz. Outside the engine and tools, `ios/appstore.py` (App Store Connect) and the shell scripts' `python3` one-liners followed at P7.8, to Node (`ios/appstore.mjs`, `ios/simulator.mjs`) and `jq`.

## References

- Ganzfried, S. and Sandholm, T. (2013). *Action translation in extensive-form games with large action spaces: axioms, paradoxes, and the pseudo-harmonic mapping.* IJCAI.
- Johanson, M., Burch, N., Valenzano, R. and Bowling, M. (2013). *Evaluating state-space abstractions in extensive-form games.* AAMAS.
- Lanctot, M., Waugh, K., Zinkevich, M. and Bowling, M. (2009). *Monte Carlo sampling for regret minimization in extensive games.* NeurIPS.
- Waugh, K. (2013). *A fast and optimal hand isomorphism algorithm.* AAAI Workshop on Computer Poker and Incomplete Information.
- Brown, N. and Sandholm, T. (2019). *Superhuman AI for multiplayer poker.* Science 365(6456). (Pluribus: linear CFR, pruning and imperfect-recall abstractions.)
- Brown, N. and Sandholm, T. (2017). *Safe and nested subgame solving for imperfect-information games.* NeurIPS. (Libratus's search.)
- Brown, N., Sandholm, T. and Amos, B. (2018). *Depth-limited solving for imperfect-information games.* NeurIPS. (Modicum.)
- Brown, N. and Sandholm, T. (2019). *Solving imperfect-information games via discounted regret minimization.* AAAI.
- Brown, N., Bakhtin, A., Lerer, A. and Gong, Q. (2020). *Combining deep reinforcement learning and search for imperfect-information games.* NeurIPS. (ReBeL.)
- Burch, N., Schmid, M., Moravčík, M., Morrill, D. and Bowling, M. (2018). *AIVAT: a new variance reduction technique for agent evaluation in imperfect information games.* AAAI.
- Farina, G., Kroer, C. and Sandholm, T. (2021). *Faster game solving via predictive Blackwell approachability: connecting regret matching and mirror descent.* AAAI.
- Ganzfried, S. and Sandholm, T. (2014). *Potential-aware imperfect-recall abstraction with earth mover's distance in imperfect-information games.* AAAI.
- Ganzfried, S. and Sandholm, T. (2015). *Safe opponent exploitation.* ACM Transactions on Economics and Computation.
- Hu, H., Wu, D. J., Lerer, A., Foerster, J. and Brown, N. (2022). *Human-AI coordination via human-regularized search and learning.* arXiv:2210.05125.
- Jacob, A. P., Wu, D. J., Farina, G., Lerer, A., Hu, H., Bakhtin, A., Andreas, J. and Brown, N. (2022). *Modeling strong and human-like gameplay with KL-regularized search.* ICML. (piKL.)
- Lisý, V. and Bowling, M. (2017). *Equilibrium approximation quality of current no-limit poker bots.* AAAI Workshop on Computer Poker and Imperfect Information Games. (Local best response.)
- Schmid, M. et al. (2023). *Student of Games: a unified learning algorithm for both perfect and imperfect information games.* Science Advances 9(46).
- Solinas, M., Provost, A., Ilenic, P. and Beardsell, M. (2026). *GTO Wizard Benchmark.* arXiv:2603.23660.
