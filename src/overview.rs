//! The review overview: needs attention → interface changes → flows → side changes → tests.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::model::{
    Change, ChangedSymbol, ConfigLink, Delta, Flow, FlowNode, FlowStatus, InterfaceKind, Report,
    Severity,
};

const RULE_WIDTH: usize = 88;

/// Render the overview as plain text.
pub fn render_overview(report: &Report) -> String {
    let mut out = String::new();
    attention(&mut out, report);
    interface(&mut out, report);
    flows(&mut out, report);
    configs(&mut out, report);
    side_changes(&mut out, report);
    tests(&mut out, report);
    out
}

fn section(out: &mut String, title: &str) {
    let rule = "━".repeat(RULE_WIDTH.saturating_sub(title.chars().count() + 4));
    let _ = writeln!(out, "\n━━ {title} {rule}");
}

fn attention(out: &mut String, report: &Report) {
    if report.attention.is_empty() {
        return;
    }
    section(out, "NEEDS ATTENTION");
    for finding in &report.attention {
        let mark = match finding.severity {
            Severity::Error => '✗',
            Severity::Warning => '!',
            Severity::Note => '⚑',
        };
        let _ = writeln!(
            out,
            " {mark} {}:{}  {}",
            finding.path, finding.line, finding.message
        );
    }
}

fn interface(out: &mut String, report: &Report) {
    if report.interface.is_empty() {
        return;
    }
    section(out, "INTERFACE CHANGES");
    for change in &report.interface {
        let kind = match change.kind {
            InterfaceKind::Command => "CLI",
            InterfaceKind::Route => "HTTP",
            InterfaceKind::Setting => "ENV",
            InterfaceKind::MakeTarget => "MAKE",
            InterfaceKind::Infra => "INFRA",
            InterfaceKind::Dependency => "DEPS",
            InterfaceKind::Api => "API",
        };
        let delta = match change.delta {
            Delta::Added => "+",
            Delta::Changed => "~",
            Delta::Removed => "-",
        };
        let detail = if change.detail.is_empty() {
            String::new()
        } else {
            format!("  {}", change.detail)
        };
        let _ = writeln!(out, " {kind:<5} {delta} {}{detail}", change.name);
    }
}

fn flows(out: &mut String, report: &Report) {
    if report.flows.is_empty() {
        return;
    }
    section(out, "FLOWS (◦ = unchanged code shown as context)");
    for (i, flow) in report.flows.iter().enumerate() {
        flow_block(out, report, i, flow);
    }
}

fn flow_block(out: &mut String, report: &Report, index: usize, flow: &Flow) {
    let _ = writeln!(
        out,
        "\n {} {}  ({} changes)",
        index + 1,
        flow.title,
        flow.changes.len()
    );
    for entry in &flow.entries {
        node(out, report, entry, "   ");
    }
    if !flow.also.is_empty() {
        let also: Vec<&str> = flow.also.iter().map(|n| n.label.as_str()).collect();
        let _ = writeln!(out, "   also reached from: {}", also.join("; "));
    }
}

fn node(out: &mut String, report: &Report, node: &FlowNode, indent: &str) {
    let mark = match node.status {
        FlowStatus::New => "[new]",
        FlowStatus::Modified => "[mod]",
        FlowStatus::Moved => "[moved]",
        FlowStatus::Unchanged => "◦",
    };
    let file = node.path.rsplit('/').next().unwrap_or(&node.path);
    let note = node
        .note
        .as_ref()
        .map_or(String::new(), |n| format!("  {{{n}}}"));
    let repeated = if node.repeated { "  ↑ above" } else { "" };
    let _ = writeln!(
        out,
        "{indent}{mark} {}  {file}:{}{note}{repeated}",
        node.label, node.line
    );
    for &mentioned in &node.mentions {
        let target = &report.symbols[mentioned];
        let _ = writeln!(out, "{indent}  ⚙ mentions {}", target.path);
    }
    let child_indent = format!("{indent}  ");
    for child in &node.children {
        self::node(out, report, child, &child_indent);
    }
}

/// Config files grouped by identical readers (variants of one config read by the same code).
fn configs(out: &mut String, report: &Report) {
    if report.configs.is_empty() {
        return;
    }
    section(
        out,
        "CONFIGS (changed config files and the code reading them)",
    );
    let mut groups: Vec<(Vec<&ConfigLink>, String)> = Vec::new();
    for link in &report.configs {
        let signature: String = link
            .readers
            .iter()
            .map(|r| format!("{}:{};", r.path, r.qualname))
            .collect();
        match groups.iter_mut().find(|(_, s)| *s == signature) {
            Some((links, _)) => links.push(link),
            None => groups.push((vec![link], signature)),
        }
    }
    for (links, _) in groups {
        let names: Vec<&str> = links
            .iter()
            .map(|l| l.path.rsplit('/').next().unwrap_or(&l.path))
            .collect();
        let first = links[0];
        let unread: Vec<&str> = first
            .keys
            .iter()
            .filter(|k| !k.read)
            .map(|k| k.key.as_str())
            .collect();
        let unread = if unread.is_empty() {
            String::new()
        } else {
            format!("  (not read in this repo: {})", unread.join(", "))
        };
        let title = if names.len() == 1 {
            names[0].to_string()
        } else {
            format!("{} files: {}", names.len(), names.join(", "))
        };
        let _ = writeln!(
            out,
            "\n ⚙ {title}  {} changed keys{unread}",
            first.keys.len()
        );
        for reader in &first.readers {
            let mark = if reader.symbol.is_some() {
                "[mod]"
            } else {
                "◦"
            };
            let file = reader.path.rsplit('/').next().unwrap_or(&reader.path);
            let entry = reader
                .entry
                .as_ref()
                .map_or(String::new(), |e| format!("  ⇐ {e}"));
            let _ = writeln!(
                out,
                "   ← {mark} {}  {file}:{}  {}{entry}",
                reader.qualname,
                reader.line,
                reader.keys.join(", ")
            );
        }
    }
}

fn side_changes(out: &mut String, report: &Report) {
    if report.side_changes.is_empty() {
        return;
    }
    section(out, "SIDE CHANGES (not on any flow)");
    let mut by_file: BTreeMap<&str, Vec<&ChangedSymbol>> = BTreeMap::new();
    for &id in &report.side_changes {
        let symbol = &report.symbols[id];
        by_file.entry(&symbol.path).or_default().push(symbol);
    }
    for (path, symbols) in by_file {
        let names: Vec<String> = symbols
            .iter()
            .filter(|s| s.qualname != "<file>")
            .map(|s| describe(s))
            .collect();
        let suffix = if names.is_empty() {
            String::new()
        } else {
            format!("  {}", names.join(", "))
        };
        let _ = writeln!(out, " {path}{suffix}");
    }
}

fn describe(symbol: &ChangedSymbol) -> String {
    let mark = match symbol.change {
        Change::Added => "+",
        Change::Deleted => "-",
        Change::Moved => ">",
        Change::Modified => "~",
    };
    let nature = symbol.nature.map_or(String::new(), |n| {
        format!(" ({n:?} only)").to_ascii_lowercase()
    });
    format!("{mark}{}{nature}", symbol.qualname)
}

fn tests(out: &mut String, report: &Report) {
    let mut by_file: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
    for symbol in report.symbols.iter().filter(|s| s.is_test) {
        let counts = by_file.entry(&symbol.path).or_default();
        match symbol.change {
            Change::Added => counts.0 += 1,
            Change::Deleted => counts.2 += 1,
            _ => counts.1 += 1,
        }
    }
    if by_file.is_empty() {
        return;
    }
    section(out, "TESTS");
    for (path, (added, modified, deleted)) in by_file {
        let _ = writeln!(out, " {path}  +{added} ~{modified} -{deleted}");
    }
}
