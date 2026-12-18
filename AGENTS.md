# AGENTS.md - Guidelines for AI Agents and Contributors

## Code Style Guidelines

### Function Size

Breaking up large functions is only acceptable when:
- The function is too large because of code duplication
- A shared function could be created to take its place

Do NOT break up functions simply to reduce line count if:
- The function has a single, clear responsibility
- Breaking it up would reduce readability
- The flow would become harder to follow

**Example:** The `main()` function in `src/main.rs` is long but has a single responsibility (orchestrating the tmux session creation). It should only be refactored if code duplication is identified that could be extracted into shared helper functions.

---

## Current Tasks (Completed / In Progress)

### 1. ✅ Add Documentation - COMPLETED

Added module and item documentation throughout the codebase.

**Completed:**
- `src/main.rs` - Added `//!` module doc, documented `Args` struct with comprehensive docs ✅
- `src/config.rs` - Added `//!` module doc ✅, documented `ConfigError` ✅, documented `PathConf` and `ConfigConf` ✅, updated enum variant names ✅
- `src/config/schema.rs` - Added `///` docs for all structs and fields ✅
- `src/config/utils.rs` - Added `///` docs for all public functions ✅
- `src/config/postprocess.rs` - Added `//!` module doc ✅, documented `extrapolate` function ✅
- `src/tmux.rs` - Added `//!` module doc ✅, documented `Session` struct and methods ✅
- `src/tmux/command.rs` - Added `//!` module doc ✅, added docs to all functions ✅
- `src/tmux/query.rs` - Added `//!` module doc ✅, added docs to `get_windows` ✅

---

### 2. ✅ Improve Naming Conventions - COMPLETED

**Completed changes:**

| Current | Proposed | Status |
|---------|----------|--------|
| `GitWPath` | `GitWithPath` | ✅ Done |
| `GitWOPath` | `GitWithoutPath` | ✅ Done |
| `NoGitWPath` | `NoGitWithPath` | ✅ Done |
| `NoGitWOPath` | `NoGitWithoutPath` | ✅ Done |
| `path_string` | `resolve_absolute_path` | ✅ Done |
| `ConfigPostProcessError` | `ExtrapolationError` | ✅ Done |

**Note:** `no_git` field was kept as-is (no change to `use_git`).

---

### 3. ✅ Improve Error Handling - COMPLETED

**Completed:**
- ✅ Changed `panic!` in `find()` function to return `None` (error is handled)
- ✅ Changed `extrapolate()` to return `Result<ConfigSchema, ExtrapolationError>`
- ✅ Updated callers in `config.rs` to handle the `Result`
- ✅ Added `ExtrapolationFailed` variant to `ConfigError`
- ✅ Replaced `.unwrap()` on `process()` calls with `?` in `extrapolate()`

---

### 4. ✅ Add More Tests - COMPLETED (Partial)

Improve test coverage to help contributors understand expected behavior and prevent regressions.

**Completed tests added (5 new tests):**
- ✅ `test_append_path()` - Tests `append_path` with various inputs
- ✅ `test_resolve_absolute_path()` - Tests `resolve_absolute_path` with relative/absolute paths
- ✅ `test_config_serialization_roundtrip()` - Tests config serialization/deserialization
- ✅ `test_argument_conf_git_with_path()` - Tests `ArgumentConf::new()` with git + path
- ✅ `test_argument_conf_git_without_path()` - Tests `ArgumentConf::new()` with git only

**Total tests:** 8 (up from 3)

**Still could do:**
- Test `extrapolate` with each variable type (`%current_directory%`, etc.)
- Test `Session` creation (mock tmux commands where possible)

---

### 5. ✅ Create CONTRIBUTING.md - COMPLETED

Created `CONTRIBUTING.md` with guidelines for new contributors.

**Content included:**
- Development setup instructions
- Running tests: `cargo test`
- Code style guidelines
- Pull request process
- Commit message conventions

---

### 6. ✅ Sanitize Directory Names in Config Processing - COMPLETED

Added `sanitize_name()` function in `src/config/postprocess.rs` to replace problematic characters (`.`, `/`, `\`, spaces) with `_` in directory names when used as session/window identifiers.

**Why**: Tmux target format `session:window.pane` misparses `.` characters in session names, causing "can't find pane" errors.

**Changes made:**
- ✅ Added `sanitize_name()` function with documentation
- ✅ Updated `get_replacement()` to call `sanitize_name()` on all directory name replacements
- ✅ Replaces `.` with `_` (e.g., "tabscope.nvim" → "tabscope_nvim")

**Files modified:**
- `src/config/postprocess.rs` - Added function and updated `get_replacement()`

---

### 7. ✅ Fix Tmux Minimal Index Breaks Config - COMPLETED

Fixed issue where tmux `base-index` setting (e.g., set to 1) broke config setup because the code hardcoded window index "0".

**Problem**: When `base-index=1`, the first window is index 1, not 0. Hardcoded "0" references caused errors.

**Changes made:**
- ✅ Added `get_base_index()` function in `src/tmux/query.rs` to query tmux `base-index` option
- ✅ Added `base_index` field to `Session` struct in `src/tmux.rs`
- ✅ Updated `Session::new()` to query and store `base_index`
- ✅ Fixed hardcoded window index "0" in `src/main.rs` to use `session.base_index`
- ✅ Updated `Session::rename_window()` to adjust index with `base_index`

**Files modified:**
- `src/tmux/query.rs` - Added `get_base_index()` function ✅
- `src/tmux.rs` - Updated `Session` struct and methods ✅
- `src/main.rs` - Fixed hardcoded index references ✅

**Verification**:
- ✅ All 8 tests pass
- ✅ Clippy passes with no warnings
- ✅ Code formatted with `cargo fmt`

---

### 8. ✅ Author Herdr Backend Design Doc - COMPLETED

Authored a design proposal for supporting Herdr as an alternative backend alongside tmux.

**Why**: muxrs currently couples tmux concepts (session/window/pane, target strings, `base-index`, `send-keys`) through the config and orchestration layers. To support Herdr we should treat tmux as one backend behind a neutral `WorkspacePlan` + `Backend` trait with opaque handles and capability gating, rather than duplicating tmux-shaped logic.

**Changes made:**
- ✅ Created `docs/design/herdr-backend-support.md` with the full design (neutral plan, backend trait, carry-over/conditional features, command semantics, integration levels, CLI, pre-implementation cleanup, open questions about Herdr's API)

**Files modified:**
- `docs/design/herdr-backend-support.md` - New design doc ✅

**Next step:** Publish as a GitHub/Gitea issue for tracking (blocked on auth/network access from this environment).

---

### 9. ✅ Implement Backend Trait and tmux/Herdr Backends - COMPLETED

Introduced a backend-agnostic `WorkspacePlan` + `Backend` trait so muxrs can target tmux or Herdr without leaking tmux concepts into the orchestrator.

**Why**: muxrs was hard-wired to tmux (`Session`, target strings, `base-index`, `send-keys`). A `Backend` trait with opaque handles and capability gating lets Herdr be a first-class backend and keeps config/extrapolation shared.

**Changes made:**
- ✅ `src/backend.rs` - `WorkspacePlan`/`WindowPlan`/`PanePlan`, opaque `WorkspaceHandle`/`WindowHandle`/`PaneHandle`, `SplitDirection`, `CommandSpec`, `BackendCapabilities`, `BackendError`, `ExistingWorkspacePolicy`, `ApplyOutcome`, `Backend` trait, `BackendKind`, `resolve_backend` (CLI > `MUXRS_BACKEND` > config > tmux), `create_backend`, and a `FakeBackend` for tests
- ✅ `src/tmux.rs` - added `TmuxBackend` implementing `Backend`; `Session::new` no longer creates/errors (policy moved to the backend); fixed `base-index` double-add bug in `rename_window`; creation now handles races using authoritative tmux errors
- ✅ `src/tmux/command.rs` - added `kill_session`; all command helpers now inspect exit status; fixed initial-window respawn with `-k`; removed a leftover debug `println!`
- ✅ `src/tmux/query.rs` - exact `has-session` lookup distinguishes missing sessions from tmux errors
- ✅ `src/herdr.rs` - new Herdr CLI adapter (workspace/tab/pane create, split `--direction right|down`, `pane run`, focus, attach via TUI exec); lookup errors are no longer treated as absence
- ✅ `src/main.rs` - added `--backend` and `--if-exists` flags, kept `--no-attach` independent, replaced tmux-specific orchestration with `WorkspacePlan` dispatch
- ✅ `src/config/schema.rs` - added optional `backend` selector field to `ConfigSchema`
- ✅ `src/config/postprocess.rs` - preserve `backend` through extrapolation and added opt-in `%project_hash%`/`%project_hash_short%` variables
- ✅ `README.md` - documented backend selection, existence policies, safe reuse, and collision-resistant optional names

**Verification**:
- ✅ `cargo build`, `cargo clippy` (no warnings), `cargo fmt --check` clean
- ✅ `cargo test` passes (13 tests, including policy independence and stable project hash)
- ✅ End-to-end tmux runs create sessions with windows/panes via `--no-attach`
- ✅ Concurrent tmux invocations do not create duplicate sessions

**Note:** Herdr backend has now been exercised live against Herdr 0.8.2 for the lifecycle, layout, detached-process, reuse/fail, replacement, and concurrent-creation checks. The documentation confirms that the CLI/socket API covers the core muxrs integration; a Herdr extension/plugin is unnecessary. Herdr `replace` is supported and validated; tmux replacement and `reconcile` remain explicitly unsupported until their process-lifecycle semantics are defined safely.

---

### 10. ✅ Add Herdr Live Validation Tool - COMPLETED

Added `src/bin/herdr_validate.rs`, a live validator that:

- creates and verifies an isolated named Herdr session;
- validates the installed CLI and API schema;
- exercises muxrs workspace/tab/pane creation and command output;
- checks the `right`/`down` split mapping;
- checks detached pane process inspection;
- exercises `reuse`, `fail`, and concurrent creation;
- deletes only the dedicated validation session and temporary project.

The first live run against Herdr 0.8.2 found that Herdr permits multiple
workspaces with the same label. The adapter now preflights existing workspaces,
rejects ambiguous labels, and uses a per-session/per-label interprocess lock to
serialize local muxrs lookup and creation. The validator passes the lifecycle,
reuse/fail, replacement, layout, detached-process, active-tab, first-tab
directory, pane cwd/environment, cleanup, and concurrent-creation checks. Pre-existing duplicate
labels remain an explicit ambiguity. The validator also exposed and corrected
two documented CLI mismatches in `src/herdr.rs`: Herdr's workspace list command
has no `--json` flag, and `pane run` can succeed with an empty response body.
Typed response fixtures and capability narrowing are also in place.

---

### 11. ✅ Add Global Default Configuration

Added support for an optional global JSONC defaults file at
`~/.config/muxrs/global.jsonc`. It contains only cascading user-level defaults
(currently `backend`), allowing project-local values to override them. The
standard `~/.config/muxrs/muxrs.json` fallback remains the complete fallback
workspace configuration.

**Changes made:**
- ✅ Added JSONC parsing with `jsonc-parser`
- ✅ Added backend-only global default application with local-over-global precedence
- ✅ Added `config/global.jsonc` example
- ✅ Added `config/global.schema.json` JSON Schema
- ✅ Added tests for backend inheritance/override and merge behavior
- ✅ Documented global configuration and precedence in `README.md`

### 12. ✅ Fix Herdr Named-Session Attach

Fixed Herdr attachment when `HERDR_SESSION` selects a named session. Herdr CLI
commands use that environment variable, but the TUI must receive the session
explicitly with `herdr --session <name>`. muxrs now resolves the effective
session once and passes it to the TUI during attach, while reusing the same
helper for workspace locking.

---

### 13. ✅ Merge `github/main` Into the Backend Branch

Integrated the upstream GitHub feature line with the Herdr backend work on a
dedicated merge commit after the stale `d008c72` replay conflict was dropped in
favor of a full merge. The merged tree preserves both sets of behavior:

- upstream `before_script`, focus, layouts, `command_before`, environment
  cascade, multi-command panes, completions, `$schema` injection, and local
  in-directory config precedence;
- local backend selection, global backend defaults, existing-workspace
  policies, Herdr adapter, and pane working-directory/process-environment
  capabilities.

`WorkspacePlan` now carries the upstream fields into the tmux backend, and the
JSON schema plus shell completions were regenerated. Verification: `cargo fmt`,
`cargo clippy --all-targets --all-features`, and `cargo test --all-targets`
(63 tests) pass.

---

### 14. ✅ Add zmux Backend

Added a third backend that drives zmux through its CLI without changing zmux.

**Changes made:**
- ✅ `src/zmux.rs` - `ZmuxBackend` implementing `Backend`; `zmux run --string` scripts with prefixed stdout ids; session/workspace/tab creation; `cmd.tab.send` command delivery with bounded chunks; focus, replace via `cmd.session.remove`, and attach via `zmux attach`
- ✅ `src/backend.rs` - `BackendKind::Zmux`, `--socket`/`MUXRS_ZMUX_SOCKET` support through backend construction, `pane_names`/`pane_splits`/`scoped_environment_variables` capabilities, fatal named-pane validation for tmux/Herdr, and warning-only mismatch reporting for zmux
- ✅ `src/main.rs` - registered `zmux`, added `--socket`, and routed unsupported-feature warnings only to the zmux backend
- ✅ `src/config/schema.rs` / `src/config/postprocess.rs` - optional pane `name` field with variable processing and ':' sanitization
- ✅ `src/tmux.rs` / `src/herdr.rs` - capability declarations for the new flags
- ✅ `src/bin/zmux_validate.rs` - live validator using a dedicated zmux socket, marker files, and reuse/fail/replace checks
- ✅ `README.md`, global config examples/schema, shell completions, and `muxrs-schema.json` - documentation and generated artifacts updated

Mapping: muxrs session -> zmux Session, window -> Workspace, pane -> Tab. A
zmux Tab owns the PTY that a tmux pane would own. Window cwd becomes the
Workspace directory; only explicit `pane.name` becomes a Tab name. Layouts,
explicit split direction, per-pane cwd, and window/pane env overrides are
logged to stderr and skipped. Named panes are supported only by zmux and are
rejected by tmux and Herdr.

Verification: `cargo fmt`, `cargo clippy --all-targets --all-features`, and
`cargo test --all-targets` pass.

### 15. ✅ Add Configurable Existing-Workspace Policy

Added a root-level `if_exists` setting to both local `muxrs.json` and global
`global.jsonc`, plus `MUXRS_IF_EXISTS`, so users can choose the default action
when the configured workspace already exists.

**Changes made:**
- ✅ `src/config/schema.rs` - added `if_exists` to `ConfigSchema` and
  `GlobalConfigSchema`, with JSON Schema enum support for valid values
- ✅ `src/backend.rs` - added shared policy parsing, resolution (`--if-exists` >
  `MUXRS_IF_EXISTS` > local config > global config > `prompt`), and early tmux
  `replace` warning
- ✅ `src/main.rs` - made `--if-exists` absence-aware, resolved the effective
  policy before backend work, and used it for normal and `--verify` runs
- ✅ `src/config.rs` / `src/config/postprocess.rs` - merged local/global policy
  values with warn-and-skip invalid values, and preserved the field through
  extrapolation
- ✅ `config/global.jsonc`, `config/global.schema.json`, `muxrs-schema.json`,
  completions, README, and AGENTS.md - documentation and generated artifacts

Semantics: valid values are `reuse`, `fail`, `replace`, and `prompt`; `reconcile`
remains reserved and is not accepted from config or environment. Invalid config
and environment values warn and fall back to the next source. tmux `replace`
warns early but still errors if the session exists; Herdr and zmux retain their
existing replacement behavior.

### 16. ✅ Map zmux Windows to Tabs in a Single Workspace

Fixed the zmux backend creating one zmux Workspace per muxrs window. Now
each window becomes a Tab (named after the window) inside the Session's
single Workspace, and every additional pane in a window becomes a new Tab
(named after the pane, or `<window>-<n>` when unnamed), since zmux has no
splits. The window's Tab hosts its first pane, and windows declaring no
panes still get their own (empty shell) Tab. The automatic initial shell
Tab that zmux spawns with the Workspace is removed once the configured
Tabs exist, so only configured Tabs remain, and their indexes are
reassigned to start at 1 (a Tab's index stays with it when a Tab closes,
so removal alone would leave them starting at 2).

**Changes made:**
- ✅ `src/zmux.rs` - removed per-window `create_workspace`/`configure_workspace`; the sole Workspace is resolved once per Session; per-window `starting_dir` is applied with a `cd` (shell-quoted) inside each of the window's Tabs; focus targets the Tab only; the window Tab is created unconditionally so pane-less windows are not skipped; automatic initial Tab is snapshotted before creation and removed afterwards (only when at least one configured Tab was created), then remaining Tabs are reindexed to 1..N in list order via `cmd.tab.update`
- ✅ `src/bin/zmux_validate.rs` - validates exactly one Workspace holding exactly Tabs `editor`/`split`/`runner`/`shell` (the last a window with no panes) and no unnamed automatic Tab
- ✅ `README.md` / AGENTS.md - mapping and Tab-naming semantics updated

### 17. ✅ Add zmux Multiple Workspaces and Per-Tab Environment Injection

Gave zmux a native multi-Workspace model and per-Tab env injection instead of forcing everything into one Workspace.

**Changes made:**
- ✅ `src/config/schema.rs` - top-level `zmux.workspaces` registry (`name`, `starting_dir`, `set_active` mirroring windows) and per-window `workspace` reference; ignored by non-zmux backends
- ✅ `src/config/postprocess.rs` - variable extrapolation and name sanitization for workspace names, references, and workspace directories
- ✅ `src/backend.rs` - `ZmuxWorkspacePlan` and `WindowPlan.workspace` carried through `WorkspacePlan`; zmux now reports per-pane working directories, per-pane environment, and scoped environment as supported
- ✅ `src/zmux.rs` - first declared Workspace (or `main` when none declared) is the default: the automatic Workspace is renamed and re-directory-ed in place and unreferenced windows land there; undeclared references auto-create with the session directory and log to the terminal; declared-but-unreferenced Workspaces are still created; per-Workspace automatic Tab removal and reindexing; Tab env injected at creation with session < window < pane precedence; per-Tab `starting_dir` applied via `cd` on top of the Workspace directory; focus is the last explicit `set_active`/`focus` (workspace/window/pane) or the first Tab of the first Workspace
- ✅ `src/bin/zmux_validate.rs` - validates two Workspaces (`work` with `editor`/`split`/`shell`, `extra` with `runner`), no automatic Tabs, and session+window<pane env precedence via marker files
- ✅ `README.md` / `muxrs-schema.json` / AGENTS.md - documentation and regenerated schema

Verification: `cargo fmt`, `cargo clippy --all-targets --all-features`, and `cargo test` (88 tests) pass; `zmux_validate` passes live against a dedicated zmux Server; tmux end-to-end run confirms `zmux.*` fields are ignored.

## Future Tasks (Not Immediately Implemented)

### Simplifying Config Resolution

**Current flow:**
```
Args → ArgumentConf → PathConf/ConfigConf → get_config_path → get_config
```

**Consideration:** The `ArgumentConf`, `PathConf`, and `ConfigConf` types add complexity. Consider whether this abstraction is necessary or if the logic from `get_config_path` could be moved directly into `get_config` for simplicity.

**Note:** This is a future consideration and should not be implemented as part of the current work.

### Herdr Backend Support

The core Herdr backend is implemented and tracked by
`docs/design/herdr-backend-support.md`. Herdr is a terminal workspace manager
("the runtime your coding agents live on") whose model maps 1:1 onto muxrs:
muxrs `session` -> Herdr **workspace**, `window` -> Herdr **tab**, `pane` ->
Herdr **pane**. Herdr exposes stable opaque IDs (`w1`/`w1:t1`/`w1:p1`), a JSON
CLI, and a socket API — exactly the handle model the design calls for.

Core Herdr validation, CLI/API contract hardening, first-tab directory
handling, pane cwd/environment schema support, cleanup semantics, and capability
accuracy are complete and documented in `docs/design/herdr-backend-follow-up.md`.
The remaining optional advanced work includes reconciliation, output waits,
worktree integration, notifications, and configurable named Herdr session
selection. A Herdr extension/plugin is most likely unnecessary because
the CLI/socket API already covers the core backend operations.

Backends should be selected via `--backend` (CLI flag > `MUXRS_BACKEND` > config > default tmux). Selector names are case-insensitive. Invalid CLI selectors fail normal execution; invalid environment selectors are ignored; invalid config selectors warn and fall back to tmux. `--verify` warns about every invalid selector but still succeeds, without checking backend installation. Do not default to auto-detection.

---

## Summary

When working on this codebase:
1. Always update AGENTS.md when task scope changes
2. Add documentation before making complex changes
3. Keep function refactoring minimal - only extract shared code to reduce duplication
4. Run `cargo test` to verify changes don't break existing functionality
5. Use `cargo clippy` and `cargo fmt` before committing
