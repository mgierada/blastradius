//! Call graph of the whole head revision, changed and unchanged code alike, used to trace how
//! entry points reach changes.

use std::collections::HashMap;

use rayon::prelude::*;

use crate::facts::{Facts, Ref};
use crate::index::IndexedFile;
use crate::lang::{Language, Registry, SymbolKind};

/// A definition, or a file's module-level code (`sym: None`). `file` indexes the head snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Node {
    pub file: usize,
    pub sym: Option<u32>,
}

/// Directed call edges in both directions.
#[derive(Default)]
pub struct CallGraph {
    /// Callees of each caller with the line of the first call, ordered by line.
    pub calls: HashMap<Node, Vec<(Node, u32)>>,
    pub callers: HashMap<Node, Vec<Node>>,
}

/// Every definition reachable by a fully qualified name, plus definitions by short name.
struct GlobalNames {
    qualified: HashMap<String, Node>,
    short: HashMap<String, Vec<Node>>,
}

impl GlobalNames {
    fn new(registry: &Registry, head: &[IndexedFile]) -> Self {
        let mut qualified: HashMap<String, Node> = HashMap::new();
        let mut short: HashMap<String, Vec<Node>> = HashMap::new();
        for (file, indexed) in head.iter().enumerate() {
            let Some(lang) = registry.by_id(indexed.lang) else {
                continue;
            };
            let modules = lang.module_names(&indexed.path);
            for (sym, symbol) in indexed.facts.symbols.iter().enumerate() {
                let node = Node {
                    file,
                    sym: Some(sym as u32),
                };
                for module in &modules {
                    qualified
                        .entry(format!("{module}.{}", symbol.qualname))
                        .or_insert(node);
                }
                short.entry(symbol.name.clone()).or_default().push(node);
            }
        }
        Self { qualified, short }
    }
}

/// Build the call graph of `head`.
pub fn build(registry: &Registry, head: &[IndexedFile]) -> CallGraph {
    let names = GlobalNames::new(registry, head);
    let edges: Vec<(Node, Node, u32)> = head
        .par_iter()
        .enumerate()
        .filter_map(|(file, indexed)| {
            let lang = registry.by_id(indexed.lang)?;
            Some(file_calls(file, indexed, lang, &names, head))
        })
        .flatten()
        .collect();
    let mut first_call: HashMap<(Node, Node), u32> = HashMap::new();
    for (caller, callee, line) in edges {
        let entry = first_call.entry((caller, callee)).or_insert(line);
        *entry = (*entry).min(line);
    }
    let mut graph = CallGraph::default();
    for ((caller, callee), line) in first_call {
        graph.calls.entry(caller).or_default().push((callee, line));
        graph.callers.entry(callee).or_default().push(caller);
    }
    for callees in graph.calls.values_mut() {
        callees.sort_by_key(|&(node, line)| (line, node));
    }
    for callers in graph.callers.values_mut() {
        callers.sort();
    }
    graph
}

/// Calls made in one file, plus class → constructor edges (calling a class runs it).
fn file_calls(
    file: usize,
    indexed: &IndexedFile,
    lang: &dyn Language,
    names: &GlobalNames,
    head: &[IndexedFile],
) -> Vec<(Node, Node, u32)> {
    let facts = &indexed.facts;
    let qualnames = facts.qualname_index();
    let resolver = Resolver {
        head,
        file,
        path: &indexed.path,
        facts,
        lang,
        qualnames: &qualnames,
        names,
    };
    // A function passed rather than called (`typer.run(main)`, `pool.submit(work)`) is a
    // callback: it runs on behalf of the caller.
    let callable = |node: Node| {
        let kind = node
            .sym
            .map(|s| head[node.file].facts.symbols[s as usize].kind);
        matches!(kind, Some(SymbolKind::Function | SymbolKind::Method))
    };
    let calls = facts.refs.iter().filter_map(|r| {
        let caller = Node {
            file,
            sym: r.enclosing,
        };
        let callee = resolver.resolve(r).filter(|&n| r.is_call || callable(n))?;
        (caller != callee).then_some((caller, callee, r.line))
    });
    let mut edges: Vec<(Node, Node, u32)> = calls.collect();
    // A class leads to its methods: instantiating it runs the constructor, and methods are
    // often called through protocols or attributes that cannot be resolved statically.
    let methods = facts
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == SymbolKind::Method);
    for (method, symbol) in methods {
        if let Some(class) = symbol.parent {
            let from = Node {
                file,
                sym: Some(class),
            };
            edges.push((
                from,
                Node {
                    file,
                    sym: Some(method as u32),
                },
                symbol.start_line,
            ));
        }
    }
    edges
}

struct Resolver<'a> {
    head: &'a [IndexedFile],
    file: usize,
    path: &'a str,
    facts: &'a Facts,
    lang: &'a dyn Language,
    qualnames: &'a HashMap<&'a str, u32>,
    names: &'a GlobalNames,
}

impl Resolver<'_> {
    fn is_class(&self, node: Node) -> bool {
        let kind = node
            .sym
            .map(|s| self.head[node.file].facts.symbols[s as usize].kind);
        kind == Some(SymbolKind::Class)
    }

    /// Same-file scope, explicit imports, wildcard imports, then a unique-name match for method
    /// calls (`obj.method()`), whose receiver type is unknown.
    fn resolve(&self, r: &Ref) -> Option<Node> {
        let enclosing = r
            .enclosing
            .map(|e| self.facts.symbols[e as usize].qualname.as_str());
        let (head, rest) = match r.name.split_once('.') {
            Some((head, rest)) => (head, Some(rest)),
            None => (r.name.as_str(), None),
        };
        let shadowed = self.facts.is_parameter(r.enclosing, head);
        if shadowed && rest.is_none() {
            return None;
        }
        let local = self.lang.scope_candidates(&r.name, enclosing);
        if let Some(&sym) = local.iter().find_map(|c| self.qualnames.get(c.as_str())) {
            return Some(Node {
                file: self.file,
                sym: Some(sym),
            });
        }
        if !shadowed {
            let bound = self
                .facts
                .imports
                .iter()
                .find(|i| i.local.as_deref() == Some(head));
            if let Some(import) = bound {
                let module = self.lang.resolve_import(self.path, import)?;
                let full = rest.map_or(module.clone(), |rest| format!("{module}.{rest}"));
                // `Model.validate()` with an inherited method: the call still uses `Model`.
                return self.names.qualified.get(&full).copied().or_else(|| {
                    let class = self.names.qualified.get(&module).copied()?;
                    (rest.is_some() && self.is_class(class)).then_some(class)
                });
            }
            let wildcards = self.facts.imports.iter().filter(|i| i.local.is_none());
            let via_wildcard = wildcards
                .filter_map(|i| self.lang.resolve_import(self.path, i))
                .find_map(|module| self.names.qualified.get(&format!("{module}.{}", r.name)));
            if let Some(node) = via_wildcard {
                return Some(*node);
            }
        }
        let method = rest.map(|rest| rest.rsplit('.').next().unwrap_or(rest))?;
        match self.names.short.get(method).map(Vec::as_slice) {
            Some([only]) => Some(*only),
            _ => None,
        }
    }
}
