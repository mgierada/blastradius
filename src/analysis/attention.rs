//! "Needs attention" findings: concrete problems a reviewer should look at before anything
//! else.

use std::collections::HashSet;

use crate::diff::LineKind;
use crate::lang::{CallCheck, SymbolKind};
use crate::model::{Change, ChangedSymbol, Finding, FindingKind, HunkReport, Impact, Severity};

use super::resolve::Links;

/// Longest added-line excerpt quoted in a marker finding.
const MAX_EXCERPT: usize = 100;
/// Debugger leftovers (warning).
const DEBUGGER_MARKERS: &[&str] = &[
    "breakpoint()",
    "pdb.set_trace(",
    "ipdb.set_trace(",
    "debugger;",
];
/// Reminder markers (note); matched as whole uppercase words.
const NOTE_MARKERS: &[&str] = &["TODO", "FIXME", "XXX", "HACK"];

/// All findings, most severe first.
pub fn findings(symbols: &[ChangedSymbol], links: &Links, hunks: &[HunkReport]) -> Vec<Finding> {
    let mut found: Vec<Finding> = Vec::new();
    found.extend(dangling_imports(symbols, links));
    let imported: HashSet<(String, usize)> = links
        .dangling_imports
        .iter()
        .map(|i| (i.path.clone(), i.target))
        .collect();
    found.extend(dangling_references(symbols, links, &imported));
    found.extend(broken_calls(symbols, links));
    found.extend(markers(hunks));
    found.sort_by(|a, b| {
        (a.severity, &a.path, a.line, &a.message).cmp(&(b.severity, &b.path, b.line, &b.message))
    });
    found.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.message == b.message);
    found
}

fn short_name(symbol: &ChangedSymbol) -> &str {
    symbol
        .qualname
        .rsplit('.')
        .next()
        .unwrap_or(&symbol.qualname)
}

/// Where a removed name went: its new location when moved, or a likely rename (an added
/// definition of the same kind in the same file whose name extends or shortens the old one).
fn successor_hint(symbols: &[ChangedSymbol], target: &ChangedSymbol) -> String {
    if target.change == Change::Moved {
        return format!(" (moved to `{}`)", target.path);
    }
    let old = short_name(target);
    let renamed = symbols.iter().find(|s| {
        let new = short_name(s);
        s.change == Change::Added
            && s.path == target.path
            && s.kind == target.kind
            && new != old
            && (new.starts_with(old) || old.starts_with(new))
    });
    renamed.map_or_else(String::new, |s| {
        format!(" (renamed to `{}`?)", short_name(s))
    })
}

fn dangling_imports(symbols: &[ChangedSymbol], links: &Links) -> Vec<Finding> {
    links
        .dangling_imports
        .iter()
        .map(|import| {
            let target = &symbols[import.target];
            Finding {
                kind: FindingKind::DanglingImport,
                severity: Severity::Error,
                path: import.path.clone(),
                line: import.line,
                message: format!(
                    "imports `{}`, which this branch removes{}",
                    import.name,
                    successor_hint(symbols, target)
                ),
                symbol: Some(import.target),
            }
        })
        .collect()
}

/// Unchanged code still using a removed name. Skipped where the file's import of that name is
/// already reported: the import is the root cause.
fn dangling_references(
    symbols: &[ChangedSymbol],
    links: &Links,
    imported: &HashSet<(String, usize)>,
) -> Vec<Finding> {
    let all = links.impact.iter().flatten();
    let dangling = all.filter(|i| i.dangling && !imported.contains(&(i.path.clone(), i.target)));
    dangling
        .map(|impact| {
            let target = &symbols[impact.target];
            Finding {
                kind: FindingKind::DanglingReference,
                severity: Severity::Error,
                path: impact.path.clone(),
                line: impact.line,
                message: format!(
                    "`{}` still uses `{}`, which this branch removes{}",
                    impact.qualname.as_deref().unwrap_or("<module>"),
                    short_name(target),
                    successor_hint(symbols, target)
                ),
                symbol: Some(impact.target),
            }
        })
        .collect()
}

fn broken_calls(symbols: &[ChangedSymbol], links: &Links) -> Vec<Finding> {
    let from_impact = links.impact.iter().flatten().filter_map(|impact: &Impact| {
        let caller = impact.qualname.as_deref().unwrap_or("<module>");
        broken_call(
            symbols,
            impact.target,
            &impact.path,
            impact.line,
            caller,
            &impact.call_check,
        )
    });
    let changed_callers = links
        .edges
        .iter()
        .filter(|e| symbols[e.from].change != Change::Deleted);
    let from_edges = changed_callers.filter_map(|edge| {
        let caller = &symbols[edge.from];
        let line = caller.head.map_or(0, |r| r.start);
        broken_call(
            symbols,
            edge.to,
            &caller.path,
            line,
            &caller.qualname,
            &edge.call_check,
        )
    });
    from_impact.chain(from_edges).collect()
}

fn broken_call(
    symbols: &[ChangedSymbol],
    target: usize,
    path: &str,
    fallback_line: u32,
    caller: &str,
    check: &Option<CallCheck>,
) -> Option<Finding> {
    let Some(CallCheck::Broken { reason }) = check else {
        return None;
    };
    let (line, reason) = split_line_prefix(reason).unwrap_or((fallback_line, reason.as_str()));
    let callee = &symbols[target];
    let callee = if callee.kind == SymbolKind::Method && short_name(callee) == "__init__" {
        callee.qualname.trim_end_matches(".__init__")
    } else {
        short_name(callee)
    };
    Some(Finding {
        kind: FindingKind::BrokenCall,
        severity: Severity::Error,
        path: path.to_string(),
        line,
        message: format!("`{caller}` calls `{callee}(…)`: {reason}"),
        symbol: Some(target),
    })
}

/// `line 181: unexpected …` → (181, "unexpected …").
fn split_line_prefix(reason: &str) -> Option<(u32, &str)> {
    let rest = reason.strip_prefix("line ")?;
    let (number, text) = rest.split_once(": ")?;
    Some((number.parse().ok()?, text))
}

fn markers(hunks: &[HunkReport]) -> Vec<Finding> {
    let mut found: Vec<Finding> = Vec::new();
    for hunk in hunks {
        let added = hunk.hunk.lines.iter().filter(|l| l.kind == LineKind::Added);
        for line in added {
            let Some(severity) = marker_severity(&line.text) else {
                continue;
            };
            found.push(Finding {
                kind: FindingKind::Marker,
                severity,
                path: hunk.path.clone(),
                line: line.new_line.unwrap_or(0),
                message: excerpt(line.text.trim()),
                symbol: hunk.symbols.first().copied(),
            });
        }
    }
    found
}

fn marker_severity(text: &str) -> Option<Severity> {
    if DEBUGGER_MARKERS.iter().any(|m| text.contains(m)) {
        return Some(Severity::Warning);
    }
    let words = text.split(|c: char| !c.is_ascii_alphanumeric());
    words
        .into_iter()
        .any(|w| NOTE_MARKERS.contains(&w))
        .then_some(Severity::Note)
}

fn excerpt(text: &str) -> String {
    if text.chars().count() <= MAX_EXCERPT {
        return text.to_string();
    }
    let cut: String = text.chars().take(MAX_EXCERPT - 1).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_markers() {
        assert_eq!(
            marker_severity("    # TODO: Do I need this?"),
            Some(Severity::Note)
        );
        assert_eq!(marker_severity("    breakpoint()"), Some(Severity::Warning));
        assert_eq!(marker_severity("    todos = load()"), None);
        assert_eq!(marker_severity("    PHOTODO = 1"), None);
    }

    #[test]
    fn splits_line_prefix() {
        assert_eq!(split_line_prefix("line 181: bad kw"), Some((181, "bad kw")));
        assert_eq!(split_line_prefix("bad kw"), None);
    }
}
