# Herdr backend follow-up objectives

This document contains only the work that remains after the initial Herdr
backend implementation. A future agent should consult it when live Herdr
validation or further Herdr backend work is requested.

The initial backend was implemented in commit `abfec88`. The core flow is
already present in `src/herdr.rs`:

- workspace creation;
- workspace reuse and failure policies;
- tab and pane creation;
- right/down splitting;
- shell command execution;
- active tab/workspace focus;
- Herdr client attachment;
- race-aware creation handling;
- partial-workspace cleanup attempts.

Do not redo those design decisions unless live validation demonstrates that
the implementation is incorrect.

## Decisions that are already settled

These are not follow-up objectives:

- The configured `session.name` remains the workspace identity and visible name.
- muxrs does not automatically rename or suffix workspaces.
- The default policy is `--if-exists reuse`.
- Attachment is independent from existence policy; `--no-attach` only prevents
  client attachment.
- `--if-exists fail` is supported and must fail with a nonzero exit status.
- `replace` and `reconcile` are explicit policy values but are currently
  unsupported.
- Concurrent creation must rely on the backend's authoritative create result,
  not only a preflight lookup.
- `%project_hash%` and `%project_hash_short%` are opt-in naming variables.
- A Herdr extension/plugin is not required for the core integration. Herdr's
  CLI and socket API are the intended integration surfaces.
- Backend selection remains explicit: `--backend`, `MUXRS_BACKEND`, config, then
  the tmux default. CLI selectors are case-insensitive and invalid CLI values
  fail normal execution. Invalid environment values are ignored, while invalid
  config values warn and fall back to tmux. During `--verify`, every invalid
  selector emits a warning but verification still succeeds; backend
  installation is not checked. Do not add backend auto-detection as the default.

## Objective 1: Validate the backend against a real Herdr installation

The official Herdr documentation currently publishes version 0.8.2 and
confirms the CLI and socket surfaces used by the adapter. The adapter still
needs live validation against the installed binary because documentation does
not prove that the local executable, server lifecycle, or response details
match the assumptions in this repository. This remains the highest-priority
follow-up.

Relevant upstream references:

- [CLI reference](https://herdr.dev/docs/cli-reference/)
- [Socket API](https://herdr.dev/docs/socket-api/)
- [Agent automation](https://herdr.dev/docs/agent-automation/)
- [Session state and restore](https://herdr.dev/docs/session-state/)

### Prerequisites

- Install a known Herdr release.
- Record the Herdr version used for validation.
- Use an isolated test project and workspace name.
- Do not stop or modify a user's existing Herdr server/session.
- Prefer a dedicated named Herdr session for isolation; Herdr documents named
  sessions as separate runtime namespaces with their own panes, sockets, and
  persisted state.

### Validate the installed API first

Capture the installed interface and schema:

```bash
herdr --version
herdr --help
herdr status
herdr api schema --json --output /tmp/herdr-api.schema.json
```

Compare the installed CLI and schema with the assumptions in `src/herdr.rs`,
particularly:

- `workspace create --cwd --label --no-focus`;
- `workspace list` (the documented command; do not assume a `--json` flag);
- `workspace close <workspace-id>`;
- `tab create --workspace --cwd --label --no-focus`;
- `tab rename` and `tab focus`;
- `pane split --pane --direction --cwd --env --no-focus`;
- `pane run <pane> <command>` (atomic command text plus Enter);
- `pane read <pane> --source recent-unwrapped --lines <n>`;
- `pane wait-output <pane> --match <text>` or `--regex <pattern>`;
- `workspace focus <workspace-id>`;
- the JSON paths used for returned workspace, tab, root-pane, and pane IDs.

The documented creation response paths are:

- workspace: `.result.workspace.workspace_id`;
- initial tab: `.result.tab.tab_id`;
- initial root pane: `.result.root_pane.pane_id`;
- newly created tab: `.result.tab.tab_id`;
- newly split pane: `.result.pane.pane_id`.

### Basic lifecycle test

Run muxrs with a minimal config and `--backend herdr --no-attach`. Verify:

1. The server is started or detected successfully.
2. The expected workspace is created.
3. The workspace label is exactly the configured `session.name`.
4. The first tab and root pane are created.
5. The expected command runs in the root pane.
6. The process remains alive after muxrs exits.
7. `herdr workspace list` and `herdr pane read <pane>
   --source recent-unwrapped` show the expected state.
8. No unexpected client is attached or focused when `--no-attach` is used.
9. `pane run` submits the command text and Enter atomically, and the command
   runs in the intended pane.

### Reuse and failure-policy tests

Run the same config repeatedly:

```bash
muxrs --backend herdr --no-attach --if-exists reuse
muxrs --backend herdr --no-attach --if-exists fail
```

Verify that:

- reuse returns the existing workspace ID;
- reuse does not create another workspace;
- reuse does not rerun startup commands;
- fail returns a nonzero status;
- fail does not alter or close the existing workspace;
- ordinary attach mode focuses/attaches to the reused workspace.

### Layout test

Use multiple windows and panes. Verify:

- muxrs windows become Herdr tabs;
- muxrs panes become Herdr panes;
- `Horizontal` maps to Herdr `right`;
- `Vertical` maps to Herdr `down`;
- command text is sent to the intended pane;
- active-tab selection is correct;
- Herdr creation commands leave focus unchanged by default; muxrs passes
  `--no-focus` explicitly so intermediate operations cannot steal focus.

### Race test

Run two identical muxrs processes concurrently against an absent workspace.
Verify that exactly one workspace is created and the other invocation reports or
uses the existing workspace according to its policy.

The test must distinguish:

- a genuine workspace-already-exists response;
- a Herdr server/socket failure;
- malformed or unexpected JSON;
- a command that failed for an unrelated reason.

## Objective 2: Harden the Herdr CLI adapter against the installed API

After live validation, correct any CLI or JSON mismatches. Prefer typed response
structures over repeated unchecked `serde_json::Value` paths once the protocol
shape is confirmed.

### Response handling

Confirm and harden parsing for:

- workspace creation responses;
- tab creation responses;
- pane split responses;
- list responses;
- focus/rename/run/close responses;
- structured error responses.

A missing field, unexpected result shape, or protocol version mismatch must be a
parse/protocol error. It must never be interpreted as “workspace not found.”

### Workspace lookup

The current lookup uses the configured label. Confirm whether Herdr labels are
unique. If multiple workspaces have the same label, return an explicit
`AmbiguousWorkspace` error rather than selecting one arbitrarily.

Do not change muxrs naming automatically. If Herdr provides a stronger
workspace metadata mechanism, it may be used to diagnose ambiguity, but it must
not silently change the configured identity.

### Server lifecycle

Verify the current `ensure_server` behavior:

- whether `herdr server` is the correct headless startup command;
- whether dropping the spawned child handle is safe;
- how long startup normally takes;
- which status/list command is the reliable readiness probe;
- how server startup errors are reported.

Replace the fixed retry timing with a bounded readiness strategy if necessary.
Do not stop an existing Herdr server as part of normal muxrs operation.

## Objective 3: Handle the first-tab working-directory edge case

`workspace create` creates an initial tab and root pane using the workspace
working directory. The current adapter reuses that tab for muxrs `windows[0]`.

Implement and test the case where:

```text
windows[0].starting_dir != session.starting_dir
```

The intended behavior is:

1. create the workspace using the session directory;
2. create a replacement first tab using the first window directory;
3. configure that tab and its root pane;
4. close the automatically-created root tab only after the replacement exists;
5. preserve focus according to the plan;
6. clean up correctly if any step fails.

Do not regress the common case where the first window inherits the session
working directory.

## Objective 4: Decide and implement pane-level cwd/environment configuration

The internal `PanePlan` already has optional pane-level working directory and
environment fields, and the Herdr adapter can pass them to `pane split`. The
public JSON schema does not expose them yet.

Before adding schema fields, settle their exact representation. A likely shape
is:

```json
{
  "command": "cargo test",
  "starting_dir": "/home/user/project/tests",
  "env": {
    "RUST_LOG": "debug"
  }
}
```

Then:

1. add documented fields to `PaneSchema`;
2. preserve them during extrapolation;
3. convert them into `PanePlan`;
4. pass cwd/env to Herdr pane creation;
5. map pane cwd to tmux split creation;
6. reject or explicitly document pane environment variables for tmux;
7. add serialization, plan, and backend tests.

Do not silently discard configured pane fields on a backend that cannot support
them.

## Objective 5: Confirm partial-creation cleanup semantics

The adapters attempt to clean up a workspace when configuration fails after
workspace creation. The Herdr documentation states that `workspace close`
closes Herdr state, while `herdr server stop` stops the server and its pane
processes. Validate the precise process behavior of workspace cleanup before
relying on it:

- Does `workspace close` stop/close all associated panes and processes, or only
  remove Herdr state?
- Is there a separate command needed to stop pane processes after closing a
  workspace?
- Does closing the workspace affect linked worktrees or other workspaces?

If `workspace close` is not sufficient, do not claim full cleanup. Either use the
correct Herdr lifecycle operation or return an error that clearly reports that
cleanup could not guarantee process termination.

Cleanup must obey these rules:

- never clean up a reused workspace;
- only clean up a workspace created by the current invocation;
- preserve the original failure when cleanup succeeds;
- report both failures when cleanup also fails.

## Objective 6: Keep capability reporting accurate

`BackendCapabilities` currently records several Herdr capabilities that are
not yet exposed as operations by the muxrs `Backend` trait, including output
capture, output waiting, worktrees, and notifications.

For each advertised capability, choose one of:

1. add the corresponding backend-neutral operation and Herdr implementation;
2. remove or narrow the capability until the operation exists;
3. document it as an intentionally reserved capability rather than a currently
   usable muxrs feature.

Do not advertise a capability merely because Herdr supports it externally if
muxrs cannot request it through its backend interface.

## Objective 7: Add repeatable Herdr integration tests

Unit tests should remain independent of a live Herdr installation. Add a test
layer that can run when Herdr is available, for example behind an environment
variable or ignored test flag.

The integration suite should cover:

- server startup/readiness;
- workspace creation;
- tab/pane topology;
- command execution;
- reuse/fail policy;
- concurrent creation;
- active focus;
- no-attach behavior;
- first-tab working-directory override;
- cleanup after a deliberate configuration failure.

The suite must use unique test names and clean up only workspaces it created.
It must not stop a shared Herdr server or remove unrelated workspaces.

## Objective 8: Defer replacement and reconciliation safely

Do not implement `replace` or `reconcile` merely to make the CLI options appear
to work.

Before enabling `replace`, document and test:

- exact process termination semantics;
- graceful versus forced shutdown;
- failure behavior after destruction but before recreation;
- protection against destroying a workspace with the wrong identity.

Before enabling `reconcile`, document and test:

- how configured windows map to existing tabs;
- how panes are identified;
- whether user-created panes are preserved;
- whether startup commands are rerun;
- how long-running services are restarted;
- how active/focus state is handled;
- how partial reconciliation is rolled back or reported.

Until those semantics are defined for both backends, keep both policies
unsupported and return a clear error.

## Completion criteria

This follow-up is complete when:

- a documented Herdr release passes the live lifecycle, layout, policy, and
  race tests;
- CLI/API response parsing is validated against the installed protocol;
- first-tab directory overrides work;
- pane cwd/environment behavior is either implemented or explicitly rejected;
- partial cleanup semantics are confirmed;
- advertised capabilities match actual muxrs operations;
- repeatable integration tests exist and clean up safely;
- replacement and reconciliation remain either safely implemented or clearly
  documented as unsupported.
