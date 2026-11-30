//! Report schema emitted as JSON. This is the contract with frontends (e.g. the nvim plugin).
//!
//! All cross references are indices into the top-level arrays (`hunks`, `symbols`).

use serde::Serialize;

use crate::diff::Hunk;
use crate::git::{Commit, FileStatus};
pub use crate::lang::CallCheck;
use crate::lang::{CallArgs, SymbolKind};

/// Bump on breaking changes to the JSON layout.
pub const SCHEMA_VERSION: u32 = 1;

/// Full analysis result.
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub repo: String,
    pub base: Revision,
    pub head: Revision,
    pub merge_base: String,
    pub stats: Stats,
    /// Commits in `merge_base..head`, oldest first.
    pub commits: Vec<Commit>,
    pub files: Vec<FileReport>,
    pub hunks: Vec<HunkReport>,
    pub symbols: Vec<ChangedSymbol>,
    pub edges: Vec<Edge>,
    pub clusters: Vec<Cluster>,
    /// Changed files with no symbol-level analysis (unsupported language, excluded, etc.).
    pub unclustered_files: Vec<String>,
    /// Things a reviewer must look at first (broken calls, removed names still in use, debug
    /// leftovers), most severe first.
    /// What changes for users of the code: commands, routes, settings, make targets,
    /// infrastructure, dependencies and public API.
    pub interface: Vec<InterfaceChange>,
    /// How entry points (commands, routes, scripts) reach the changes, through unchanged code.
    pub flows: Vec<Flow>,
    /// Changes on no flow and not tests (side changes, data, lock files), by symbol id.
    pub side_changes: Vec<usize>,
    /// Changed config files and the code reading their changed keys.
    pub configs: Vec<ConfigLink>,
    pub attention: Vec<Finding>,
}

/// A changed config file (YAML, JSON, TOML, INI, .env, CSV header) and who reads its keys.
#[derive(Debug, Clone, Serialize)]
pub struct ConfigLink {
    /// The file's change node.
    pub symbol: usize,
    pub path: String,
    /// Keys on changed lines.
    pub keys: Vec<ConfigKey>,
    /// Code reading those keys, most keys first.
    pub readers: Vec<ConfigReader>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigKey {
    pub key: String,
    pub delta: Delta,
    pub line: u32,
    /// Some code in the repository reads it.
    pub read: bool,
}

/// A definition reading config keys: a schema class (fields), a function (parameters, string
/// keys, attribute access).
#[derive(Debug, Clone, Serialize)]
pub struct ConfigReader {
    pub path: String,
    pub qualname: String,
    pub line: u32,
    /// The reader's change, when the branch changes it.
    pub symbol: Option<usize>,
    pub keys: Vec<String>,
    /// Entry point (command, route, script) that reaches the reader, if any.
    pub entry: Option<String>,
}

/// Entry points of one file and the call trees through which they reach changes.
#[derive(Debug, Clone, Serialize)]
pub struct Flow {
    /// File of the entry points, e.g. `highfive_models/embeddings/main.py`.
    pub title: String,
    pub entries: Vec<FlowNode>,
    /// Other entry points reaching only changes already shown here.
    pub also: Vec<FlowNode>,
    /// Changed symbols on this flow.
    pub changes: Vec<usize>,
}

/// State of a definition on a flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowStatus {
    New,
    Modified,
    Moved,
    /// Unchanged code shown as context.
    Unchanged,
}

/// A definition on a flow and what it calls (towards changes).
#[derive(Debug, Clone, Serialize)]
pub struct FlowNode {
    /// `CLI ingest`, `GET /x`, `main.py (script)` for entries; the qualified name otherwise.
    pub label: String,
    pub path: String,
    pub line: u32,
    pub status: FlowStatus,
    /// The changed symbol this node is (or belongs to).
    pub symbol: Option<usize>,
    /// Short description: signature changes or cosmetic nature.
    pub note: Option<String>,
    /// Changed files (configs, data) this node mentions, by symbol id.
    pub mentions: Vec<usize>,
    /// Already expanded earlier in this flow; children are not repeated.
    pub repeated: bool,
    pub children: Vec<FlowNode>,
}

/// Area of a user-facing change, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceKind {
    Command,
    Route,
    Setting,
    MakeTarget,
    Infra,
    Dependency,
    Api,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Delta {
    Added,
    Changed,
    Removed,
}

/// One user-facing change.
#[derive(Debug, Clone, Serialize)]
pub struct InterfaceChange {
    pub kind: InterfaceKind,
    pub delta: Delta,
    /// Command name, `METHOD /path`, environment variable, make target, file, package, symbol.
    pub name: String,
    /// What changed, e.g. `+--use-db`, `default 10 → 30`, `CREATE TABLE gallery_crops`.
    pub detail: String,
    pub path: String,
    pub line: u32,
    pub symbol: Option<usize>,
}

/// How urgent a finding is. Ordered most severe first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// A call that no longer matches the callee's new signature.
    BrokenCall,
    /// An import of a name this branch removed or moved.
    DanglingImport,
    /// A use of a name this branch removed or moved.
    DanglingReference,
    /// Debugger call or TODO-style marker in an added line.
    Marker,
}

/// One thing that needs a reviewer's attention, at a location.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub severity: Severity,
    pub path: String,
    pub line: u32,
    pub message: String,
    /// The changed symbol the finding is about, if any.
    pub symbol: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Revision {
    pub rev: String,
    pub sha: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Stats {
    pub files: usize,
    pub hunks: usize,
    pub symbols: usize,
    pub clusters: usize,
    pub additions: usize,
    pub deletions: usize,
    pub indexed_files: usize,
}

#[derive(Debug, Serialize)]
pub struct FileReport {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub language: Option<&'static str>,
    pub hunks: Vec<usize>,
    /// Commits in range touching this file, oldest first.
    pub commits: Vec<String>,
    pub parse_errors: bool,
}

#[derive(Debug, Serialize)]
pub struct HunkReport {
    pub id: usize,
    pub path: String,
    #[serde(flatten)]
    pub hunk: Hunk,
    /// Changed symbols this hunk touches.
    pub symbols: Vec<usize>,
    /// Commits that introduced the added lines (from blame), oldest first.
    pub commits: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Moved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct Location {
    pub path: String,
    pub qualname: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

/// A changed definition, or `<module>` for top-level code outside definitions.
#[derive(Debug, Clone, Serialize)]
pub struct ChangedSymbol {
    pub id: usize,
    pub path: String,
    pub qualname: String,
    pub kind: SymbolKind,
    pub change: Change,
    pub moved_from: Option<Location>,
    pub base: Option<LineRange>,
    pub head: Option<LineRange>,
    pub is_test: bool,
    /// Distinct callers/referrers of this symbol across the head revision.
    pub ref_count: usize,
    /// Referenced so widely that its edges do not merge clusters.
    pub hub: bool,
    /// Head signature, e.g. `(url, retries=3) -> str`.
    pub signature: Option<String>,
    /// What changed inside the symbol (signature, references, control flow).
    pub summary: Option<ChangeSummary>,
    /// For modified definitions whose change is cosmetic: what kind of cosmetic.
    pub nature: Option<ChangeNature>,
    /// Calls (changed or unchanged callers) that no longer match the new signature.
    pub broken_calls: usize,
}

/// A modification that leaves behaviour alone (as far as tokens can tell).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeNature {
    /// Only whitespace and layout.
    Formatting,
    /// Only comments and docstrings (and layout).
    Docs,
    /// Only names (identifiers) differ; the code structure is identical.
    Names,
}

/// One described change of a signature.
#[derive(Debug, Clone, Serialize)]
pub struct SignatureChange {
    /// `param_added`, `param_removed`, `param_changed`, `params_reordered`, `returns`,
    /// `decorator_added`, `decorator_removed`, `async`, `base_added`, `base_removed`.
    pub kind: &'static str,
    pub text: String,
}

/// Structural description of a symbol change, derived from both versions' syntax trees.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChangeSummary {
    pub signature: Vec<SignatureChange>,
    pub calls_added: Vec<String>,
    pub calls_removed: Vec<String>,
    /// Non-call references (types, values passed around).
    pub uses_added: Vec<String>,
    pub uses_removed: Vec<String>,
    /// Control-flow markers such as `raise ValueError`.
    pub flow_added: Vec<String>,
    pub flow_removed: Vec<String>,
}

impl ChangeSummary {
    /// Whether nothing was detected.
    pub fn is_empty(&self) -> bool {
        [
            &self.calls_added,
            &self.calls_removed,
            &self.uses_added,
            &self.uses_removed,
            &self.flow_added,
            &self.flow_removed,
        ]
        .iter()
        .all(|v| v.is_empty())
            && self.signature.is_empty()
    }
}

/// A call site, kept for signature checks (not serialised).
#[derive(Debug, Clone)]
pub struct CallSite {
    pub line: u32,
    pub args: CallArgs,
    /// Callee as written, e.g. `self.repo.save`.
    pub callee: String,
}

/// How two changes are linked. Only calls are strong enough to merge clusters; the others
/// attach loose changes to clusters. Ordered weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    /// Both changes contain the same rare token (e.g. `cycle_59`), see `via`.
    Shared,
    /// `from`'s changed lines mention `to`'s file name (or a distinctive part of it).
    Mention,
    /// Type annotation, base class, decorator, value passed as argument.
    Reference,
    /// Called or instantiated.
    Call,
}

/// `from` references `to`. Both are changed symbols.
#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    /// The mentioned name or shared token, for text links.
    pub via: Option<String>,
    pub confidence: Confidence,
    pub hub: bool,
    /// Worst result of checking `from`'s calls against `to`'s new signature.
    pub call_check: Option<CallCheck>,
    #[serde(skip)]
    pub calls: Vec<CallSite>,
}

/// Unchanged code that references a changed symbol.
#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    pub path: String,
    /// Enclosing definition of the reference; `None` for module-level code.
    pub qualname: Option<String>,
    pub line: u32,
    pub target: usize,
    pub confidence: Confidence,
    /// The target no longer exists under the referenced name (deleted or moved).
    pub dangling: bool,
    /// Worst result of checking these calls against the target's new signature.
    pub call_check: Option<CallCheck>,
    #[serde(skip)]
    pub calls: Vec<CallSite>,
}

/// A logical change: connected changed symbols plus their hunks, commits and impact.
#[derive(Debug, Serialize)]
pub struct Cluster {
    pub id: usize,
    pub title: String,
    /// Where the change lives, e.g. `fiftyone/ · build.py, main.py +2`.
    pub subtitle: String,
    /// Review order: dependencies before dependents, tests last.
    pub symbols: Vec<usize>,
    pub hunks: Vec<usize>,
    pub commits: Vec<String>,
    pub impact: Vec<Impact>,
    /// Impact entries before truncation.
    pub impact_total: usize,
}
