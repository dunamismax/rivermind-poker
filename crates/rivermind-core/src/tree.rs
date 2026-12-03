//! Abstract betting trees compiled from the engine (P5.3, P5.6; P9.3c): a port
//! of `rivermind/bots/blueprint/tree.py`, held to the hashes it pinned.
//!
//! Every node is reached by playing abstract actions through `start_hand`,
//! `legal_actions` and `apply`, so the tree's amounts and turn order are the
//! engine's. Seat 0 is the button. Heads-up it posts the small blind and acts
//! first before the flop; at a bigger table seat 1 posts the small blind, seat
//! 2 the big blind and seat 3 acts first. The cards do not change the betting,
//! so the tree is built on a fixed deck; only terminal amounts are kept.
//!
//! Decision nodes are numbered depth-first, children in action order, and
//! each gets an offset within its street: a node with *n* actions owns *n*
//! consecutive slots, and a street's width is the total of its nodes' actions.
//!
//! A **merged** abstraction (`6max-s1`) compiles a graph, not a tree: two
//! histories that leave the same players in with the same chips, bets and
//! rights to act are one node, numbered where the depth-first walk first
//! meets it.
//!
//! `hu-m1` compiles the heads-up way (every node keeps its history, and the
//! hash covers histories); any other abstraction compiles the multiway way
//! (contributions and live seats, and a hash over those), as Python does.

use std::collections::HashMap;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::abstraction::{Abstraction, ActionContext, HU_M1, abstract_actions_in, action_context, street_level};
use crate::state::{HandConfig, HandState, apply, legal_actions, start_hand};

pub const SMALL_BLIND: i64 = 50;
pub const BIG_BLIND: i64 = 100;

/// A terminal where every player but one folded.
pub const FOLD: u8 = 0;
/// A terminal decided by the cards.
pub const SHOWDOWN: u8 = 1;

/// One depth class's compiled tree or graph, in columns.
///
/// `children_of(v)[i]` is a node number, or `!t` (negative) for terminal `t`.
/// A heads-up fold terminal's `terminal_value` is what seat 0 wins or loses
/// and a showdown's what each player has in; a multiway terminal's is what
/// each remaining seat has in, beside its pot and remaining seats.
#[derive(Debug)]
pub struct Tree {
    pub abstraction: String,
    pub depth: i64,
    pub small_blind: i64,
    pub big_blind: i64,
    pub seats: usize,
    pub merged: bool,
    /// Compiled with the multiway fields (every abstraction but `hu-m1`).
    pub multiway: bool,
    pub player: Vec<u8>,
    pub street: Vec<u8>,
    pub offset: Vec<u32>,
    /// Each node's history (heads-up trees only).
    pub history: Vec<String>,
    /// The distinct token lists, in the order nodes first use them; `tokens[v]` indexes them.
    pub token_sets: Vec<Vec<String>>,
    pub tokens: Vec<u32>,
    /// Node `v`'s children are `children[child_start[v]..child_start[v + 1]]`.
    pub child_start: Vec<u32>,
    pub children: Vec<i32>,
    /// The distinct action-size lists (`(raise-to − current bet) / called pot`,
    /// `None` for fold, check and call); `measure[v]` indexes them. Not hashed.
    pub measure_sets: Vec<Vec<Option<f64>>>,
    pub measure: Vec<u32>,
    /// The stack behind over the pot at each node (the smaller stack heads-up). Not hashed.
    pub spr: Vec<f64>,
    pub terminal_kind: Vec<u8>,
    pub terminal_value: Vec<i64>,
    /// Slots per bucket on each street.
    pub width: [usize; 4],
    // Multiway trees only.
    /// What the seat to act has put in at each node.
    pub contribution: Vec<i64>,
    /// The seats still in at each node, as a bit mask.
    pub live: Vec<u16>,
    pub terminal_pot: Vec<i64>,
    pub terminal_live: Vec<u16>,
    /// The nodes that open each street.
    pub starts: [Vec<u32>; 4],
    /// The node the walk first reached each node from, and by which action.
    pub parent: Vec<u32>,
    pub parent_action: Vec<u8>,
}

impl Tree {
    pub fn len(&self) -> usize {
        self.player.len()
    }

    pub fn is_empty(&self) -> bool {
        self.player.is_empty()
    }

    pub fn stack(&self) -> i64 {
        self.depth * self.big_blind
    }

    pub fn children_of(&self, v: usize) -> &[i32] {
        &self.children[self.child_start[v] as usize..self.child_start[v + 1] as usize]
    }

    pub fn tokens_of(&self, v: usize) -> &[String] {
        &self.token_sets[self.tokens[v] as usize]
    }

    pub fn measure_of(&self, v: usize) -> &[Option<f64>] {
        &self.measure_sets[self.measure[v] as usize]
    }

    pub fn nodes_on(&self, street: usize) -> usize {
        self.street.iter().filter(|&&s| s as usize == street).count()
    }

    /// Nodes with no action yet on their street (the pre-flop root included).
    pub fn street_starts(&self, street: usize) -> Vec<u32> {
        if self.multiway {
            return self.starts[street].clone();
        }
        (0..self.len())
            .filter(|&v| {
                self.street[v] as usize == street && (self.history[v].is_empty() || self.history[v].ends_with('/'))
            })
            .map(|v| v as u32)
            .collect()
    }

    /// A node's history; a merged node has several, and this is the one the walk met first.
    pub fn history_of(&self, node: usize) -> String {
        if !self.history.is_empty() {
            return self.history[node].clone();
        }
        let mut steps = Vec::new();
        let mut v = node;
        while v != 0 {
            let p = self.parent[v] as usize;
            let mut step = self.tokens_of(p)[self.parent_action[v] as usize].clone();
            for _ in self.street[p]..self.street[v] {
                step.push('/');
            }
            steps.push(step);
            v = p;
        }
        steps.reverse();
        steps.concat()
    }

    /// The decision node reached by a history such as `r0c/kb1c/k`.
    pub fn node(&self, history: &str) -> Option<usize> {
        let mut v = 0usize;
        let mut rest = history;
        let mut street = 0u8;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('/') {
                street += 1;
                rest = after;
                continue;
            }
            let len = match rest.as_bytes()[0] {
                b'f' | b'k' | b'c' | b'a' => 1,
                b'b' | b'r' => 1 + rest[1..].bytes().take_while(u8::is_ascii_digit).count(),
                _ => return None,
            };
            let token = &rest[..len];
            if self.street[v] != street {
                return None;
            }
            let i = self.tokens_of(v).iter().position(|t| t == token)?;
            let child = self.children_of(v)[i];
            if child < 0 {
                return None;
            }
            v = child as usize;
            rest = &rest[len..];
        }
        (self.street[v] == street).then_some(v)
    }

    /// The SHA-256 Python's `Tree.sha256` computes: a heads-up tree's over its
    /// histories, players, streets, offsets, tokens, children and terminals; a
    /// multiway tree's over a head and one line per node and terminal, with
    /// contributions and live seats in place of histories.
    pub fn sha256(&self) -> String {
        let mut digest = Sha256::new();
        if self.multiway {
            let mut line = String::new();
            write!(
                line,
                r#"{{"abstraction":{},"depth":{},"blinds":[{},{}],"seats":{},"merged":{},"width":{}}}"#,
                json_string(&self.abstraction),
                self.depth,
                self.small_blind,
                self.big_blind,
                self.seats,
                self.merged,
                int_list(self.width.iter())
            )
            .unwrap();
            digest.update(line.as_bytes());
            for v in 0..self.len() {
                line.clear();
                write!(
                    line,
                    "[{},{},{},{},{},{},{}]",
                    self.player[v],
                    self.street[v],
                    self.offset[v],
                    string_list(self.tokens_of(v)),
                    int_list(self.children_of(v).iter()),
                    self.contribution[v],
                    self.live[v]
                )
                .unwrap();
                digest.update(line.as_bytes());
            }
            for t in 0..self.terminal_kind.len() {
                line.clear();
                let seats: Vec<usize> = (0..16).filter(|&i| self.terminal_live[t] >> i & 1 == 1).collect();
                write!(
                    line,
                    "[{},{},{},{}]",
                    self.terminal_kind[t],
                    self.terminal_value[t],
                    self.terminal_pot[t],
                    int_list(seats.iter())
                )
                .unwrap();
                digest.update(line.as_bytes());
            }
        } else {
            let mut body = String::with_capacity(64 * self.len());
            write!(
                body,
                r#"{{"abstraction":{},"depth":{},"blinds":[{},{}],"nodes":["#,
                json_string(&self.abstraction),
                self.depth,
                self.small_blind,
                self.big_blind
            )
            .unwrap();
            for v in 0..self.len() {
                if v > 0 {
                    body.push(',');
                }
                write!(
                    body,
                    "[{},{},{},{},{},{}]",
                    json_string(&self.history[v]),
                    self.player[v],
                    self.street[v],
                    self.offset[v],
                    string_list(self.tokens_of(v)),
                    int_list(self.children_of(v).iter())
                )
                .unwrap();
            }
            body.push_str(r#"],"terminals":["#);
            for t in 0..self.terminal_kind.len() {
                if t > 0 {
                    body.push(',');
                }
                write!(body, "[{},{}]", self.terminal_kind[t], self.terminal_value[t]).unwrap();
            }
            body.push_str("]}");
            digest.update(body.as_bytes());
        }
        hex(&digest.finalize())
    }

    /// What `Tree.summary()` reports.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "depth": self.depth,
            "decision_nodes": self.len(),
            "nodes_per_street": (0..4).map(|s| self.nodes_on(s)).collect::<Vec<_>>(),
            "width": self.width,
            "terminals": self.terminal_kind.len(),
            "sha256": self.sha256(),
        })
    }

    /// The tree as a bundle's `trees.json` stores it (`bundle.tree_document`):
    /// a heads-up tree with a list a node, a multiway one in columns (format 2).
    pub fn document(&self) -> serde_json::Value {
        use serde_json::json;
        if self.multiway {
            let measure_sets: Vec<Vec<Option<f64>>> = self.measure_sets.clone();
            return json!({
                "abstraction": self.abstraction,
                "depth": self.depth,
                "small_blind": self.small_blind,
                "big_blind": self.big_blind,
                "sha256": self.sha256(),
                "width": self.width,
                "seats": self.seats,
                "merged": self.merged,
                "player": self.player,
                "street": self.street,
                "offset": self.offset,
                "contribution": self.contribution,
                "live": self.live,
                "token_sets": self.token_sets,
                "tokens": self.tokens,
                "children": self.children,
                "measure_sets": measure_sets,
                "measure": self.measure,
                "spr": self.spr,
                "starts": self.starts,
                "terminal_kind": self.terminal_kind,
                "terminal_value": self.terminal_value,
                "terminal_pot": self.terminal_pot,
                "terminal_live": self.terminal_live,
            });
        }
        json!({
            "abstraction": self.abstraction,
            "depth": self.depth,
            "small_blind": self.small_blind,
            "big_blind": self.big_blind,
            "sha256": self.sha256(),
            "width": self.width,
            "history": self.history,
            "player": self.player,
            "street": self.street,
            "offset": self.offset,
            "tokens": (0..self.len()).map(|v| self.tokens_of(v)).collect::<Vec<_>>(),
            "children": (0..self.len()).map(|v| self.children_of(v)).collect::<Vec<_>>(),
            "terminal_kind": self.terminal_kind,
            "terminal_value": self.terminal_value,
            "measure": (0..self.len()).map(|v| self.measure_of(v)).collect::<Vec<_>>(),
            "spr": self.spr,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A string as Python's `json.dumps` writes it; tree strings are plain ASCII.
fn json_string(s: &str) -> String {
    debug_assert!(s.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\'));
    format!("\"{s}\"")
}

fn string_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| json_string(s)).collect();
    format!("[{}]", inner.join(","))
}

fn int_list<T: std::fmt::Display>(items: impl Iterator<Item = T>) -> String {
    let inner: Vec<String> = items.map(|x| x.to_string()).collect();
    format!("[{}]", inner.join(","))
}

/// The hand every tree is compiled from: equal stacks of `depth` big blinds, seat 0 on the button.
pub fn start_state(depth: i64, seats: usize) -> HandState {
    let config = HandConfig::new(SMALL_BLIND, BIG_BLIND, 0).expect("the blinds are valid");
    let deck: Vec<u8> = (0..52).collect();
    start_hand(config, &vec![Some(depth * BIG_BLIND); seats], 0, &deck).expect("a valid start")
}

/// Compile an abstraction's tree for stacks of `depth` big blinds.
pub fn compile_tree(depth: i64, abstraction: &Abstraction) -> Tree {
    compile_tree_bounded(depth, abstraction, None).expect("unbounded compilation cannot hit a limit")
}

/// Compile an abstraction's tree, stopping early with `Err(limit)` if the
/// decision-node count exceeds `max_nodes` (useful when sizing new graphs).
pub fn compile_tree_bounded(depth: i64, abstraction: &Abstraction, max_nodes: Option<usize>) -> Result<Tree, usize> {
    let mut builder = Builder::new(abstraction, depth, max_nodes);
    let root = start_state(depth, abstraction.seats);
    builder.visit(&root, 0, 0, true, String::new())?;
    Ok(builder.finish())
}

/// The children of a node, before they are laid out flat.
struct Builder<'a> {
    abstraction: &'a Abstraction,
    heads_up: bool,
    max_nodes: Option<usize>,
    tree: Tree,
    children: Vec<Vec<i32>>,
    token_index: HashMap<Vec<String>, u32>,
    measure_index: HashMap<Vec<Option<u64>>, u32>,
    nodes: HashMap<Box<[i64]>, u32>,
    terminals: HashMap<(bool, u16, i64, i64), u32>,
}

impl<'a> Builder<'a> {
    fn new(abstraction: &'a Abstraction, depth: i64, max_nodes: Option<usize>) -> Builder<'a> {
        let heads_up = std::ptr::eq(abstraction, &HU_M1) || matches!(abstraction.name, "hu-m1" | "hu-m2");
        Builder {
            abstraction,
            heads_up,
            max_nodes,
            tree: Tree {
                abstraction: abstraction.name.to_string(),
                depth,
                small_blind: SMALL_BLIND,
                big_blind: BIG_BLIND,
                seats: abstraction.seats,
                merged: abstraction.merged,
                multiway: !heads_up,
                player: Vec::new(),
                street: Vec::new(),
                offset: Vec::new(),
                history: Vec::new(),
                token_sets: Vec::new(),
                tokens: Vec::new(),
                child_start: Vec::new(),
                children: Vec::new(),
                measure_sets: Vec::new(),
                measure: Vec::new(),
                spr: Vec::new(),
                terminal_kind: Vec::new(),
                terminal_value: Vec::new(),
                width: [0; 4],
                contribution: Vec::new(),
                live: Vec::new(),
                terminal_pot: Vec::new(),
                terminal_live: Vec::new(),
                starts: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
                parent: Vec::new(),
                parent_action: Vec::new(),
            },
            children: Vec::new(),
            token_index: HashMap::new(),
            measure_index: HashMap::new(),
            nodes: HashMap::new(),
            terminals: HashMap::new(),
        }
    }

    fn finish(mut self) -> Tree {
        let mut start = 0u32;
        self.tree.child_start.reserve(self.children.len() + 1);
        for kids in &self.children {
            self.tree.child_start.push(start);
            start += kids.len() as u32;
        }
        self.tree.child_start.push(start);
        self.tree.children = self.children.concat();
        self.tree
    }

    fn terminal(&mut self, state: &HandState) -> i32 {
        let result = state.result.as_ref().expect("a finished hand has a result");
        let t = &mut self.tree;
        if self.heads_up {
            let (c0, c1) = (state.contributions[0], state.contributions[1]);
            if result.showdown {
                assert_eq!(c0, c1, "heads-up showdowns have matched contributions");
                t.terminal_kind.push(SHOWDOWN);
                t.terminal_value.push(c0);
            } else {
                t.terminal_kind.push(FOLD);
                t.terminal_value.push(if state.folded[1] { c1 } else { -c0 });
            }
            return !(t.terminal_kind.len() as i32 - 1);
        }
        let live: Vec<usize> = (0..state.folded.len()).filter(|&i| !state.folded[i]).collect();
        let each = state.contributions[live[0]];
        if result.showdown {
            assert!(live.iter().all(|&i| state.contributions[i] == each), "equal stacks leave one pot at a showdown");
        } else {
            assert_eq!(live.len(), 1);
        }
        let mask = live.iter().fold(0u16, |m, &i| m | 1 << i);
        let pot = state.pot();
        let key = (result.showdown, mask, each, pot);
        let index = match self.terminals.get(&key) {
            Some(&found) => found,
            None => {
                let new = t.terminal_kind.len() as u32;
                self.terminals.insert(key, new);
                t.terminal_kind.push(if result.showdown { SHOWDOWN } else { FOLD });
                t.terminal_value.push(each);
                t.terminal_pot.push(pot);
                t.terminal_live.push(mask);
                new
            }
        };
        !(index as i32)
    }

    fn visit(&mut self, state: &HandState, came_from: u32, by: u8, opens: bool, past: String) -> Result<i32, usize> {
        if state.is_over() {
            return Ok(self.terminal(state));
        }
        let s = state.street;
        let level = street_level(&state.actions, s);
        let rules = self.abstraction.rules();
        let seat_to_act = state.to_act.expect("a hand in play has a player to act");
        let ctx = if rules.is_legacy() {
            ActionContext::default()
        } else {
            action_context(&state.actions, &state.seat_order(), &state.folded, seat_to_act, s)
        };
        let key = if self.abstraction.merged && !self.heads_up {
            let key = merge_key(state, level, if rules.is_legacy() { None } else { Some(ctx) });
            if let Some(&found) = self.nodes.get(&key) {
                return Ok(found as i32);
            }
            Some(key)
        } else {
            None
        };
        if let Some(limit) = self.max_nodes
            && self.tree.player.len() >= limit
        {
            return Err(limit);
        }
        let legal = legal_actions(state).expect("a hand in play has a player to act");
        let seat = legal.seat;
        let pot = state.pot();
        let actions =
            abstract_actions_in(&legal, s, level, pot, state.current_bet, &state.street_bets, self.abstraction, ctx);
        let v = self.tree.player.len() as u32;
        if let Some(key) = key {
            self.nodes.insert(key, v);
        }
        let t = &mut self.tree;
        t.player.push(seat as u8);
        t.street.push(s as u8);
        t.offset.push(t.width[s as usize] as u32);
        t.width[s as usize] += actions.len();
        let names: Vec<String> = actions.iter().map(|a| a.token.clone()).collect();
        let next = self.token_index.len() as u32;
        let token = *self.token_index.entry(names.clone()).or_insert_with(|| {
            t.token_sets.push(names);
            next
        });
        t.tokens.push(token);
        self.children.push(Vec::new());
        let owed = state.current_bet - state.street_bets[seat];
        let sizes: Vec<Option<f64>> = actions
            .iter()
            .map(|a| a.action.amount.map(|amount| (amount - state.current_bet) as f64 / (pot + owed) as f64))
            .collect();
        let bits: Vec<Option<u64>> = sizes.iter().map(|x| x.map(f64::to_bits)).collect();
        let next = self.measure_index.len() as u32;
        let measure = *self.measure_index.entry(bits).or_insert_with(|| {
            t.measure_sets.push(sizes);
            next
        });
        t.measure.push(measure);
        if self.heads_up {
            t.history.push(past.clone());
            t.spr.push(*state.stacks.iter().min().unwrap() as f64 / pot as f64);
        } else {
            t.contribution.push(state.contributions[seat]);
            t.live.push((0..state.folded.len()).filter(|&i| !state.folded[i]).fold(0u16, |m, i| m | 1 << i));
            t.spr.push(state.stacks[seat] as f64 / pot as f64);
            t.parent.push(came_from);
            t.parent_action.push(by);
            if opens {
                t.starts[s as usize].push(v);
            }
        }
        let mut found = Vec::with_capacity(actions.len());
        for (i, a) in actions.iter().enumerate() {
            let child = apply(state, a.action).expect("an abstract action is legal");
            let step = if self.heads_up {
                let mut step = format!("{past}{}", a.token);
                if !child.is_over() && child.street != s {
                    for _ in 0..(child.street as usize - s as usize) {
                        step.push('/');
                    }
                }
                step
            } else {
                String::new()
            };
            let opens = child.street != s;
            found.push(self.visit(&child, v, i as u8, opens, step)?);
        }
        self.children[v as usize] = found;
        Ok(v as i32)
    }
}

/// Everything that decides a betting state's actions and what follows them
/// (`tree._merge_key`): folded seats count only through what they left in
/// the pot; `acted_at` and `min_raise` carry the rights to raise. For v2+
/// abstractions (`ctx.is_some()`), pre-flop limper count and IP/OOP 3-bet
/// posture are included explicitly so states with distinct context-aware
/// sizes never merge.
fn merge_key(state: &HandState, level: usize, ctx: Option<ActionContext>) -> Box<[i64]> {
    let seat = state.to_act.expect("a hand in play has a player to act");
    let live: Vec<usize> = (0..state.folded.len()).filter(|&i| !state.folded[i]).collect();
    let other = (0..state.street_bets.len()).filter(|&i| i != seat).map(|i| state.street_bets[i]).max().unwrap_or(0);
    let mut key = Vec::with_capacity(10 + 4 * live.len());
    key.extend([state.street as i64, seat as i64, live.len() as i64]);
    key.extend(live.iter().map(|&i| i as i64));
    key.extend(live.iter().map(|&i| state.contributions[i]));
    key.push(state.pot());
    key.extend(live.iter().map(|&i| state.street_bets[i]));
    key.extend(live.iter().map(|&i| state.acted_at[i].unwrap_or(-1)));
    key.extend([state.current_bet, state.min_raise, other, level as i64]);
    if let Some(ctx) = ctx {
        key.extend([ctx.limpers as i64, i64::from(ctx.oop_three_bet), ctx.preflop_active as i64]);
    }
    key.into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abstraction::SIX_MAX_S1;

    #[test]
    fn the_heads_up_trees_match_the_design() {
        for (depth, nodes, widths, preflop, sha) in [
            (
                100,
                11_708,
                [129, 1_332, 6_256, 22_576],
                44,
                "220a7cab487c973ba65fa3deee6e562804cba0a3474df52c086d483a61f2287b",
            ),
            (
                50,
                5_472,
                [117, 812, 3_216, 9_704],
                40,
                "378a4e1da9cb5cba898f76c8e4f2dcf90f589b855a87f914d50d68b590613881",
            ),
        ] {
            let tree = compile_tree(depth, &HU_M1);
            assert_eq!((tree.len(), tree.width, tree.nodes_on(0)), (nodes, widths, preflop));
            assert_eq!(tree.sha256(), sha);
            // Offsets tile each street's width, depth-first, with no gaps.
            for (s, &width) in widths.iter().enumerate() {
                let mut spans: Vec<(u32, usize)> = (0..tree.len())
                    .filter(|&v| tree.street[v] as usize == s)
                    .map(|v| (tree.offset[v], tree.children_of(v).len()))
                    .collect();
                spans.sort();
                let mut at = 0;
                for (start, n) in spans {
                    assert_eq!(start as usize, at);
                    at += n;
                }
                assert_eq!(at, width);
            }
            for v in (0..tree.len()).step_by(37) {
                assert_eq!(tree.node(&tree.history[v]), Some(v));
            }
        }
    }

    #[test]
    fn a_heads_up_node_plays_as_the_engine_does() {
        let tree = compile_tree(100, &HU_M1);
        // The button raises to 2.5 big blinds and the big blind calls: the flop, big blind first.
        let v = tree.node("r0c/").unwrap();
        assert_eq!((tree.player[v], tree.street[v]), (1, 1));
        assert_eq!(tree.tokens_of(v), ["k", "b0", "b1", "b2", "a"]);
        assert_eq!(tree.measure_of(v)[1], Some(167.0 / 500.0)); // a third of 500, rounded to whole chips
        assert_eq!(tree.spr[v], 9_750.0 / 500.0);
        // Both all in before the flop: a showdown for the whole stack.
        let call = tree.children_of(tree.node("a").unwrap())[1];
        assert!(call < 0);
        assert_eq!((tree.terminal_kind[!call as usize], tree.terminal_value[!call as usize]), (SHOWDOWN, 10_000));
        assert!(tree.node("r0c").is_none() && tree.node("zz").is_none());
    }

    #[test]
    fn the_six_seat_graph_matches_the_design() {
        let six = compile_tree(50, &SIX_MAX_S1);
        assert_eq!(
            (six.len(), six.width, six.terminal_kind.len()),
            (345_581, [79_677, 152_895, 254_203, 272_733], 15_179)
        );
        assert_eq!(six.sha256(), "cc952203fb974367c81d7a97ce840458e279c1edb10ac75318b8a015c7383f59");
        assert_eq!(six.starts.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1_936, 5_163, 6_172]);
        // Seat 3 opens: it may fold, call the big blind, raise to 2.5 big blinds or move all in.
        assert_eq!((six.player[0], six.tokens_of(0)), (3, &["f", "c", "r0", "a"].map(String::from)[..]));
        assert_eq!((six.contribution[0], six.live[0]), (0, 0b111111));
        // Folded round to the small blind, who completes; the big blind may check.
        let v = six.node("ffffc").unwrap();
        assert_eq!((six.player[six.node("fff").unwrap()], six.player[six.node("ffff").unwrap()]), (0, 1));
        assert_eq!((six.player[v], six.tokens_of(v)[0].as_str(), six.live[v]), (2, "k", 0b000110));
        assert_eq!(six.history_of(v), "ffffc");
        for v in (0..six.len()).step_by(997) {
            assert_eq!(six.node(&six.history_of(v)), Some(v));
        }
    }

    /// `hu-m1`'s sizes compiled the multiway way, as `test_blueprint_multiway` does.
    const HU_TWIN: Abstraction = Abstraction { name: "hu-twin", ..HU_M1 };

    #[test]
    fn a_two_seat_tree_compiled_the_multiway_way_is_the_heads_up_tree() {
        let hu = compile_tree(50, &HU_M1);
        let twin = compile_tree(50, &HU_TWIN);
        assert!(twin.multiway && !hu.multiway);
        assert_eq!(
            (&twin.player, &twin.street, &twin.offset, twin.width),
            (&hu.player, &hu.street, &hu.offset, hu.width)
        );
        for v in 0..hu.len() {
            assert_eq!(twin.tokens_of(v), hu.tokens_of(v));
            assert_eq!(twin.history_of(v), hu.history[v]);
            for (&c, &o) in twin.children_of(v).iter().zip(hu.children_of(v)) {
                assert_eq!(c < 0, o < 0);
                if c >= 0 {
                    assert_eq!(c, o);
                    continue;
                }
                let (t, u) = (!c as usize, !o as usize);
                let (each, pot, live) = (twin.terminal_value[t], twin.terminal_pot[t], twin.terminal_live[t]);
                if hu.terminal_kind[u] == SHOWDOWN {
                    assert_eq!(
                        (twin.terminal_kind[t], each, pot, live),
                        (SHOWDOWN, hu.terminal_value[u], 2 * each, 0b11)
                    );
                } else {
                    assert_eq!(twin.terminal_kind[t], FOLD);
                    let sign = if live == 0b01 { 1 } else { -1 };
                    assert_eq!((pot - each) * sign, hu.terminal_value[u]);
                }
            }
        }
        assert_ne!(twin.sha256(), hu.sha256());
    }

    #[test]
    fn hu_m2_trees_compile_with_200bb_limper_iso_and_5bet() {
        use crate::abstraction::HU_M2;
        let t50 = compile_tree(50, &HU_M2);
        let t100 = compile_tree(100, &HU_M2);
        let t200 = compile_tree(200, &HU_M2);
        assert!(!t50.multiway && !t100.multiway && !t200.multiway);
        assert_eq!((t50.len(), t100.len(), t200.len()), (4_958, 11_050, 22_276));
        // BB iso-raising SB's limp on 50/100: pot=200, owed=0, r0=350 (3.5x), r1=550 (5.5x).
        let after_limp = t100.node("c").unwrap();
        assert_eq!(t100.tokens_of(after_limp), ["k", "r0", "r1", "a"]);
        assert_eq!(t100.measure_of(after_limp)[1], Some((350.0 - 100.0) / 200.0));
        assert_eq!(t100.measure_of(after_limp)[2], Some((550.0 - 100.0) / 200.0));
        // 200 bb has a non-all-in 5-bet (open -> 3bet -> 4bet -> 5bet) and non-all-in turn/river re-raises.
        assert!(t200.node("r0r0r0r0").is_some());
        assert!(t200.node("r0c/kb0r0r0").is_some());
        assert!(t200.node("r0c/kk/kb0r0r0").is_some());
        assert!(t200.node("r0c/kk/kk/kb0r0r0").is_some());
    }

    #[test]
    fn v2_merged_graph_matches_unmerged_tree_with_limpers_and_oop_3bets() {
        // Walk a 3-seat merged graph using `6max-s2` rules (limper iso-raise + OOP 4x vs IP 3x 3-bet +
        // post-flop re-raise) against its unmerged counterpart to prove `merge_key` never merges states
        // that differ in actions, sizes or terminal payoffs.
        let merged = Abstraction {
            name: "6max-s2",
            seats: 3,
            preflop: &[&[(5, 2), (9, 2)], &[(3, 1)], &[(9, 4)]],
            postflop: [&[&[(3, 4)], &[(1, 1)], &[(3, 4)]], &[&[(3, 4)]], &[&[(3, 4)]]],
            depths: &[50],
            merged: true,
        };
        let unmerged = Abstraction { merged: false, ..merged };
        let g = compile_tree(50, &merged);
        let u = compile_tree(50, &unmerged);
        assert!(g.len() < u.len(), "merged graph should actually collapse states");
        // Verify every path in the unmerged tree maps to identical tokens, measures, players and terminals in `g`.
        fn check(g: &Tree, u: &Tree, gv: usize, uv: usize) {
            assert_eq!((g.player[gv], g.street[gv]), (u.player[uv], u.street[uv]));
            assert_eq!(g.tokens_of(gv), u.tokens_of(uv));
            assert_eq!(g.measure_of(gv), u.measure_of(uv));
            for (&gc, &uc) in g.children_of(gv).iter().zip(u.children_of(uv)) {
                assert_eq!(gc < 0, uc < 0);
                if gc < 0 {
                    let (gt, ut) = (!gc as usize, !uc as usize);
                    assert_eq!(
                        (g.terminal_kind[gt], g.terminal_value[gt], g.terminal_pot[gt], g.terminal_live[gt]),
                        (u.terminal_kind[ut], u.terminal_value[ut], u.terminal_pot[ut], u.terminal_live[ut])
                    );
                } else {
                    check(g, u, gc as usize, uc as usize);
                }
            }
        }
        check(&g, &u, 0, 0);
    }
}
