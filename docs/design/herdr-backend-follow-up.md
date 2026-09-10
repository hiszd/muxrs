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
- The default policy is `--if-exists prompt`; an empty or negative response
  reuses the existing workspace.
- Attachment is independent from existence policy; `--no-attach` only prevents
  client attachment.
- `--if-exists fail` is supported and must fail with a nonzero exit status.
- `replace` is supported for Herdr and closes/recreates the matching workspace;
  `reconcile` remains unsupported.
- Concurrent creation must use backend identity enforcement or an equivalent
  serialization mechanism. Herdr labels are not unique, so muxrs uses a
  per-session/per-label interprocess lock in addition to preflight lookup.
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
confirms the CLI and socket surfaces used by the adapter. The repository
validator has now exercised the adapter against a live Herdr 0.8.2 installation,
including lifecycle, layout, policy, pane configuration, cleanup, and race
behavior. The remaining sections record the validated contract and the
intentionally deferred advanced policies.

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

### Run the repository validation tool

The repository provides a live validator at `src/bin/herdr_validate.rs`. Build
both binaries before running it:

```bash
cargo build --bins
cargo run --bin herdr_validate
```

The validator creates a unique named Herdr session and temporary project,
checks the installed CLI and API schema, runs muxrs with a multi-tab/multi-pane
configuration, checks pane output and split direction, exercises `reuse` and
`fail`, runs a concurrent-creation check, and stops/deletes only the dedicated
test session afterward. Use `--keep` when inspecting a failed validation run, and
use `--session <name>` only with a name that does not already exist:

```bash
cargo run --bin herdr_validate -- --keep
cargo run --bin herdr_validate -- --session muxrs-herdr-validation
```

A nonzero exit status means that at least one documented Herdr/muxrs contract
failed. The validator must not be run with a session name belonging to a user.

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

After live validation, correct any CLI or JSON mismatches. The adapter now uses
typed response structures for the workspace create/list, tab create, and pane
split responses, while commands such as `pane run` may legitimately return an
empty body.

### Response handling

The live-tested adapter parses and validates:

- workspace creation responses;
- tab creation responses;
- pane split responses;
- workspace list responses;
- empty-body command responses;
- malformed response fixtures in unit tests.

A missing field, unexpected result shape, or protocol version mismatch is a
parse/protocol error. It must never be interpreted as “workspace not found.”
Structured error handling should continue to preserve Herdr's command failure
and stderr details.

### Server lifecycle

Live validation confirms that `herdr server` starts a named headless session and
that `herdr workspace list` is a reliable readiness probe. The adapter retains a
bounded readiness wait and does not stop an existing server during normal
operation.

### Workspace lookup

The current lookup uses the configured label. Live validation against Herdr
0.8.2 shows that Herdr permits multiple workspaces with the same label. The
adapter now returns an explicit `AmbiguousWorkspace` error when multiple
matches exist rather than selecting one arbitrarily. It also preflights the
label before creation and uses a per-session/per-label interprocess lock to
serialize local muxrs invocations through lookup and creation. The validator's
sequential reuse/fail and concurrent-create checks now pass.

This protects local muxrs invocations and does not resolve pre-existing
same-label workspaces created outside the lock. Do not change muxrs naming
automatically. If Herdr provides a stronger persistent workspace identity
mechanism, it may be used to diagnose ambiguity, but it must not silently change
the configured identity.

## Objective 3: Handle the first-tab working-directory edge case

`workspace create` creates an initial tab and root pane using the workspace
working directory. The adapter now handles:

```text
windows[0].starting_dir != session.starting_dir
```

It creates and configures a replacement first tab using the window directory,
closes the automatically-created root tab only after the replacement exists, and
preserves the planned focus behavior. The common inherited-directory case still
reuses the original root tab.

The live validator covers this replacement-tab path, and the cleanup validator
covers failure cleanup after workspace creation.

## Objective 4: Decide and implement pane-level cwd/environment configuration

Pane-level configuration is now exposed in the public schema:

```json
{
  "command": "cargo test",
  "starting_dir": "/home/user/project/tests",
  "env": {
    "RUST_LOG": "debug"
  }
}
```

The implementation now:

1. documents `starting_dir` and `env` on `PaneSchema`;
2. extrapolates pane directories, commands, and environment values;
3. converts them into `PanePlan`;
4. passes cwd/env to Herdr root-tab creation and pane splits;
5. passes pane cwd to tmux split/root-pane creation;
6. rejects pane environment variables for tmux as unsupported;
7. validates Herdr pane cwd/env behavior in the live validator.

Configured pane fields are not silently discarded on a backend that cannot
support them.

## Objective 5: Confirm partial-creation cleanup semantics

The live validator now deliberately fails configuration after workspace creation
using an invalid pane environment specification. It verifies that:

- the failed workspace is absent afterward;
- the process launched in the partial workspace has stopped;
- the original muxrs failure is preserved;
- cleanup only targets the workspace created by that invocation.

This confirms the current Herdr `workspace close` cleanup path for the tested
failure mode. The Herdr documentation still distinguishes `workspace close`
(which closes Herdr workspace state) from `herdr server stop` (which stops the
server and its pane processes), so future cleanup changes must preserve the
same process-lifecycle verification.

Cleanup must obey these rules:

- never clean up a reused workspace;
- only clean up a workspace created by the current invocation;
- preserve the original failure when cleanup succeeds;
- report both failures when cleanup also fails.

## Objective 6: Keep capability reporting accurate

The Herdr adapter now reports only capabilities exposed through the current
muxrs `Backend` trait: pane working directories, pane environment variables,
and attachment. Output capture, output waiting, worktrees, notifications, and
reconciliation remain unavailable through muxrs even though Herdr supports
corresponding external operations. They are reserved for future backend
extensions rather than advertised as usable muxrs capabilities.

## Objective 7: Add repeatable Herdr integration tests

`src/bin/herdr_validate.rs` provides the repeatable live integration layer,
while the Rust unit tests remain independent of a Herdr installation. The live
validator covers:

- server startup/readiness and API schema;
- workspace creation;
- tab/pane topology;
- command execution;
- reuse/fail policy;
- concurrent creation;
- active-tab selection;
- detached/no-attach behavior;
- first-tab working-directory override;
- pane cwd/environment configuration;
- cleanup after a deliberate configuration failure.

The validator uses unique named sessions and cleans up only the session and
temporary project it created. It must not stop a shared Herdr server or remove
unrelated workspaces.

## Objective 8: Defer reconciliation safely

Herdr `replace` is now implemented and validated through the live validator. It
uses the workspace identity lock, refuses ambiguous labels, closes the existing
workspace, creates the replacement, and relies on the existing partial-creation
cleanup path if configuration fails. Replacement is intentionally explicit and
can terminate running pane processes.

Before enabling `reconcile`, document and test:

- how configured windows map to existing tabs;
- how panes are identified;
- whether user-created panes are preserved;
- whether startup commands are rerun;
- how long-running services are restarted;
- how active/focus state is handled;
- how partial reconciliation is rolled back or reported.

Until those semantics are defined, keep `reconcile` unsupported and return a
clear error. Tmux replacement also remains unsupported until its lifecycle
semantics are defined independently.

## Future optional feature: Named Herdr session selection

muxrs currently maps its configured session name to a Herdr workspace in the
default Herdr session. Herdr named sessions are separate server namespaces with
their own sockets, panes, and persisted state. The backend already inherits an
explicit `HERDR_SESSION` environment variable, but muxrs does not yet expose a
configuration field for selecting a named Herdr session.

A future implementation should define:

- the config representation and backend-specific namespace;
- selector precedence between CLI, environment, and config;
- attach behavior for the selected named session;
- isolation and cleanup semantics;
- behavior when the named session already exists or is stopped.

Do not silently reinterpret muxrs's workspace identity as a Herdr named-session
identity.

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
