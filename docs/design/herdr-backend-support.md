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

```rust
pub trait Backend {
    fn capabilities(&self) -> BackendCapabilities;

    fn create_workspace(
        &mut self,
        plan: &WorkspacePlan,
    ) -> Result<WorkspaceHandle, BackendError>;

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

Make it explicit. Current behavior is effectively create-or-attach. Useful
policies:

- `attach` (current)
- `fail`
- `reconcile`
- `replace`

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

Depending on Herdr's API:

- direct pane/process IDs
- reliable command execution
- process exit status
- restart/stop commands
- output capture
- readiness/health checks
- structured lifecycle
- pane-specific working directories
- per-pane environment variables
- richer layouts/sizing
- dynamic workspace updates
- querying existing workspaces
- focusing a specific pane
- exit notifications
- attaching to a running process
- transactional creation
- better error reporting

Use three tiers:

- **portable features**: guaranteed across backends
- **backend capabilities**: available when supported
- **backend extensions**: explicitly requested advanced features

```rust
pub struct BackendCapabilities {
    pub explicit_window_indices: bool,
    pub pane_working_directories: bool,
    pub direct_process_execution: bool,
    pub output_capture: bool,
    pub attach: bool,
    pub reconciliation: bool,
}
```

## Integration level for Herdr

1. **Herdr CLI adapter** — shell out per command. Simplest; brittle; needs
   stable machine-readable output.
2. **Herdr IPC/API adapter** — send a versioned workspace plan, receive IDs
   and structured errors. Best long-term if Herdr has a daemon/socket.
3. **Herdr extension** — thin translation layer only if Herdr needs native
   concepts not exposed via CLI. Should receive the plan, not read
   `muxrs.json` directly.

Prefer a native Herdr backend with an extension only as a protocol bridge.

## Recommended CLI

```text
muxrs                  # tmux by default
muxrs --backend tmux
muxrs --backend herdr
```

Backend selection priority: CLI flag > config setting > env var > default tmux.
Do not default to auto-detection.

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

## Open questions about Herdr

1. Daemon or IPC protocol?
2. Can it create named workspaces/tabs/panes programmatically?
3. Can it launch a command with specified cwd + environment?
4. Does it distinguish "send input to shell" from "spawn this process"?
5. Can it return stable object IDs?
6. Can it query/modify existing workspaces?
7. How does a user focus/attach to a workspace?
8. Does it support detached/background workspaces?
9. What is the extension API and lifecycle?
10. Does it already have a workspace-plan/layout concept?
