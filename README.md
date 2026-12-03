# blastradius

Structure-aware branch comparison for code review.

`blastradius` compares two branches and explains the change the way a reviewer reads it, instead of as a
flat list of files:

1. **Needs attention** – concrete problems: calls that no longer match a changed signature, names
   this branch removes or renames that are still imported or used, added `TODO`/debugger lines.
2. **Interface changes** – what users of the code see: CLI commands and options, HTTP routes,
   settings (environment variables), make targets, infrastructure files, dependencies, public API.
3. **Flows** – how entry points (commands, routes, runnable scripts) reach the changed code,
   including the unchanged code in between, with each definition labelled new / modified /
   names-only / docs-only / formatting-only and its signature changes.
4. **Configs** – changed config files (YAML, JSON, TOML, INI, .env, CSV headers) linked to the
   code reading their keys: schema fields, parameters, `cfg["key"]`, `config.key`, with the entry
   point that reaches each reader.
5. **Side changes** and **tests** – everything not on a flow (data, lock files, unrelated edits).

Every changed definition also gets a summary (signature, calls added/removed, raise/except),
its unchanged referrers (impact) and the commits behind it. Clusters (groups of connected
changes) remain available as a secondary view.

Currently supported language: **Python**. The analysis core is language-agnostic; see
[Adding a language](#adding-a-language).

## Install

Supported platforms: macOS and Linux (glibc 2.35+, e.g. Ubuntu 22.04+, Debian 12+), arm64 and
x86_64. Requires `git` on `PATH`.

**CLI**, from crates.io (needs a Rust toolchain):

```sh
cargo install blastradius
```

or download a prebuilt binary (`blastradius-vX.Y.Z-<target>.tar.gz`, with a `.sha256` checksum) from
[GitHub Releases](https://github.com/mgierada/blastradius/releases).

**From source:**

```sh
cargo build --release   # binary: target/release/blast
```

## Usage

`blast` analyses the repository given by `--repo` (default: the **current directory**). Either run
it from inside the repository you want to review, or point at it explicitly:

```sh
# from inside the repo under review
cd ~/code/my-service
blast analyze main..my-feature

# from anywhere
blast analyze main..my-feature --repo ~/code/my-service
```

> If you see `unknown revision '<branch>'`, the branch does not exist in the repository `blast` is
> looking at. Check `--repo`, and for branches that only exist on a remote use `origin/<branch>`
> (or `git fetch` first).

### Revisions

All forms use merge-base semantics (like `git diff base...head`): only changes made on the head
side since it diverged from base are shown.

```sh
blast analyze main..feature        # range form
blast analyze main...feature       # same thing
blast analyze main feature         # two arguments
blast analyze main                 # head defaults to HEAD
blast analyze HEAD~5..HEAD         # any revision git understands
blast analyze main..origin/feature # remote branches
```

### Output formats

```sh
blast analyze main..feature                     # overview: attention, interface, flows, side changes, tests
blast analyze main..feature --clusters          # overview, then clusters with their diffs
blast analyze main..feature --format json       # compact JSON (for tools / editor plugins)
blast analyze main..feature --format json --pretty
blast analyze main..feature --format html > graph.html   # interactive graph, open in a browser
```

Example text output (abridged):

```
━━ NEEDS ATTENTION ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
 ✗ tests/test_logo_identification.py:24  imports `load_gallery`, which this branch removes (renamed to `load_gallery_from_npy_file`?)
 ✗ tests/test_logo_identification.py:181  `test_identify_brands` calls `identify_brands(…)`: unexpected keyword argument 'config'
 ⚑ predictions_analysis/logo_identification.py:123  # TODO: Do I need the gallery_searcher here as a param?

━━ INTERFACE CHANGES ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
 CLI   + ingest  <audit_dir> --min-side-px --exclude-suspects
 CLI   ~ run-predictions-highfive-urls  +--use-db
 ENV   + EMBEDDINGS_DB_URL  default "postgresql://embeddings:embeddings@localhost:5433/embeddings"
 MAKE  + db-up  start the local embedding gallery database and wait until it accepts connections
 INFRA + docker-compose.embeddings.yaml  image pgvector/pgvector:0.8.7-pg19-trixie
 DEPS  + psycopg  ==3.3.9 (group embeddings)
 API   - load_gallery

━━ FLOWS (◦ = unchanged code shown as context) ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
 2 highfive_models/predictions_analysis/main.py  (21 changes)
   [mod] CLI run-predictions-highfive-urls  main.py:113  {+use_db: UseDbOption = False}
     [mod] run_prediction_analysis  analysis.py:71  {docs only}
       [mod] _identify_brands  rfdetr_predict_and_plot.py:202  {names only}
         [mod] identify_brands  logo_identification.py:110  {+identification_config · +gallery_searcher · -config}
           [new] open_gallery_searcher  logo_identification.py:144
             [new] load_gallery_from_npy_file  logo_identification.py:199
             [new] open_pg_gallery  pg_gallery.py:110
   also reached from: CLI logo-audit (highfive_models/data_processing/fiftyone/main.py)

━━ SIDE CHANGES (not on any flow) ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
 uv.lock
```

`[new]`/`[mod]`/`[moved]` mark changed definitions, `◦` unchanged code connecting them, `↑ above`
a definition already expanded earlier in the flow, `⚙ mentions` a changed config/data file the
code names. With `--clusters`, symbol markers are `+` added, `-` deleted, `~` modified, `>` moved;
`?` marks a name-only match and `✗` a call that no longer matches the new signature.

### Options

| Option | Default | Description |
|---|---|---|
| `--repo PATH` | `.` | Repository to analyse. |
| `--format text\|json` | `text` | Output format. |
| `--pretty` | off | Pretty-print JSON. |
| `-U, --context N` | `3` | Context lines per hunk. |
| `--hub-threshold N` | `30` | Symbols with more distinct referrers than this are "hubs": their edges are reported but do not merge clusters (stops e.g. a logger from gluing everything together). |
| `--impact-limit N` | `20` | Impact entries kept per changed symbol (the total is still reported). |
| `--exclude GLOB` | — | Skip matching paths; repeatable. `node_modules`, `vendor`, `site-packages`, `.venv`, `venv`, `__pycache__` are always excluded. |
| `--max-file-size BYTES` | `1000000` | Skip larger files when indexing. |
| `--no-cache` | off | Don't read or write the index cache. |
| `--no-blame` | off | Skip per-hunk blame; noticeably faster on very large diffs. |
| `--no-diff` | off | With `--clusters`: omit hunk contents. |
| `--clusters` | off | Text output: also list clusters with their diffs. |

## Neovim plugin

Requires Neovim 0.10+ on macOS or Linux. No plugin dependencies; [diffview.nvim](https://github.com/sindrets/diffview.nvim)
is used for side-by-side diffs when installed.

### Install (lazy.nvim)

```lua
{
  "mgierada/blastradius",
  build = function() require("blastradius.install").run() end,
  cmd = { "Blast", "BlastRefresh", "BlastClose", "BlastInstall" },
  opts = {},
}
```

The build step downloads the release binary matching the plugin's version for your platform
(macOS / Linux, arm64 / x86_64), verifies its SHA-256 checksum and puts it in the plugin's `bin/`.
Without a matching release (e.g. tracking a commit between releases), or when the download fails,
it builds from source with `cargo` instead. Run `:BlastInstall` to repeat this at any time, and
`:checkhealth blastradius` to check the setup.

The plugin uses, in order: `opts.cmd`, the newest of the plugin's `bin/blast` and
`target/release/blast`, then `blast` on `PATH`. It warns when the binary's version differs from the
plugin's, and refuses reports in a format it does not understand.

### Commands

| Command | Description |
|---|---|
| `:Blast [range]` | Open a review tab for the repository of the current working directory. `range` takes the same forms as the CLI (`main..feature`, `main`, …) and completes branch names. Without it, `opts.base` or the detected default branch (`origin/HEAD`, `main`, `master`) is compared with `HEAD`. |
| `:BlastRefresh` | Re-run the analysis (viewed marks are kept). |
| `:BlastClose` | Close the review tab. |
| `:BlastInstall` | Install the binary matching the plugin (download, or build with cargo). |

### Layout

```
┌ panel ───────────────────┬ main ──────────────────────────────────────────────┐
│ ◆ Overview               │ ━━ NEEDS ATTENTION                                 │
│    1 embeddings/main.py  │  ✗ tests/test_x.py:24  imports `load_gallery` …    │
│    2 predictions…/main.py│ ━━ INTERFACE CHANGES                               │
│                          │  CLI   ~ run-predictions  +--use-db                │
│ Clusters                 │ ━━ FLOWS                                           │
│ ▸ [1] feat: move …       │  [mod] CLI run-predictions  main.py:113            │
│ ▸ [2] tests/config/ …    │    [mod] identify_brands  {+identification_config} │
│                          ├ info ──────────────────────────────────────────────┤
│                          │ identify_brands  function modified …               │
└──────────────────────────┴────────────────────────────────────────────────────┘
```

- **panel** – the overview and its flows, then clusters (groups of connected changes) as a
  secondary view.
- **main** – the overview by default. `<CR>` on a finding, interface change or flow node opens
  that definition: its summary, relations and every hunk touching it. `<BS>` returns to the
  overview. Opening a cluster from the panel shows all its hunks grouped by symbol.
- **info** – details of the definition under the cursor: relations, unchanged referrers with call
  checks (jump with `<CR>`), commits.

Files open at the reviewed head revision: the real file when that revision is checked out (so LSP
works), otherwise a read-only `blast://<sha>/<path>` buffer.

### Keys (all blastradius windows)

| Key | Action |
|---|---|
| `<CR>` | Panel: open/fold cluster, jump to symbol, diff an unanalysed file. Stack: expand symbol header / diff at hunk line. Info: jump to referrer or symbol. |
| `]c` / `[c` | Next / previous cluster |
| `]h` / `[h` | Next / previous hunk |
| `]s` / `[s` | Next / previous symbol |
| `e` | Toggle full symbol body (head version, removals interleaved) instead of hunks |
| `gd` | Side-by-side diff of the file (Diffview or built-in `diffthis`) |
| `gf` | Open the file at head in the previous tab |
| `K` | Floating symbol details |
| `x` | Toggle viewed (symbol, or whole cluster on a cluster line); kept for the session |
| `i` | Toggle info window |
| `<Tab>` | Cycle focus panel → stack → info |
| `R` | Refresh |
| `G` | ASCII graph in the main window: the flow under the cursor (overview), the focused definition's callers and callees, or the current cluster. `<CR>` on a box opens it; `G` again returns |
| `gG` | Open the interactive graph of all clusters in the browser, focused on the current one |
| `<BS>` | Back to the overview |
| `?` | Help: workflow, all key bindings (as configured) and legend in a floating window |
| `q` | Close |

### Configuration

Defaults (see `lua/blastradius/config.lua`):

```lua
require("blastradius").setup({
  cmd = nil,          -- path to the blastradius binary
  base = nil,         -- default base revision
  args = {},          -- extra CLI args, e.g. { "--no-blame", "--hub-threshold", "50" }
  panel = { width = 42 },
  info = { height = 12, enabled = true },
  diff_tool = "auto", -- "auto" | "diffview" | "builtin"
  icons = { added = "+", modified = "~", deleted = "-", moved = ">",
            expanded = "▾", collapsed = "▸", viewed = "✓" },
  keymaps = { select = "<CR>", next_cluster = "]c", prev_cluster = "[c",
              next_hunk = "]h", prev_hunk = "[h", next_symbol = "]s", prev_symbol = "[s",
              open_diff = "gd", open_file = "gf", hover = "K", expand = "e",
              toggle_info = "i", toggle_viewed = "x", focus = "<Tab>",
              refresh = "R", close = "q", graph = "gG", back = "<BS>", ascii_graph = "G", help = "?" }, -- set a key to "" to disable it
})
```

Highlight groups (`BlastAdd`, `BlastDelete`, `BlastHunkHeader`, `BlastSymbol`, `BlastImpact`, …) link
to standard groups and can be overridden; see `lua/blastradius/highlights.lua`.

## Graph view

`--format html` (or `gG` in Neovim) produces a self-contained page with an interactive graph
(cytoscape.js, loaded from cdnjs with Subresource Integrity, so the first view needs network).

- **Files** view (default): each cluster is a box holding its changed files; **Symbols** view
  shows every changed definition instead.
- Arrows: solid = code references, dashed blue = name mentions (configs, docs), dotted = shared
  rare token, red = a call that no longer matches the new signature. Nodes are coloured by change
  (added / modified / deleted / moved); tests are faded.
- Click a cluster, file or symbol for details: what changed (signature, calls, flow), links,
  unchanged referrers with call checks, commits. The cluster list on the left zooms to a cluster.
- Toggles for tests, mentions and shared tokens; search highlights matching nodes.

## How it works

1. **Index** – every supported file at the head revision is parsed with tree-sitter (in
   parallel). Files are read directly from git objects; the working tree is never touched.
2. **Detect changes** – symbols on both sides are matched by qualified name and compared by a
   hash of their own code (nested definitions excluded), so changing a method does not mark its
   class as changed. Identical bodies that disappear in one place and appear in another are
   reported as **moved**. Changed top-level code outside definitions becomes a `<module>` entry.
3. **Resolve references** across the whole repository: same-file scope (incl. `self.x`), imports
   (absolute, relative, aliased, `src/`/`lib/` layouts), wildcard imports, and finally a
   unique-name fallback for calls (low confidence).
4. **Link files by name** – files without language support (YAML/CSV configs, docs, data, lock
   files) are whole-file nodes. A changed line that mentions a changed file's name, or a
   distinctive part of it (`batch-27-assets` → `highfive_batch-27-assets.yaml`), creates a
   *mention* link; changes containing the same rare token (`cycle_59`, an MLflow run id) get a
   weaker *shared* link.
5. **Cluster** – only *calls* between non-test code merge clusters, and a newly added file is
   one unit. Everything else (tests, constants, import-only `<module>` changes, files) is then
   *attached*, never merged, in tiers of decreasing strength: references and mentions, same file,
   shared tokens, same commit (generic commits such as `fix`/`docs` are ignored). Hub symbols don't
   merge clusters. Unchanged referrers become the cluster's impact.
6. **Name** – a cluster's title is the meaningful commit subject that touched most of its files
   (a new file counts for the commit that created it; ties go to the earliest), its subtitle the
   directory, main files and central definition.
7. **Summarise** – for every changed symbol, compare the base and head syntax trees: signature
   (parameters added/removed/changed, reordering, return annotation, decorators, `async`, class
   bases), calls and other references added/removed (builtins and the symbol's own parameters are
   ignored), and control flow (`raise X`, `except X`, `yield`).
8. **Check calls** – when a symbol's signature changed (a class counts through its `__init__`),
   every call to it — from changed and unchanged code — is bound against the new signature with
   Python's rules: `ok`, `broken` (with the reason), or `unknown` (forwarded `*args`/`**kwargs`, a
   decorator that may rewrite the signature, or a callee matched by name only). Broken calls are
   listed first and never truncated. Parameters shadow module-level names, so injected values such
   as pytest fixtures are not mistaken for the functions of the same name.
9. **Classify cosmetic edits** – modified definitions whose own tokens differ only in whitespace
   (`formatting`), comments/docstrings (`docs`) or identifier names (`names`) are labelled so.
10. **Find what needs attention** – broken calls (above), imports and uses of names this branch
    removes or moves (with a "renamed to" hint), added `TODO`/`FIXME`/`HACK` and debugger lines.
11. **List interface changes** – typer/click commands and their options, routes, `BaseSettings`
    fields as environment variables, make targets, compose/SQL/Dockerfile/CI files,
    dependencies (`pyproject.toml`, requirements), public API (removed names, signature changes,
    new fields of existing classes, changed constants).
12. **Trace flows** – a call graph of the whole head revision (unchanged code included) is
    searched backwards from the changes; entry points (commands, routes, runnable scripts, else
    top-most callers) that together reach the most changes are kept, one flow per entry file.
    Constants, types and imports used by flow code count as covered; the rest are side changes.
13. **Link configs** – keys on changed lines of config files are matched, repository-wide, to
    class fields (pydantic/dataclass schemas), parameters, string keys and attribute access.
    Generic plain words count only as schema fields, keys read by more than 10 definitions are
    dropped, and a key the branch removes that code still reads is reported under attention.
    Manifests and infrastructure files (pyproject, compose) are interface changes instead.
14. **Why** – commits in the range, per file and per hunk (blame on added lines).

### Cache

Parsed facts are cached per blob in `.git/blastradius/index.db` (inside the repository's git dir, so
it's never committed and disappears with the repo). Unchanged files are parsed once and reused
across branches and runs; the first run on a large repo is the slow one. Delete the file to reset
the cache. The cache currently never shrinks.

## JSON schema

Top-level fields (see `src/model.rs`, `schema_version` = 1). Cross references are indices into
the top-level arrays.

| Field | Content |
|---|---|
| `base`, `head`, `merge_base` | Revisions and resolved SHAs. |
| `stats` | Counts: files, hunks, symbols, clusters, additions, deletions, indexed files. |
| `commits` | Commits in `merge_base..head`, oldest first (`sha`, `summary`, `body`). |
| `files` | Changed files: `path`, `old_path`, `status`, `language`, `hunks`, `commits`, `parse_errors`. |
| `hunks` | Hunks with per-line `kind`/`old_line`/`new_line`/`text`, touched `symbols`, `commits`. |
| `symbols` | Changed symbols: `path`, `qualname`, `kind`, `change`, `moved_from`, `base`/`head` line ranges, `is_test`, `ref_count`, `hub`, `nature` (`formatting`/`docs`/`names` for cosmetic modifications), head `signature` text, `summary` (`signature` changes with `kind`/`text`, `calls_added/removed`, `uses_added/removed`, `flow_added/removed`), `broken_calls`. |
| `edges` | `from` is linked to `to` (both changed symbols), with `kind` (`call`/`reference`/`mention`/`shared`), `via` (matched name or token for text links), `confidence`, `hub` and `call_check` (`{status: ok|broken|unknown, reason}`, set when `to`'s signature changed). |
| `clusters` | `title`, `subtitle`, ordered `symbols`, `hunks`, `commits`, `impact` (with `dangling` flag and `call_check`; broken first), `impact_total`. |
| `attention` | Findings: `kind` (`broken_call`/`dangling_import`/`dangling_reference`/`marker`), `severity` (`error`/`warning`/`note`), `path`, `line`, `message`, `symbol`. |
| `interface` | User-facing changes: `kind` (`command`/`route`/`setting`/`make_target`/`infra`/`dependency`/`api`), `delta` (`added`/`changed`/`removed`), `name`, `detail`, `path`, `line`, `symbol`. |
| `flows` | `title` (entry file), `entries` (call trees of `label`, `path`, `line`, `status` new/modified/moved/unchanged, `symbol`, `note`, `mentions`, `repeated`, `children`), `also` (other entries), `changes`. |
| `configs` | Changed config files: `symbol`, `path`, `keys` (`key`, `delta`, `line`, `read`), `readers` (`path`, `qualname`, `line`, `symbol` when changed, `keys`, `entry`). |
| `side_changes` | Symbol ids of changes on no flow (tests excluded). |
| `unclustered_files` | Changed files not represented by any change node (rare: e.g. a file whose only change cannot be attributed). Unsupported files appear as `file`-kind symbols. |

## Limitations

- Python only for now.
- Resolution is static and heuristic: no type inference, `self.x` does not follow inheritance,
  dynamic calls (`getattr`, dependency injection) are not seen.
- Formatting-only edits mark a symbol as modified.
- On very large ranges (dozens of commits) one dominant cluster can still form around a large
  connected refactor; tests attach to it rather than merging clusters.

## Adding a language

Implement the `Language` trait (`src/lang/mod.rs`) and register it in `Registry::new`:

- `matches` – which paths the language handles,
- `extract` – definitions, references and imports (typically tree-sitter queries, see
  `src/lang/python/*.scm`),
- `module_names` / `resolve_import` – how files map to importable names,
- optionally `scope_candidates` and `is_test_path`.

Bump `version()` whenever extraction output changes so cached facts are invalidated.

## Releasing

One version covers the crate, the binaries and the plugin (`version` in `Cargo.toml`).

1. Bump `version` in `Cargo.toml` (and `Cargo.lock` via `cargo build`), commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.

`.github/workflows/release.yml` then checks the tag matches `Cargo.toml`, builds
`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu` and
`aarch64-unknown-linux-gnu` (on Ubuntu 22.04 runners, so glibc 2.35+), publishes a GitHub Release with the tarballs,
`.sha256` files and `checksums.txt`, and runs `cargo publish` (needs the `CARGO_REGISTRY_TOKEN`
repository secret). `.github/workflows/ci.yml` runs formatting, clippy, the Rust tests and the
Neovim plugin tests on every push to `main` and every pull request.

## Development

```sh
make test        # Rust + Lua (Lua tests need mini.nvim, see Makefile)
cargo fmt
cargo clippy --all-targets
```

End-to-end tests (`tests/analyze.rs`) build throwaway git repositories and run the full analysis.

## License

MIT, see [LICENSE](LICENSE).
