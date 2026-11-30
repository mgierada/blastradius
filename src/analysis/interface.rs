//! Interface changes: what a user of the code sees change, before any implementation detail.

use crate::diff::LineKind;
use crate::lang::{Exposure, ExposureKind, SymbolKind};
use crate::model::{Change, ChangedSymbol, Delta, HunkReport, InterfaceChange, InterfaceKind};

use super::ChangedFile;
use super::changes::{ChangeSet, Loc, SymbolChange};

/// Infrastructure files, matched on the file name or path.
const INFRA_NAMES: &[&str] = &["Dockerfile", "docker-compose", "compose.y", "Containerfile"];
const INFRA_EXTENSIONS: &[&str] = &[".sql", ".tf"];
const INFRA_DIRS: &[&str] = &[".github/workflows/", "k8s/", "helm/", "deploy/"];
/// Dependency manifests whose changed lines name packages.
const DEPENDENCY_FILES: &[&str] = &["pyproject.toml", "requirements", "setup.cfg"];

/// All interface changes, grouped by kind.
pub fn interface_changes(
    files: &[ChangedFile],
    set: &ChangeSet,
    symbols: &[ChangedSymbol],
    hunks: &[HunkReport],
) -> Vec<InterfaceChange> {
    let mut changes: Vec<InterfaceChange> = Vec::new();
    for (id, change) in set.changes.iter().enumerate() {
        match exposure_change(files, change, &symbols[id]) {
            Some(found) => changes.push(found),
            None => changes.extend(api_change(symbols, &symbols[id])),
        }
        changes.extend(member_exposures(files, change, &symbols[id]));
    }
    for hunk in hunks {
        let name = hunk.path.rsplit('/').next().unwrap_or(&hunk.path);
        if name == "Makefile" || name.ends_with(".mk") {
            changes.extend(make_targets(hunk));
        } else if DEPENDENCY_FILES.iter().any(|d| name.starts_with(d)) {
            changes.extend(dependencies(hunk));
        }
    }
    changes.extend(infra_files(symbols, hunks));
    changes.sort_by(|a, b| {
        (a.kind, a.delta, &a.path, &a.name).cmp(&(b.kind, b.delta, &b.path, &b.name))
    });
    changes.dedup_by(|a, b| a.kind == b.kind && a.name == b.name && a.detail == b.detail);
    changes
}

fn exposure_at(files: &[ChangedFile], loc: Option<Loc>, head: bool) -> Option<Exposure> {
    let loc = loc?;
    let file = &files[loc.file];
    let facts = if head {
        file.head.as_deref()?
    } else {
        file.base.as_deref()?
    };
    file.lang?.exposure(facts, loc.sym)
}

/// A command, route or setting added, removed or with changed options or default.
fn exposure_change(
    files: &[ChangedFile],
    change: &SymbolChange,
    symbol: &ChangedSymbol,
) -> Option<InterfaceChange> {
    let before = exposure_at(files, change.base, false);
    let after = exposure_at(files, change.head, true);
    let (delta, exposure, detail) = match (&before, &after) {
        (None, Some(new)) => (Delta::Added, new, describe_new(new)),
        (Some(old), None) => (Delta::Removed, old, String::new()),
        (Some(old), Some(new)) => (Delta::Changed, new, describe_change(old, new)?),
        (None, None) => return None,
    };
    let kind = match exposure.kind {
        ExposureKind::Command => InterfaceKind::Command,
        ExposureKind::Route => InterfaceKind::Route,
        ExposureKind::Setting => InterfaceKind::Setting,
    };
    Some(InterfaceChange {
        kind,
        delta,
        name: exposure.name.clone(),
        detail,
        path: symbol.path.clone(),
        line: symbol.head.or(symbol.base).map_or(0, |r| r.start),
        symbol: Some(symbol.id),
    })
}

fn describe_new(exposure: &Exposure) -> String {
    match &exposure.default {
        Some(default) => format!("default {default}"),
        None => exposure.options.join(" "),
    }
}

/// Exposures nested in an added or removed definition (e.g. the fields of a new settings class),
/// which are folded into that definition's change.
fn member_exposures(
    files: &[ChangedFile],
    change: &SymbolChange,
    symbol: &ChangedSymbol,
) -> Vec<InterfaceChange> {
    let (loc, head, delta) = match (change.change, change.head, change.base) {
        (Change::Added, Some(loc), _) => (loc, true, Delta::Added),
        (Change::Deleted, _, Some(loc)) => (loc, false, Delta::Removed),
        _ => return Vec::new(),
    };
    let file = &files[loc.file];
    let (Some(lang), Some(facts)) = (
        file.lang,
        if head {
            file.head.as_deref()
        } else {
            file.base.as_deref()
        },
    ) else {
        return Vec::new();
    };
    let nested = |mut sym: u32| {
        while let Some(parent) = facts.symbols[sym as usize].parent {
            if parent == loc.sym {
                return true;
            }
            sym = parent;
        }
        false
    };
    (0..facts.symbols.len() as u32)
        .filter(|&sym| nested(sym))
        .filter_map(|sym| {
            let exposure = lang.exposure(facts, sym)?;
            let member = &facts.symbols[sym as usize];
            Some(InterfaceChange {
                kind: match exposure.kind {
                    ExposureKind::Command => InterfaceKind::Command,
                    ExposureKind::Route => InterfaceKind::Route,
                    ExposureKind::Setting => InterfaceKind::Setting,
                },
                delta,
                detail: if delta == Delta::Added {
                    describe_new(&exposure)
                } else {
                    String::new()
                },
                name: exposure.name,
                path: symbol.path.clone(),
                line: member.start_line,
                symbol: Some(symbol.id),
            })
        })
        .collect()
}

/// `None` when nothing user-visible changed (e.g. only the implementation did).
fn describe_change(old: &Exposure, new: &Exposure) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if old.name != new.name {
        parts.push(format!("renamed from {}", old.name));
    }
    let added = new
        .options
        .iter()
        .filter(|o| !old.options.contains(o))
        .map(|o| format!("+{o}"));
    let removed = old
        .options
        .iter()
        .filter(|o| !new.options.contains(o))
        .map(|o| format!("-{o}"));
    parts.extend(added.chain(removed));
    if old.default != new.default {
        let show = |d: &Option<String>| d.clone().unwrap_or_else(|| "∅".to_string());
        parts.push(format!(
            "default {} → {}",
            show(&old.default),
            show(&new.default)
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Public API: removed definitions, changed signatures, new fields on existing classes and
/// changed constants. Private names (any `_`-prefixed part), tests and new modules are skipped.
fn api_change(symbols: &[ChangedSymbol], symbol: &ChangedSymbol) -> Option<InterfaceChange> {
    let private = symbol.qualname.split('.').any(|part| part.starts_with('_'));
    // `name#2`: a duplicate definition in one file; which copy "changed" is not meaningful.
    let duplicate = symbol.qualname.contains('#');
    let code = matches!(
        symbol.kind,
        SymbolKind::Function | SymbolKind::Method | SymbolKind::Class | SymbolKind::Variable
    );
    if private || duplicate || symbol.is_test || !code {
        return None;
    }
    let (delta, detail) = match symbol.change {
        Change::Deleted => (Delta::Removed, String::new()),
        Change::Modified => (Delta::Changed, api_detail(symbol)?),
        Change::Added if new_field_of_existing_class(symbols, symbol) => {
            (Delta::Added, symbol.signature.clone().unwrap_or_default())
        }
        _ => return None,
    };
    Some(InterfaceChange {
        kind: InterfaceKind::Api,
        delta,
        name: symbol.qualname.clone(),
        detail,
        path: symbol.path.clone(),
        line: symbol.head.or(symbol.base).map_or(0, |r| r.start),
        symbol: Some(symbol.id),
    })
}

fn api_detail(symbol: &ChangedSymbol) -> Option<String> {
    let signature = &symbol.summary.as_ref()?.signature;
    if !signature.is_empty() {
        return Some(
            signature
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<&str>>()
                .join(" · "),
        );
    }
    // Constants: value changes matter to users; ordinary variables are implementation.
    let constant = symbol.kind == SymbolKind::Variable
        && !symbol.qualname.contains('.')
        && symbol
            .qualname
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    (constant && symbol.nature.is_none()).then(|| "value changed".to_string())
}

fn new_field_of_existing_class(symbols: &[ChangedSymbol], symbol: &ChangedSymbol) -> bool {
    let Some((class, _)) = symbol.qualname.rsplit_once('.') else {
        return false;
    };
    let class_added = symbols
        .iter()
        .any(|s| s.path == symbol.path && s.qualname == class && s.change == Change::Added);
    symbol.kind == SymbolKind::Variable && !class_added
}

/// Targets defined or removed in a Makefile hunk, and targets whose recipe changed. Hunk lines are
/// walked in order (context included) to know which target each changed recipe line belongs to.
fn make_targets(hunk: &HunkReport) -> Vec<InterfaceChange> {
    let mut found: Vec<InterfaceChange> = Vec::new();
    let mut current: Option<String> = target_definition(&hunk.hunk.header).map(|(t, _)| t);
    for line in &hunk.hunk.lines {
        if let Some((target, description)) = target_definition(&line.text) {
            if line.kind != LineKind::Context {
                let delta = if line.kind == LineKind::Added {
                    Delta::Added
                } else {
                    Delta::Removed
                };
                found.push(make_change(
                    hunk,
                    delta,
                    target.clone(),
                    description,
                    line.new_line.or(line.old_line),
                ));
            }
            current = Some(target);
            continue;
        }
        let recipe = line.kind != LineKind::Context && line.text.starts_with('\t');
        if let Some(target) = current.clone().filter(|_| recipe) {
            let line = line.new_line.or(line.old_line);
            found.push(make_change(
                hunk,
                Delta::Changed,
                target,
                "recipe changed".into(),
                line,
            ));
        }
    }
    // One entry per target: added and removed definitions make a changed one, and a recipe
    // change of a new target is part of adding it.
    let mut merged: Vec<InterfaceChange> = Vec::new();
    for change in found {
        match merged.iter_mut().find(|c| c.name == change.name) {
            Some(existing) if existing.delta != change.delta && change.delta != Delta::Changed => {
                existing.delta = Delta::Changed;
            }
            Some(_) => {}
            None => merged.push(change),
        }
    }
    merged
}

fn make_change(
    hunk: &HunkReport,
    delta: Delta,
    target: String,
    detail: String,
    line: Option<u32>,
) -> InterfaceChange {
    InterfaceChange {
        kind: InterfaceKind::MakeTarget,
        delta,
        name: target,
        detail,
        path: hunk.path.clone(),
        line: line.unwrap_or(hunk.hunk.new_start),
        symbol: hunk.symbols.first().copied(),
    }
}

/// `name: deps ## description` → (name, description). Variables and special targets are not
/// targets.
fn target_definition(text: &str) -> Option<(String, String)> {
    if text.starts_with(['\t', ' ', '#', '.']) {
        return None;
    }
    let (name, rest) = text.split_once(':')?;
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./%".contains(c))
        && !rest.starts_with('=');
    let description = rest
        .split_once("##")
        .map_or("", |(_, d)| d.trim_start_matches('@').trim());
    valid.then(|| (name.to_string(), description.to_string()))
}

/// Packages on changed lines of a dependency manifest, plus new dependency groups. Lines are
/// walked in order (context included) to know the TOML section or array they are in, so only
/// dependency lists count (not e.g. `markers = [...]`).
fn dependencies(hunk: &HunkReport) -> Vec<InterfaceChange> {
    let toml = hunk.path.ends_with(".toml") || hunk.path.ends_with(".cfg");
    let mut section = String::new();
    let mut array: Option<String> = array_key(&hunk.hunk.header);
    let mut found: Vec<InterfaceChange> = Vec::new();
    for line in &hunk.hunk.lines {
        let text = line.text.trim();
        if text.starts_with('[') && text.ends_with(']') && !text.contains('"') {
            section = text.to_string();
            array = None;
        }
        let key = array_key(text);
        let in_list = !toml
            || section.contains("dependency-groups")
            || section.contains("optional-dependencies")
            || key.as_deref().or(array.as_deref()) == Some("dependencies");
        if line.kind != LineKind::Context && in_list {
            let delta = if line.kind == LineKind::Added {
                Delta::Added
            } else {
                Delta::Removed
            };
            let at = line.new_line.or(line.old_line).unwrap_or(0);
            let group = key.clone().filter(|k| k != "dependencies" && toml);
            if let Some(group) = &group {
                found.push(dependency(
                    hunk,
                    delta,
                    format!("group {group}"),
                    String::new(),
                    at,
                ));
            }
            for (name, version) in package_specs(text, toml) {
                let detail = group
                    .as_ref()
                    .map_or(version.clone(), |g| format!("{version} (group {g})"));
                found.push(dependency(hunk, delta, name, detail.trim().to_string(), at));
            }
        }
        if key.is_some() && !text.ends_with(']') {
            array = key;
        } else if text.starts_with(']') {
            array = None;
        }
    }
    // A package removed and re-added (version bump) is one change.
    let mut merged: Vec<InterfaceChange> = Vec::new();
    for change in found {
        if let Some(existing) = merged.iter_mut().find(|c| c.name == change.name) {
            existing.delta = Delta::Changed;
            if change.delta == Delta::Added {
                existing.detail = change.detail;
            }
            continue;
        }
        merged.push(change);
    }
    merged
}

fn dependency(
    hunk: &HunkReport,
    delta: Delta,
    name: String,
    detail: String,
    line: u32,
) -> InterfaceChange {
    InterfaceChange {
        kind: InterfaceKind::Dependency,
        delta,
        name,
        detail,
        path: hunk.path.clone(),
        line,
        symbol: hunk.symbols.first().copied(),
    }
}

/// `embeddings = [...` → `embeddings`.
fn array_key(text: &str) -> Option<String> {
    let (key, rest) = text.split_once('=')?;
    let key = key.trim();
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (plain && rest.trim_start().starts_with('[')).then(|| key.to_string())
}

/// Package specs on a line: quoted strings in TOML, the whole line in requirements files.
fn package_specs(text: &str, toml: bool) -> Vec<(String, String)> {
    let specs: Vec<&str> = if toml {
        text.split('"').skip(1).step_by(2).collect()
    } else if text.starts_with('#') || text.starts_with('-') {
        Vec::new()
    } else {
        vec![text]
    };
    specs.into_iter().filter_map(package_spec).collect()
}

/// `psycopg[binary]>=3.2` → (`psycopg[binary]`, `>=3.2`).
fn package_spec(spec: &str) -> Option<(String, String)> {
    let spec = spec.split(" @ ").next()?.trim();
    let split = spec
        .find(|c: char| "<>=!~; ".contains(c))
        .unwrap_or(spec.len());
    let (name, version) = spec.split_at(split);
    let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.[],".contains(c));
    valid.then(|| (name.to_string(), version.trim().to_string()))
}

/// Infrastructure files (compose, Dockerfile, SQL, CI, Terraform) with what they declare.
fn infra_files(symbols: &[ChangedSymbol], hunks: &[HunkReport]) -> Vec<InterfaceChange> {
    let files = symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::File && is_infra(&s.path));
    files
        .map(|file| {
            let declared: Vec<String> = hunks
                .iter()
                .filter(|h| h.path == file.path)
                .flat_map(|h| h.hunk.lines.iter().filter(|l| l.kind == LineKind::Added))
                .filter_map(|l| declaration(&l.text))
                .collect();
            InterfaceChange {
                kind: InterfaceKind::Infra,
                delta: match file.change {
                    Change::Added => Delta::Added,
                    Change::Deleted => Delta::Removed,
                    _ => Delta::Changed,
                },
                name: file.path.clone(),
                detail: declared.join(" · "),
                path: file.path.clone(),
                line: 1,
                symbol: Some(file.id),
            }
        })
        .collect()
}

fn is_infra(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    INFRA_NAMES.iter().any(|n| name.starts_with(n))
        || INFRA_EXTENSIONS.iter().any(|e| name.ends_with(e))
        || INFRA_DIRS.iter().any(|d| path.contains(d))
}

/// `image: x`, `CREATE TABLE x`, `FROM x` lines worth naming.
fn declaration(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if let Some(image) = trimmed.strip_prefix("image:") {
        return Some(format!("image {}", image.trim()));
    }
    if let Some(from) = trimmed.strip_prefix("FROM ") {
        return Some(format!("FROM {}", from.trim()));
    }
    let upper = trimmed.to_ascii_uppercase();
    let rest = upper.strip_prefix("CREATE ")?;
    let rest = rest.strip_prefix("OR REPLACE ").unwrap_or(rest);
    let kind = ["TABLE", "INDEX", "TRIGGER", "FUNCTION", "EXTENSION", "VIEW"]
        .into_iter()
        .find(|k| rest.starts_with(k))?;
    let after = &trimmed[trimmed.len() - rest.len() + kind.len()..];
    let after = after.trim_start();
    let after = after
        .strip_prefix("IF NOT EXISTS ")
        .or_else(|| after.strip_prefix("if not exists "))
        .unwrap_or(after);
    let name: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
        .collect();
    (!name.is_empty()).then(|| format!("{} {name}", kind.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_target_definitions() {
        assert_eq!(
            target_definition("db-up: ##@ start the database"),
            Some(("db-up".to_string(), "start the database".to_string()))
        );
        assert_eq!(target_definition("COMPOSE ?= docker compose"), None);
        assert_eq!(target_definition("X := 1"), None);
        assert_eq!(target_definition(".PHONY: db-up"), None);
        assert_eq!(target_definition("\t@uv run x"), None);
    }

    #[test]
    fn package_specs_and_groups() {
        assert_eq!(
            package_specs(
                "embeddings = [\"psycopg==3.3.9\", \"pgvector==0.5.1\"]",
                true
            ),
            vec![
                ("psycopg".into(), "==3.3.9".into()),
                ("pgvector".into(), "==0.5.1".into())
            ]
        );
        assert_eq!(
            array_key("embeddings = [\"psycopg\"]").as_deref(),
            Some("embeddings")
        );
        assert_eq!(array_key("name = \"x\""), None);
        assert_eq!(
            package_specs("argus-utils @ git+ssh://x", false),
            vec![("argus-utils".into(), String::new())]
        );
    }

    #[test]
    fn infra_declarations() {
        assert_eq!(
            declaration("    image: pgvector/pgvector:0.8.7"),
            Some("image pgvector/pgvector:0.8.7".into())
        );
        assert_eq!(
            declaration("CREATE TABLE IF NOT EXISTS gallery_crops ("),
            Some("table gallery_crops".into())
        );
        assert_eq!(
            declaration("CREATE OR REPLACE TRIGGER t_x"),
            Some("trigger t_x".into())
        );
        assert_eq!(declaration("SELECT 1"), None);
    }
}
