//! Flows: how entry points (commands, routes, runnable scripts) reach the changes, including the
//! unchanged code in between.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::index::IndexedFile;
use crate::lang::{ExposureKind, Registry, SymbolKind};
use crate::model::{Change, ChangedSymbol, Edge, EdgeKind, Flow, FlowNode, FlowStatus};

use super::ChangedFile;
use super::callgraph::{CallGraph, Node};
use super::changes::{ChangeSet, Loc};

/// Longest call chain followed from an entry point.
const MAX_DEPTH: usize = 12;
/// Nodes per flow tree, to keep huge flows readable.
const MAX_NODES: usize = 400;
/// Flows reported; the rest of the changes become side changes.
const MAX_FLOWS: usize = 20;

/// Flows and side changes.
pub struct FlowReport {
    pub flows: Vec<Flow>,
    pub side_changes: Vec<usize>,
}

/// How an entry point is exposed; lower is preferred when choosing flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EntryKind {
    Exposed,
    Script,
    Root,
}

struct Entry {
    node: Node,
    kind: EntryKind,
    label: String,
    covers: BTreeSet<usize>,
}

/// Inputs shared while building flows.
pub struct FlowContext<'a> {
    pub registry: &'a Registry,
    pub head: &'a [IndexedFile],
    pub files: &'a [ChangedFile<'a>],
    pub set: &'a ChangeSet,
    pub symbols: &'a [ChangedSymbol],
    pub edges: &'a [Edge],
    pub graph: &'a CallGraph,
}

/// Choose entry points that together reach as many changes as possible and render their call
/// trees.
pub fn flows(ctx: &FlowContext) -> FlowReport {
    let changed = changed_nodes(ctx);
    let useful = useful_nodes(ctx, &changed);
    let mut entries = entry_points(ctx, &useful, &changed);
    // A root whose changes other changes already use (a protocol, a helper) is not a flow of its
    // own: it shows up where it is used.
    let used: HashSet<usize> = ctx
        .edges
        .iter()
        .filter(|e| matches!(e.kind, EdgeKind::Call | EdgeKind::Reference) && e.from != e.to)
        .map(|e| e.to)
        .collect();
    entries.retain(|e| e.kind != EntryKind::Root || !e.covers.iter().all(|c| used.contains(c)));
    entries.sort_by(|a, b| {
        (a.kind, std::cmp::Reverse(a.covers.len()), a.node).cmp(&(
            b.kind,
            std::cmp::Reverse(b.covers.len()),
            b.node,
        ))
    });

    let mut covered: BTreeSet<usize> = BTreeSet::new();
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < MAX_FLOWS {
        let gain = |e: &Entry| e.covers.difference(&covered).count();
        let best = (0..entries.len())
            .filter(|i| !chosen.contains(i))
            .max_by_key(|&i| {
                (
                    gain(&entries[i]),
                    std::cmp::Reverse(entries[i].kind),
                    std::cmp::Reverse(i),
                )
            });
        match best {
            Some(i) if gain(&entries[i]) > 0 => {
                covered.extend(entries[i].covers.iter().copied());
                chosen.push(i);
            }
            _ => break,
        }
    }

    let flows = group_into_flows(ctx, &entries, &chosen, &useful, &changed);
    let on_flows: HashSet<usize> = flows
        .iter()
        .flat_map(|f| f.changes.iter().copied())
        .collect();
    let covered = covered_by_flows(ctx, &on_flows);
    let side_changes = ctx
        .symbols
        .iter()
        .filter(|s| !s.is_test && !covered.contains(&s.id))
        .filter(|s| s.change != Change::Deleted)
        .map(|s| s.id)
        .collect();
    FlowReport {
        flows,
        side_changes,
    }
}

/// Changes on flows plus what that code uses or mentions (constants, types, configs) and the
/// module-level changes (imports) of their files.
fn covered_by_flows(ctx: &FlowContext, on_flows: &HashSet<usize>) -> HashSet<usize> {
    let mut covered: HashSet<usize> = on_flows.clone();
    let used = ctx
        .edges
        .iter()
        .filter(|e| e.kind != EdgeKind::Shared && on_flows.contains(&e.from));
    covered.extend(used.map(|e| e.to));
    let flow_files: HashSet<&str> = on_flows
        .iter()
        .map(|&id| ctx.symbols[id].path.as_str())
        .collect();
    let modules = ctx
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::Module && flow_files.contains(s.path.as_str()));
    covered.extend(modules.map(|s| s.id));
    // Fields and other members of classes on flows.
    let classes: HashSet<(&str, &str)> = on_flows
        .iter()
        .map(|&id| &ctx.symbols[id])
        .filter(|s| s.kind == SymbolKind::Class)
        .map(|s| (s.path.as_str(), s.qualname.as_str()))
        .collect();
    let members = ctx.symbols.iter().filter(|s| {
        s.qualname
            .rsplit_once('.')
            .is_some_and(|(class, _)| classes.contains(&(s.path.as_str(), class)))
    });
    covered.extend(members.map(|s| s.id));
    covered
}

/// Head nodes that are (part of) a change, with the change id.
fn changed_nodes(ctx: &FlowContext) -> HashMap<Node, usize> {
    let by_path: HashMap<&str, usize> = ctx
        .head
        .iter()
        .enumerate()
        .map(|(i, f)| (f.path.as_str(), i))
        .collect();
    let snapshot = |changed_file: usize| {
        let path = ctx.files[changed_file].change.new_path.as_deref()?;
        by_path.get(path).copied()
    };
    let mut nodes: HashMap<Node, usize> = HashMap::new();
    for (Loc { file, sym }, &id) in &ctx.set.head_locs {
        if let Some(file) = snapshot(*file) {
            nodes.insert(
                Node {
                    file,
                    sym: Some(*sym),
                },
                id,
            );
        }
    }
    for (&file, &id) in &ctx.set.modules {
        if let Some(file) = snapshot(file) {
            nodes.insert(Node { file, sym: None }, id);
        }
    }
    nodes
}

fn is_test_node(ctx: &FlowContext, node: Node) -> bool {
    let file = &ctx.head[node.file];
    ctx.registry
        .by_id(file.lang)
        .is_some_and(|l| l.is_test_path(&file.path))
}

/// Nodes from which some change is reachable (within MAX_DEPTH calls), tests excluded.
fn useful_nodes(ctx: &FlowContext, changed: &HashMap<Node, usize>) -> HashSet<Node> {
    let mut useful: HashSet<Node> = HashSet::new();
    let mut queue: VecDeque<(Node, usize)> = VecDeque::new();
    for &node in changed.keys().filter(|n| !is_test_node(ctx, **n)) {
        useful.insert(node);
        queue.push_back((node, 0));
    }
    while let Some((node, depth)) = queue.pop_front() {
        if depth >= MAX_DEPTH {
            continue;
        }
        for &caller in ctx.graph.callers.get(&node).into_iter().flatten() {
            if !is_test_node(ctx, caller) && useful.insert(caller) {
                queue.push_back((caller, depth + 1));
            }
        }
    }
    useful
}

/// Commands, routes and runnable scripts reaching changes, plus top-most callers (no useful
/// callers) for changes no exposed entry reaches.
fn entry_points(
    ctx: &FlowContext,
    useful: &HashSet<Node>,
    changed: &HashMap<Node, usize>,
) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: HashSet<Node> = HashSet::new();
    let mut add = |node: Node, kind: EntryKind, label: String, entries: &mut Vec<Entry>| {
        if seen.insert(node) {
            let covers = reachable_changes(ctx, node, useful, changed);
            if !covers.is_empty() {
                entries.push(Entry {
                    node,
                    kind,
                    label,
                    covers,
                });
            }
        }
    };
    for &node in useful {
        let file = &ctx.head[node.file];
        let Some(lang) = ctx.registry.by_id(file.lang) else {
            continue;
        };
        match node.sym {
            Some(sym) => {
                if let Some(exposure) = lang.exposure(&file.facts, sym) {
                    let label = match exposure.kind {
                        ExposureKind::Command => format!("CLI {}", exposure.name),
                        ExposureKind::Route => exposure.name,
                        ExposureKind::Setting => continue,
                    };
                    add(node, EntryKind::Exposed, label, &mut entries);
                }
            }
            None if file.facts.runnable => {
                let name = file.path.rsplit('/').next().unwrap_or(&file.path);
                add(
                    node,
                    EntryKind::Script,
                    format!("{name} (script)"),
                    &mut entries,
                );
            }
            None => {}
        }
    }
    // Only definitions start flows; constants and import blocks are covered by the code using them.
    let callable = |node: &&Node| {
        let kind = node
            .sym
            .map(|s| ctx.head[node.file].facts.symbols[s as usize].kind);
        matches!(
            kind,
            Some(SymbolKind::Function | SymbolKind::Method | SymbolKind::Class)
        )
    };
    let roots = useful.iter().filter(callable).filter(|node| {
        let callers = ctx.graph.callers.get(node).into_iter().flatten();
        !callers.into_iter().any(|c| useful.contains(c))
    });
    let mut roots: Vec<Node> = roots.copied().collect();
    roots.sort();
    for node in roots {
        let label = node_label(ctx, node);
        add(node, EntryKind::Root, label, &mut entries);
    }
    entries
}

/// Changes reachable from `start` through useful nodes.
fn reachable_changes(
    ctx: &FlowContext,
    start: Node,
    useful: &HashSet<Node>,
    changed: &HashMap<Node, usize>,
) -> BTreeSet<usize> {
    let mut covers: BTreeSet<usize> = BTreeSet::new();
    let mut seen: HashSet<Node> = HashSet::from([start]);
    let mut queue: VecDeque<(Node, usize)> = VecDeque::from([(start, 0)]);
    while let Some((node, depth)) = queue.pop_front() {
        covers.extend(changed.get(&node));
        if depth >= MAX_DEPTH {
            continue;
        }
        for &(callee, _) in ctx.graph.calls.get(&node).into_iter().flatten() {
            if useful.contains(&callee) && seen.insert(callee) {
                queue.push_back((callee, depth + 1));
            }
        }
    }
    covers
}

/// One flow per entry file: its chosen entries as trees, other exposed entries reaching only
/// already-covered changes listed as `also`.
fn group_into_flows(
    ctx: &FlowContext,
    entries: &[Entry],
    chosen: &[usize],
    useful: &HashSet<Node>,
    changed: &HashMap<Node, usize>,
) -> Vec<Flow> {
    let mut by_file: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in chosen {
        by_file.entry(entries[i].node.file).or_default().push(i);
    }
    let mut flows: Vec<Flow> = by_file
        .into_iter()
        .map(|(file, members)| {
            let mut builder = TreeBuilder {
                ctx,
                useful,
                changed,
                expanded: HashSet::new(),
                budget: MAX_NODES,
            };
            let trees = members.iter().map(|&i| {
                let mut tree = builder.node(entries[i].node, 0);
                tree.label = entries[i].label.clone();
                tree
            });
            let trees: Vec<FlowNode> = trees.collect();
            let changes: BTreeSet<usize> = members
                .iter()
                .flat_map(|&i| entries[i].covers.iter().copied())
                .collect();
            Flow {
                title: ctx.head[file].path.clone(),
                entries: trees,
                also: Vec::new(),
                changes: changes.into_iter().collect(),
            }
        })
        .collect();
    attach_also(ctx, entries, chosen, changed, &mut flows);
    flows.sort_by_key(|f| std::cmp::Reverse(f.changes.len()));
    flows
}

/// Exposed entries not chosen (their changes are already covered) go to the flow they overlap
/// most, so a reviewer sees every command that runs the changed code.
fn attach_also(
    ctx: &FlowContext,
    entries: &[Entry],
    chosen: &[usize],
    changed: &HashMap<Node, usize>,
    flows: &mut [Flow],
) {
    let others = (0..entries.len()).filter(|i| !chosen.contains(i));
    for i in others.filter(|&i| entries[i].kind != EntryKind::Root) {
        let entry = &entries[i];
        let overlap = |f: &Flow| {
            f.changes
                .iter()
                .filter(|c| entry.covers.contains(c))
                .count()
        };
        let best = flows.iter_mut().max_by_key(|f| overlap(f));
        if let Some(flow) = best.filter(|f| overlap(f) > 0) {
            let mut node = leaf(ctx, entry.node, changed);
            node.label = format!("{} ({})", entry.label, ctx.head[entry.node.file].path);
            flow.also.push(node);
        }
    }
}

fn node_label(ctx: &FlowContext, node: Node) -> String {
    let file = &ctx.head[node.file];
    match node.sym {
        Some(sym) => file.facts.symbols[sym as usize].qualname.clone(),
        None => format!(
            "{} <module>",
            file.path.rsplit('/').next().unwrap_or(&file.path)
        ),
    }
}

/// A node without children: label, location and change state.
fn leaf(ctx: &FlowContext, node: Node, changed: &HashMap<Node, usize>) -> FlowNode {
    let file = &ctx.head[node.file];
    let line = node
        .sym
        .map_or(1, |s| file.facts.symbols[s as usize].start_line);
    let symbol = changed.get(&node).copied();
    let status = match symbol.map(|id| &ctx.symbols[id]) {
        None => FlowStatus::Unchanged,
        Some(s) => match s.change {
            Change::Added => FlowStatus::New,
            Change::Moved => FlowStatus::Moved,
            _ => FlowStatus::Modified,
        },
    };
    let note = symbol.and_then(|id| note(&ctx.symbols[id]));
    let mentions = symbol
        .map(|id| {
            let from = ctx
                .edges
                .iter()
                .filter(|e| e.from == id && e.kind == EdgeKind::Mention);
            from.map(|e| e.to).collect()
        })
        .unwrap_or_default();
    FlowNode {
        label: node_label(ctx, node),
        path: file.path.clone(),
        line,
        status,
        symbol,
        note,
        mentions,
        repeated: false,
        children: Vec::new(),
    }
}

/// Signature changes, or the cosmetic nature of a modification.
fn note(symbol: &ChangedSymbol) -> Option<String> {
    if let Some(nature) = symbol.nature {
        return Some(format!("{nature:?} only").to_ascii_lowercase());
    }
    let summary = symbol.summary.as_ref()?;
    let changes: Vec<&str> = summary.signature.iter().map(|c| c.text.as_str()).collect();
    (!changes.is_empty() && symbol.kind != SymbolKind::Variable).then(|| changes.join(" · "))
}

struct TreeBuilder<'a> {
    ctx: &'a FlowContext<'a>,
    useful: &'a HashSet<Node>,
    changed: &'a HashMap<Node, usize>,
    /// Nodes already expanded in this flow; later occurrences are not expanded again.
    expanded: HashSet<Node>,
    budget: usize,
}

impl TreeBuilder<'_> {
    fn node(&mut self, node: Node, depth: usize) -> FlowNode {
        let mut tree = leaf(self.ctx, node, self.changed);
        self.budget = self.budget.saturating_sub(1);
        if !self.expanded.insert(node) {
            tree.repeated = true;
            return tree;
        }
        if depth >= MAX_DEPTH || self.budget == 0 {
            return tree;
        }
        let callees = self.ctx.graph.calls.get(&node).cloned().unwrap_or_default();
        for (callee, _) in callees.into_iter().filter(|(c, _)| self.useful.contains(c)) {
            if self.budget == 0 {
                break;
            }
            tree.children.push(self.node(callee, depth + 1));
        }
        tree
    }
}
