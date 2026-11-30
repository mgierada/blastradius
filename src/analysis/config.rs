//! Config ↔ code links: which code reads the keys a branch adds, changes or removes in config
//! files (YAML, JSON, TOML, INI, .env, CSV headers).
//!
//! A key is read where it appears as a schema field (`use_pseudolabelling: bool` in a pydantic
//! class), a parameter, a string key (`cfg["batch_size"]`) or an attribute (`config.batch_size`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use rayon::prelude::*;

use crate::diff::LineKind;
use crate::index::IndexedFile;
use crate::lang::{ExposureKind, Registry, SymbolKind};
use crate::model::{
    ChangedSymbol, Confidence, ConfigKey, ConfigLink, ConfigReader, Delta, Edge, EdgeKind, Finding,
    FindingKind, HunkReport, Severity,
};

use super::ChangedFile;
use super::callgraph::{CallGraph, Node};
use super::changes::{ChangeSet, Loc};

/// Files with config syntax that are not read by the code itself.
const NOT_CONFIG: &[&str] = &[
    "pyproject.toml",
    "package.json",
    "package-lock.json",
    "docker-compose",
    "compose.",
    "Cargo.toml",
    "tsconfig",
    ".pre-commit",
    "mkdocs",
    "renovate",
    ".github",
];
const CONFIG_EXTENSIONS: &[&str] = &[
    "yml",
    "yaml",
    "json",
    "toml",
    "ini",
    "cfg",
    "conf",
    "env",
    "csv",
    "properties",
];
/// Keys read by more definitions than this are too generic (`name`, `path`) to link.
const MAX_READERS_PER_KEY: usize = 10;
/// Readers listed per config file.
const MAX_READERS: usize = 8;
const MIN_KEY_LEN: usize = 3;
/// Plain-word keys (no separator) a reader must share to count without a distinctive key.
const MIN_PLAIN_KEYS: usize = 3;
/// Callers walked upwards to find the entry point reaching a reader.
const MAX_ENTRY_DEPTH: usize = 10;

/// Inputs for config linking.
pub struct ConfigContext<'a> {
    pub registry: &'a Registry,
    pub head: &'a [IndexedFile],
    pub files: &'a [ChangedFile<'a>],
    pub set: &'a ChangeSet,
    pub symbols: &'a [ChangedSymbol],
    pub hunks: &'a [HunkReport],
    pub graph: &'a CallGraph,
}

/// Links, findings for removed keys that code still reads, and edges from changed readers to
/// their config files (so flows and clusters include the configs).
pub struct ConfigReport {
    pub links: Vec<ConfigLink>,
    pub findings: Vec<Finding>,
    pub edges: Vec<Edge>,
}

/// One place a key is read.
#[derive(Debug, Clone)]
struct Occurrence {
    key: String,
    file: usize,
    /// The definition that reads it (a class for fields), `None` for module-level code.
    owner: Option<u32>,
    line: u32,
}

/// Link every changed config file's keys to the code reading them.
pub fn config_links(ctx: &ConfigContext) -> ConfigReport {
    let configs: Vec<(&ChangedSymbol, Vec<ConfigKey>)> = ctx
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::File && is_config(&s.path))
        .map(|s| (s, changed_keys(ctx.hunks, &s.path)))
        .filter(|(_, keys)| !keys.is_empty())
        .collect();
    let wanted: HashSet<&str> = configs
        .iter()
        .flat_map(|(_, k)| k.iter().map(|k| k.key.as_str()))
        .collect();
    let by_key = readers_by_key(ctx, &wanted);
    let mut report = ConfigReport {
        links: Vec::new(),
        findings: Vec::new(),
        edges: Vec::new(),
    };
    for (symbol, mut keys) in configs {
        for key in &mut keys {
            key.read = by_key.contains_key(&key.key);
        }
        let readers = group_readers(ctx, &keys, &by_key);
        report
            .findings
            .extend(removed_but_read(symbol, &keys, &readers));
        for reader in &readers {
            if let Some(changed) = reader.symbol {
                report.edges.push(Edge {
                    from: changed,
                    to: symbol.id,
                    kind: EdgeKind::Mention,
                    via: reader.keys.first().cloned(),
                    confidence: Confidence::Low,
                    hub: false,
                    call_check: None,
                    calls: Vec::new(),
                });
            }
        }
        if !readers.is_empty() {
            report.links.push(ConfigLink {
                symbol: symbol.id,
                path: symbol.path.clone(),
                keys,
                readers,
            });
        }
    }
    report
}

fn is_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    // Manifests and infrastructure are reported as interface changes, not configs of the code.
    if NOT_CONFIG.iter().any(|n| name.starts_with(n)) {
        return false;
    }
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    name.starts_with(".env") || extension.is_some_and(|e| CONFIG_EXTENSIONS.contains(&e.as_str()))
}

/// Keys on changed lines of a config file; a key both added and removed is changed.
fn changed_keys(hunks: &[HunkReport], path: &str) -> Vec<ConfigKey> {
    let extension = path
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    let mut keys: BTreeMap<String, ConfigKey> = BTreeMap::new();
    for hunk in hunks.iter().filter(|h| h.path == path) {
        for line in hunk.hunk.changed_lines() {
            let number = line.new_line.or(line.old_line).unwrap_or(0);
            let delta = if line.kind == LineKind::Added {
                Delta::Added
            } else {
                Delta::Removed
            };
            let found: Vec<String> = if extension == "csv" {
                if number == 1 {
                    csv_header(&line.text)
                } else {
                    Vec::new()
                }
            } else {
                line_key(&line.text, &extension).into_iter().collect()
            };
            for key in found.into_iter().filter(|k| k.len() >= MIN_KEY_LEN) {
                let entry = keys.entry(key.clone()).or_insert(ConfigKey {
                    key,
                    delta,
                    line: number,
                    read: false,
                });
                if entry.delta != delta {
                    entry.delta = Delta::Changed;
                }
                if delta == Delta::Added {
                    entry.line = number;
                }
            }
        }
    }
    keys.into_values().collect()
}

/// The key a config line defines: `key:` (YAML, also `- key:`), `"key":` (JSON), `key =`
/// (TOML/INI), `KEY=` (.env).
fn line_key(text: &str, extension: &str) -> Option<String> {
    let trimmed = text.trim_start().trim_start_matches("- ").trim_start();
    if trimmed.starts_with(['#', ';', '[', '/']) {
        return None;
    }
    let (raw, rest) = match extension {
        "json" => {
            let inner = trimmed.strip_prefix('"')?;
            let (key, rest) = inner.split_once('"')?;
            (key, rest.trim_start().strip_prefix(':')?)
        }
        "yml" | "yaml" => {
            let (key, rest) = trimmed.split_once(':')?;
            (key.trim_matches(['"', '\'']), rest)
        }
        _ => {
            let (key, rest) = trimmed.split_once('=')?;
            (key.trim(), rest)
        }
    };
    let _ = rest;
    is_key(raw).then(|| raw.to_string())
}

fn csv_header(text: &str) -> Vec<String> {
    text.split([',', ';', '\t'])
        .map(|c| c.trim().trim_matches('"').to_string())
        .filter(|c| is_key(c))
        .collect()
}

fn is_key(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// Every place outside tests where a wanted key is read, by key. Keys read by too many
/// definitions are dropped as generic.
fn readers_by_key(ctx: &ConfigContext, wanted: &HashSet<&str>) -> HashMap<String, Vec<Occurrence>> {
    if wanted.is_empty() {
        return HashMap::new();
    }
    let found: Vec<Occurrence> = ctx
        .head
        .par_iter()
        .enumerate()
        .filter_map(|(file, indexed)| {
            let lang = ctx.registry.by_id(indexed.lang)?;
            (!lang.is_test_path(&indexed.path)).then(|| occurrences(file, indexed, wanted))
        })
        .flatten()
        .collect();
    let mut by_key: HashMap<String, Vec<Occurrence>> = HashMap::new();
    for occurrence in found {
        by_key
            .entry(occurrence.key.clone())
            .or_default()
            .push(occurrence);
    }
    by_key.retain(|_, occurrences| {
        let owners: HashSet<(usize, Option<u32>)> =
            occurrences.iter().map(|o| (o.file, o.owner)).collect();
        owners.len() <= MAX_READERS_PER_KEY
    });
    by_key
}

fn occurrences(file: usize, indexed: &IndexedFile, wanted: &HashSet<&str>) -> Vec<Occurrence> {
    let facts = &indexed.facts;
    let mut found: Vec<Occurrence> = Vec::new();
    let mut add = |key: &str, owner: Option<u32>, line: u32| {
        found.push(Occurrence {
            key: key.to_string(),
            file,
            owner,
            line,
        });
    };
    for (i, symbol) in facts.symbols.iter().enumerate() {
        let class_field = symbol.kind == SymbolKind::Variable
            && symbol
                .parent
                .is_some_and(|p| facts.symbols[p as usize].kind == SymbolKind::Class);
        if class_field && wanted.contains(symbol.name.as_str()) {
            add(&symbol.name, symbol.parent, symbol.start_line);
        }
        let params = symbol.signature.iter().flat_map(|s| s.params.iter());
        for param in params.filter(|p| wanted.contains(p.name.as_str()) && p.name.contains('_')) {
            add(&param.name, Some(i as u32), symbol.start_line);
        }
    }
    // Plain words (`mode`, `embeddings`) only count as schema fields; as strings or attributes
    // they are mostly unrelated names.
    let distinctive =
        |key: &str| key.contains(['_', '-', '.']) || key.chars().all(|c| !c.is_ascii_lowercase());
    for string in facts
        .strings
        .iter()
        .filter(|s| wanted.contains(s.text.as_str()) && distinctive(&s.text))
    {
        add(&string.text, string.enclosing, string.line);
    }
    for r in facts.refs.iter().filter(|r| r.name.contains('.')) {
        let last = r.name.rsplit('.').next().unwrap_or(&r.name);
        if wanted.contains(last) && distinctive(last) {
            add(last, r.enclosing, r.line);
        }
    }
    found
}

/// Readers of a config file's keys, grouped by reading definition, most keys first.
fn group_readers(
    ctx: &ConfigContext,
    keys: &[ConfigKey],
    by_key: &HashMap<String, Vec<Occurrence>>,
) -> Vec<ConfigReader> {
    let mut groups: BTreeMap<(usize, Option<u32>), (u32, BTreeSet<String>)> = BTreeMap::new();
    for key in keys {
        for occurrence in by_key.get(&key.key).into_iter().flatten() {
            let group = groups
                .entry((occurrence.file, occurrence.owner))
                .or_insert((occurrence.line, BTreeSet::new()));
            group.0 = group.0.min(occurrence.line);
            group.1.insert(key.key.clone());
        }
    }
    let mut readers: Vec<ConfigReader> = groups
        .into_iter()
        .map(|((file, owner), (line, keys))| {
            let indexed = &ctx.head[file];
            let qualname = owner.map_or_else(
                || "<module>".to_string(),
                |o| indexed.facts.symbols[o as usize].qualname.clone(),
            );
            let node = Node { file, sym: owner };
            ConfigReader {
                path: indexed.path.clone(),
                line: owner.map_or(line, |o| indexed.facts.symbols[o as usize].start_line),
                qualname,
                symbol: changed_symbol(ctx, node),
                keys: keys.into_iter().collect(),
                entry: entry_reaching(ctx, node),
            }
        })
        .collect();
    // One plain word (`path`, `train`) is coincidence; a distinctive key or several plain ones
    // (`names`, `path`, `train`, `val` in a dataset schema) is a real reader.
    let distinctive = |key: &String| {
        key.contains(['_', '-', '.']) || key.chars().all(|c| !c.is_ascii_lowercase())
    };
    readers.retain(|r| r.keys.iter().any(distinctive) || r.keys.len() >= MIN_PLAIN_KEYS);
    readers.sort_by(|a, b| b.keys.len().cmp(&a.keys.len()).then(a.path.cmp(&b.path)));
    readers.truncate(MAX_READERS);
    readers
}

/// The change a head node belongs to, if any.
fn changed_symbol(ctx: &ConfigContext, node: Node) -> Option<usize> {
    let path = ctx.head[node.file].path.as_str();
    let changed_file = ctx
        .files
        .iter()
        .position(|f| f.change.new_path.as_deref() == Some(path))?;
    match node.sym {
        Some(sym) => ctx
            .set
            .head_locs
            .get(&Loc {
                file: changed_file,
                sym,
            })
            .copied(),
        None => ctx.set.modules.get(&changed_file).copied(),
    }
}

/// Nearest command, route or runnable script calling (transitively) into `start`.
fn entry_reaching(ctx: &ConfigContext, start: Node) -> Option<String> {
    let mut seen: HashSet<Node> = HashSet::from([start]);
    let mut queue: VecDeque<(Node, usize)> = VecDeque::from([(start, 0)]);
    while let Some((node, depth)) = queue.pop_front() {
        if let Some(label) = entry_label(ctx, node) {
            return Some(label);
        }
        if depth >= MAX_ENTRY_DEPTH {
            continue;
        }
        for &caller in ctx.graph.callers.get(&node).into_iter().flatten() {
            if seen.insert(caller) {
                queue.push_back((caller, depth + 1));
            }
        }
    }
    None
}

fn entry_label(ctx: &ConfigContext, node: Node) -> Option<String> {
    let indexed = &ctx.head[node.file];
    let lang = ctx.registry.by_id(indexed.lang)?;
    if lang.is_test_path(&indexed.path) {
        return None;
    }
    match node.sym {
        Some(sym) => {
            let exposure = lang.exposure(&indexed.facts, sym)?;
            match exposure.kind {
                ExposureKind::Command => Some(format!("CLI {}", exposure.name)),
                ExposureKind::Route => Some(exposure.name),
                ExposureKind::Setting => None,
            }
        }
        None if indexed.facts.runnable => Some(format!(
            "{} (script)",
            indexed.path.rsplit('/').next().unwrap_or(&indexed.path)
        )),
        None => None,
    }
}

/// A key the branch removes from a config while code still reads it.
fn removed_but_read(
    symbol: &ChangedSymbol,
    keys: &[ConfigKey],
    readers: &[ConfigReader],
) -> Vec<Finding> {
    keys.iter()
        .filter(|k| k.delta == Delta::Removed)
        .filter_map(|key| {
            let reader = readers.iter().find(|r| r.keys.contains(&key.key))?;
            Some(Finding {
                kind: FindingKind::DanglingReference,
                severity: Severity::Warning,
                path: symbol.path.clone(),
                line: key.line,
                message: format!(
                    "removes config key `{}`, still read by `{}` ({}:{})",
                    key.key, reader.qualname, reader.path, reader.line
                ),
                symbol: Some(symbol.id),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_config_lines() {
        assert_eq!(
            line_key("  use_pseudolabelling: False", "yml").as_deref(),
            Some("use_pseudolabelling")
        );
        assert_eq!(
            line_key("  - name: \"batch-27-assets\"", "yaml").as_deref(),
            Some("name")
        );
        assert_eq!(line_key("# comment: x", "yml"), None);
        assert_eq!(
            line_key("    \"batch_size\": 16,", "json").as_deref(),
            Some("batch_size")
        );
        assert_eq!(
            line_key("train_nproc_per_node = 4", "toml").as_deref(),
            Some("train_nproc_per_node")
        );
        assert_eq!(line_key("[section]", "toml"), None);
        assert_eq!(
            line_key("EMBEDDINGS_DB_URL=postgres://x", "env").as_deref(),
            Some("EMBEDDINGS_DB_URL")
        );
        assert_eq!(csv_header("task_id,brand"), vec!["task_id", "brand"]);
    }

    #[test]
    fn config_files() {
        assert!(is_config("configs/cycle_27.yml"));
        assert!(is_config(".env.local"));
        assert!(is_config("data/tasks.csv"));
        assert!(!is_config("pkg/main.py"));
    }
}
