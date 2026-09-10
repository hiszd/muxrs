# Support Herdr as an alternative backend

## Goal

Make muxrs usable with Herdr in addition to tmux. Treat tmux as one **backend**
rather than letting tmux concepts leak through the configuration and
orchestration layers.

## Current muxrs model

The configuration maps approximately to:

| muxrs          | tmux          |
| -------------- | ------------- |
| `session`      | tmux session  |
| `window`       | tmux window   |
| `pane`         | tmux pane     |
| `starting_dir` | process/window working directory |
| `command`      | text sent to a shell via `send-keys` |
| `set_active`   | selected tmux window |
| `--no-attach`  | do not run `tmux attach` |

Config + variable processing are mostly backend-independent already. The tmux
coupling is concentrated in:

- `src/main.rs`
- `src/tmux.rs`
- `src/tmux/command.rs`
- `src/tmux/query.rs`

## Herdr terminology mapping

Herdr is a terminal workspace manager ("the runtime your coding agents live on").
Its object model maps almost 1:1 onto the current muxrs schema, and it already
exposes exactly the stable opaque handles the new design calls for.

| muxrs          | tmux            | Herdr                      |
| -------------- | --------------- | -------------------------- |
| `session`      | tmux session    | Herdr **workspace**        |
| `window`       | tmux window     | Herdr **tab**              |
| `pane`         | tmux pane       | Herdr **pane**             |
| `starting_dir` | window cwd      | `--cwd` on workspace/tab/pane-split |
| `command`      | `send-keys`     | `pane run` (text + Enter)  |
| `set_active`   | selected window | `tab focus` / `workspace focus` |
| `--no-attach`  | no `tmux attach`| create via CLI/socket; do not launch TUI |

Herdr also has a **session** concept, but that is a separate *server namespace*
with its own sockets and persisted runtime state. For muxrs we should map the
muxrs `session` to a Herdr **workspace** inside the default Herdr session, not
to a separate Herdr session. Workspaces are the recommended unit ("use workspaces
first; use named sessions only when you need completely separate panes, sockets,
and persisted state").

Herdr IDs are opaque and stable, and are **not reused** after close:

- workspace: `w1`
- tab: `w1:t1`
- pane: `w1:p1`

This matches the `WorkspaceHandle` / `WindowHandle` / `PaneHandle` design below.

## Proposed architecture

### 1. Keep config resolution backend-independent

Shared regardless of backend:

- git-root detection
- config discovery and fallback
- variable expansion
- config validation
- default configuration
- command-line path handling
- JSON -> internal representation conversion

### 2. Introduce a neutral workspace plan

```rust
pub struct WorkspacePlan {
    pub name: String,
    pub starting_dir: Option<PathBuf>,
    pub windows: Vec<WindowPlan>,
}

pub struct WindowPlan {
    pub name: String,
    pub index: Option<usize>,
    pub starting_dir: Option<PathBuf>,
    pub panes: Vec<PanePlan>,
    pub active: bool,
}

pub struct PanePlan {
    pub command: Option<CommandSpec>,
    pub split: Option<SplitDirection>,
}
```

The plan describes the desired result, not how to produce it.

### 3. Backend trait with opaque handles

The operation is an `ensure`, not an unconditional create. Workspace identity
remains exactly the configured `session.name`; no backend may rewrite it.

```rust
pub enum ExistingWorkspacePolicy {
    Reuse,
    Fail,
    Replace,
    Reconcile,
}

pub enum ApplyOutcome {
    Created(WorkspaceHandle),
    Reused(WorkspaceHandle),
}

pub trait Backend {
    fn capabilities(&self) -> BackendCapabilities;

    fn ensure_workspace(
        &mut self,
        plan: &WorkspacePlan,
        policy: ExistingWorkspacePolicy,
    ) -> Result<ApplyOutcome, BackendError>;

    fn attach(&mut self, workspace: &WorkspaceHandle) -> Result<(), BackendError>;
}
```

Use opaque handles instead of target strings like
`format!("{}:{}.{}", session, window, pane)`.

## What should carry over

- config lookup from explicit path
- git-aware config lookup
- XDG fallback
- `%current_directory%` and related variables
- multiple named windows/tabs
- multiple panes/splits
- per-window working directories
- startup commands
- selecting an initially active window
- verify mode
- populate mode
- no-attach mode (if Herdr supports detached workspaces)

The user-facing config can stay nearly identical for a first Herdr backend.

## Conditional features

### Window indices

`WindowSchema.index` is tmux-oriented. Per backend, either:

1. ignore with warning,
2. map directly,
3. reject as unsupported, or
4. move into a backend-specific config section.

Prefer a capability-aware policy with a clear error, not silent ignoring.

tmux's `base-index` should stay entirely inside the tmux backend, not in
`main.rs`.

### Split direction

`is_vertical_split` is ambiguous. Use a semantic enum:

```rust
pub enum SplitDirection {
    Horizontal, // panes side by side
    Vertical,   // panes stacked
}
```

The tmux adapter maps to `-h`/`-v`; Herdr maps to its own terminology.

### Attach behavior

Make `attach` a backend capability. Portable meaning:
"make the newly created workspace visible to the user." That may be
`tmux attach-session`, a Herdr focus command, a client connection, or a
warning that the workspace was created but not displayed.

### Existing-workspace behavior

Workspace identity remains the configured name. The default policy is `prompt`,
and attachment is a separate visibility decision controlled by `--no-attach`.

```text
muxrs --if-exists prompt       # default
muxrs --if-exists reuse
muxrs --if-exists fail
muxrs --if-exists replace
muxrs --if-exists reconcile
```

The current implementation supports `prompt`, `reuse`, and `fail` for all
backends. `prompt` asks whether to replace an existing workspace and defaults
to reuse on an empty or negative answer. Herdr also supports explicit
`replace`, which closes and recreates the matching workspace under the backend
identity lock. Tmux replacement and `reconcile` remain unsupported until their
process-lifecycle semantics are defined.

`--no-attach` does not change the existence policy:

| Existing? | `--no-attach` | Result |
|---|---:|---|
| No | No | Create, configure, attach |
| No | Yes | Create, configure, leave detached |
| Yes | No | Reuse, attach |
| Yes | Yes | Reuse, leave unchanged |

Existence checks are only an optimization when the backend enforces workspace
identity on create. Live validation against Herdr 0.8.2 shows that Herdr allows
multiple workspaces with the same label, so a successful create is not by itself
a guarantee that concurrent muxrs invocations cannot create duplicates. The
Herdr adapter therefore preflights the configured label, returns
`AmbiguousWorkspace` for multiple matches, and uses a per-session/per-label
interprocess lock to serialize local muxrs lookup and creation. A failed lookup
must be distinguishable from a backend/server error and must not be treated as
`NotFound`. Pre-existing duplicate labels remain ambiguous and are not resolved
automatically.

Names are never rewritten automatically. Users who need to disambiguate the
same visible project name across directories can opt into a stable hash suffix:

```json
{"session": {"name": "%selected_directory_short%-%project_hash_short%"}}
```

`%project_hash_short%` is derived from the canonical Git root when Git mode is
enabled, or the canonical selected directory otherwise. This keeps repeated
invocations within the same project re-attachable while allowing intentional
name disambiguation.

## Biggest semantic issue: commands

`PaneSchema.command` is a string sent via `send-keys`, so it is typed into
whatever shell is running in the pane. Consequences:

- shell aliases/functions may apply
- shell expansion happens
- not necessarily a fresh process
- possible wrong-pane sends
- tmux quoting/key handling affects behavior
- no exit-status tracking

Introduce a command abstraction:

```rust
pub enum CommandSpec {
    Shell(String),
    Argv { program: String, args: Vec<String> },
}
```

Existing JSON string currently means `Shell(String)`. The Herdr backend may
use native process spawning for better lifecycle control while optionally
preserving shell behavior.

## Features unlikely to carry over exactly

tmux-specific / altered semantics for Herdr:

- tmux target syntax
- tmux `base-index`
- `send-keys` behavior
- tmux pane indices
- tmux layouts
- status bar / window flags
- key bindings
- server/session persistence
- environment options / hooks
- exact attach semantics
- session/window/pane/client distinctions

Do not add `tmux_*` fields to the common schema. If needed, namespace as:

```json
{
  "backend_options": {
    "tmux": { "remain_on_exit": true },
    "herdr": { "profile": "development" }
  }
}
```

## Features Herdr may enable

Herdr's control surface is documented and agent-native (most CLI wrappers
print JSON; a raw socket API exists for request/response and event
subscriptions). The official 0.8.2 documentation confirms the following
surfaces. They should be exposed as **backend capabilities** or **backend
extensions**, not required portable features:

- **Stable opaque IDs** (`w1`, `w1:t1`, `w1:p1`) — exactly the handle model below.
- **Per-pane working directory** — `--cwd` on `workspace create`, `tab create`,
  and `pane split`. The schema TODO ("support starting_dir on each pane") becomes
  directly mappable.
- **Per-pane environment variables** — `--env KEY=VALUE` on workspace/tab/pane
  creation. No tmux equivalent; gate behind a capability.
- **Output capture** — `pane read --source visible|recent|recent-unwrapped|detection`
  with `--lines`/`--format ansi`. Enables logs/transcripts without scraping.
- **Wait for output / state** — `pane wait-output --match/--regex` and
  `events.wait` / `agent.wait`. Enables "run command, wait until ready" flows.
- **Notifications** — `notification show` (toast/sound). Could notify on command
  completion.
- **Git worktrees** — `worktree create/open` make a checkout a grouped workspace.
  Pairs naturally with muxrs's existing git-awareness.
- **Remote attach** — `herdr --remote <host>` attaches to a server over SSH.
- **Query + modify live state** — `workspace get`, `tab list`, `pane list`,
  `pane process-info`. These support future reconciliation and provide the
  identity/lifecycle operations used by Herdr replacement.
- **Richer resize/layout** — `pane resize --direction/--amount`, `pane zoom`,
  `pane swap`, `layout export/apply`, `pane.split --ratio`.
- **Headless server** — panes run without an attached client (virtual 120x40
  terminal by default; configurable `server.headless_cols/rows`).

Use three tiers:

- **portable features**: guaranteed across backends
- **backend capabilities**: available when supported
- **backend extensions**: explicitly requested advanced features

```rust
pub struct BackendCapabilities {
    pub explicit_window_indices: bool, // Herdr: false (opaque tab ids)
    pub pane_working_directories: bool, // Herdr: true
    pub pane_environment_variables: bool, // Herdr: true; tmux: false
    pub direct_process_execution: bool, // both currently shell-text
    pub output_capture: bool, // not exposed by the current Backend trait
    pub wait_for_output: bool, // not exposed by the current Backend trait
    pub attach: bool, // both: true
    pub reconciliation: bool, // unsupported by both current adapters
    pub worktrees: bool, // not exposed by the current Backend trait
    pub notifications: bool, // not exposed by the current Backend trait
}
```

## Integration level for Herdr

The official Herdr 0.8.2 documentation shows a complete, agent-native control
surface (`workspace`/`tab`/`pane` create/list/focus/rename/close, `pane split`
with `--cwd`/`--env`, `pane run`, `pane read`, `pane wait-output`, `events`).
Most CLI wrappers print JSON and return structured errors. muxrs must still
validate the exact output of each command against the installed binary.

Recommended path, in order of preference:

1. **Herdr CLI/socket adapter (preferred)** — drive Herdr via its CLI wrappers
   (`herdr workspace create`, `herdr tab create`, `herdr pane split`,
   `herdr pane run`, ...) or the raw socket API for fewer subprocess spawns.
   Both share the same control surface and return stable IDs in JSON. This is
   sufficient for all muxrs features; no separate extension is required.
2. **Raw socket API (optional optimization)** — if creating many panes is too
   slow via per-command subprocesses, talk to the socket directly and batch
   requests. `herdr api schema --json` gives the versioned protocol.

A **Herdr extension/plugin is most likely unnecessary.** Herdr's plugin system
extends panes and workflows from inside Herdr; it is not a control surface for an
external orchestrator. Everything muxrs needs is already available through the
CLI/socket API. If we ever need behavior Herdr does not expose (e.g. a custom
"create whole workspace from a plan" command), the right place is a thin
muxrs-side backend, not a Herdr plugin.

## Herdr apply sequence (sketch)

Given a `WorkspacePlan`:

1. Ensure the server is up with `herdr status`; start it explicitly with
   `herdr server` when needed.
2. `workspace create --cwd <session.starting_dir> --label <session.name>
   --no-focus` -> `.result.workspace.workspace_id`,
   `.result.tab.tab_id`, and `.result.root_pane.pane_id`.
3. For `windows[0]`:
   - if `starting_dir` differs from session, `tab create --cwd` + close `root_tab`.
   - rename root tab to `windows[0].name` when it is reused.
   - `pane run root_pane <command>` for panes[0].
   - for panes[1..]: `pane split --pane root_pane --direction <dir> [--cwd]`
     -> `pane_id`; `pane run pane_id <command>`.
4. For `windows[1..]`: `tab create --workspace <id> --cwd <starting_dir>
   --label <name> --no-focus` -> `.result.tab.tab_id` and
   `.result.root_pane.pane_id`; repeat pane logic.
5. If `set_active`: `tab focus <active_tab_id>` (+ `workspace focus`).
6. If attach: launch `herdr` (TUI) and `workspace focus <id>`.
7. If `--no-attach`: stop here; the headless server keeps the workspace and
   its pane processes alive. Herdr documents `herdr server stop` as the
   operation that stops the server and pane processes.

`pane run` atomically submits shell command text plus Enter; it is the
preferred operation for running a command in an ordinary pane. `--env` is
passed when the workspace, tab, or split pane is created, not through
`pane run`. Pane-level `starting_dir` is set via `pane split --cwd`. Herdr's
`pane read` and `pane wait-output` commands can inspect or wait for ordinary
process output.

## Recommended CLI

```text
muxrs                  # tmux by default
muxrs --backend tmux
muxrs --backend herdr
```

Backend selection priority: CLI flag > `MUXRS_BACKEND` environment variable >
config setting > default tmux. An invalid CLI selector is an error; invalid
environment selectors are ignored; invalid config selectors produce a warning
and fall back to tmux. Selector names are case-insensitive. `--verify` warns
about every invalid selector but still succeeds, and does not check whether a
backend is installed or usable. Do not default to auto-detection.

## Pre-implementation cleanup

1. Rename internal `Session` to a neutral `Workspace`.
2. Move all tmux index/`base-index` logic into the tmux implementation.
3. Stop building tmux target strings outside the tmux adapter.
4. Introduce stable window/pane handles.
5. Define `SplitDirection` instead of `-v`/`-h` terminology.
6. Define command execution semantics explicitly.
7. Validate the full plan before creating anything.
8. Inspect subprocess exit status and stderr.
9. Decide existing-workspace behavior.
10. Add a recording/fake backend for tests.

## Herdr findings (resolved + remaining)

Resolved by reading Herdr's docs (herdr.dev/docs) and agent skill:

1. **Daemon/IPC?** Yes — background server + socket API; CLI wrappers talk to it.
2. **Programmatic workspaces/tabs/panes?** Yes — `workspace`/`tab`/`pane create`.
3. **Command with cwd + env?** Yes — `--cwd` and `--env KEY=VALUE` per create/split.
4. **Send-to-shell vs spawn process?** Both are shell-text today: `pane run`
   atomically sends command text + Enter (like tmux `send-keys`). There is no
   native argv exec in the public CLI; argv would be approximated via shell
   quoting. Keep `CommandSpec::Shell(String)` as the portable form.
5. **Stable IDs?** Yes — opaque `w1`/`w1:t1`/`w1:p1`, not reused after close.
6. **Query/modify live state?** Yes — `workspace get`, `tab list`, `pane list`.
7. **Focus/attach?** `herdr` (or `herdr --session <name>`) launches the TUI client
   and attaches; `herdr workspace focus <id>` focuses a workspace.
8. **Detached/background?** Yes — the server is headless by default; creating via
   CLI/socket does not attach a client.
9. **Extension API?** Not needed; CLI/socket API already covers muxrs's needs.
10. **Workspace-plan concept?** Partly — `layout export/apply` exists, but there
    is no single "create whole workspace from a plan" call. muxrs should issue the
    individual create/split/run calls (or batch them over the socket).

Remaining decisions for implementation:

- **Server lifecycle:** muxrs must ensure the Herdr server is running
  (`herdr status` / `herdr status server`) and may start it with `herdr server`
  before issuing commands. Validate the readiness probe against the installed
  binary; do not assume `workspace list --json` is the documented status check.
- **Headless terminal size:** default 120x40; set `server.headless_cols/rows` in
  Herdr config if programs need a larger terminal when no client is attached.
- **Explicit window indices:** Herdr has no numeric tab indices — reject or
  ignore `WindowSchema.index` for the Herdr backend (capability `false`).
- **First window maps to the auto-created root tab:** `workspace create` already
  creates the first tab + root pane. If `windows[0].starting_dir` differs from the
  session `starting_dir`, create a fresh `tab create --cwd` and close the root tab.
- **Split direction vocabulary:** Herdr uses `right` (side-by-side) and `down`
  (stacked). Map `SplitDirection::Horizontal` -> `right` (tmux `-h`),
  `SplitDirection::Vertical` -> `down` (tmux `-v`).
- **muxrs session -> Herdr workspace (default session):** do not create a separate
  Herdr session unless the user opts in.
