//! # Herdr Backend
//!
//! Implements [`Backend`](crate::backend::Backend) for Herdr using its JSON CLI.
//!
//! Herdr's model maps 1:1 onto muxrs: muxrs `session` -> Herdr **workspace**,
//! `window` -> **tab**, `pane` -> **pane**. Herdr exposes stable opaque IDs
//! (`w1`, `w1:t1`, `w1:p1`), a JSON CLI, and a socket API. This backend drives
//! the CLI, which already returns the IDs and structured errors we need.
//!
//! ## Commands used
//! - `herdr workspace create --cwd --label --no-focus`
//! - `herdr tab create --workspace --cwd --label --no-focus`
//! - `herdr tab rename / focus`
//! - `herdr pane split --pane --direction --cwd --env --no-focus`
//! - `herdr pane run <pane> <command>`
//! - `herdr workspace focus / close`
//! - `herdr` (launches the TUI client; used for attach)

use std::{
  os::unix::process::CommandExt,
  process::{
    Command,
    Stdio,
  },
};

use fs2::FileExt;
use serde::{
  Deserialize,
  de::DeserializeOwned,
};
use serde_json::Value;
use sha2::{
  Digest,
  Sha256,
};

use crate::backend::{
  ApplyOutcome,
  Backend,
  BackendCapabilities,
  BackendError,
  CommandSpec,
  ExistingWorkspacePolicy,
  PanePlan,
  SplitDirection,
  WorkspaceHandle,
  WorkspacePlan,
  run_before_script,
};

/// Herdr implementation of the `Backend` trait.
pub struct HerdrBackend;

enum WorkspaceLookup {
  Found(String),
  NotFound,
}

#[derive(Debug, Deserialize)]
struct HerdrResponse<T> {
  result: T,
}

#[derive(Debug, Deserialize)]
struct WorkspaceListResult {
  workspaces: Vec<WorkspaceSummary>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceSummary {
  workspace_id: String,
  label: String,
}

#[derive(Debug, Deserialize)]
struct WorkspaceCreateResult {
  workspace: WorkspaceSummary,
  tab: TabSummary,
  root_pane: PaneSummary,
}

#[derive(Debug, Deserialize)]
struct TabCreateResult {
  tab: TabSummary,
  root_pane: PaneSummary,
}

#[derive(Debug, Deserialize)]
struct TabSummary {
  tab_id: String,
}

#[derive(Debug, Deserialize)]
struct PaneSummary {
  pane_id: String,
}

impl HerdrBackend {
  pub fn new() -> HerdrBackend { HerdrBackend }

  /// Run a `herdr` subcommand and parse its JSON response.
  fn herdr(&self, args: &[&str]) -> Result<Value, BackendError> {
    let output = Command::new("herdr")
      .args(args)
      .output()
      .map_err(|e| BackendError::CommandFailed(format!("failed to run herdr: {e}")))?;
    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      return Err(BackendError::CommandFailed(format!(
        "herdr {} failed: {}",
        args.join(" "),
        stderr
      )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.trim().is_empty() {
      // Herdr's pane run command succeeds without a response body. Commands
      // whose results are required by the adapter still fail later when their
      // expected fields are extracted from this null value.
      return Ok(Value::Null);
    }
    serde_json::from_str(&stdout).map_err(|e| {
      BackendError::ParseError(format!(
        "herdr {} returned invalid JSON ({e}): {stdout:?}",
        args.join(" ")
      ))
    })
  }

  /// Parse a successful Herdr response into a typed result.
  fn herdr_typed<T>(&self, args: &[&str]) -> Result<T, BackendError>
  where
    T: DeserializeOwned,
  {
    let value = self.herdr(args)?;
    serde_json::from_value(value).map_err(|error| {
      BackendError::ParseError(format!(
        "herdr {} returned an unexpected response shape: {error}",
        args.join(" ")
      ))
    })
  }

  /// Ensure the Herdr server is running; start it headless if not.
  fn ensure_server(&self) -> Result<(), BackendError> {
    if self.server_up() {
      return Ok(());
    }
    Command::new("herdr")
      .arg("server")
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|e| BackendError::CommandFailed(format!("failed to start herdr server: {e}")))?;

    for _ in 0..20 {
      std::thread::sleep(std::time::Duration::from_millis(100));
      if self.server_up() {
        return Ok(());
      }
    }
    Err(BackendError::CommandFailed("Herdr server did not become ready".to_string()))
  }

  /// Whether the Herdr server is reachable.
  fn server_up(&self) -> bool {
    Command::new("herdr")
      .args(["workspace", "list"])
      .output()
      .map(|o| o.status.success())
      .unwrap_or(false)
  }

  /// Look up a workspace by its configured label.
  ///
  /// `NotFound` is deliberately distinct from transport and response errors.
  fn lookup_workspace(&self, label: &str) -> Result<WorkspaceLookup, BackendError> {
    let response: HerdrResponse<WorkspaceListResult> = self.herdr_typed(&["workspace", "list"])?;
    let matches: Vec<&WorkspaceSummary> = response
      .result
      .workspaces
      .iter()
      .filter(|workspace| workspace.label == label)
      .collect();
    match matches.as_slice() {
      [] => Ok(WorkspaceLookup::NotFound),
      [workspace] => Ok(WorkspaceLookup::Found(workspace.workspace_id.clone())),
      _ => Err(BackendError::AmbiguousWorkspace(label.to_string())),
    }
  }

  /// Create a tab and return its tab and root-pane IDs.
  fn create_tab(
    &self,
    workspace_id: &str,
    cwd: &str,
    label: &str,
    env: &[(String, String)],
  ) -> Result<(String, String), BackendError> {
    let base_args =
      ["tab", "create", "--workspace", workspace_id, "--cwd", cwd, "--label", label, "--no-focus"];
    let mut owned_args = base_args
      .iter()
      .map(|arg| (*arg).to_string())
      .collect::<Vec<_>>();
    for (key, value) in env {
      owned_args.push("--env".to_string());
      owned_args.push(format!("{key}={value}"));
    }
    let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let response: HerdrResponse<TabCreateResult> = self.herdr_typed(&args)?;
    Ok((response.result.tab.tab_id, response.result.root_pane.pane_id))
  }

  /// Split-direction vocabulary: Herdr uses `right` (side-by-side) / `down` (stacked).
  fn split_direction_arg(d: SplitDirection) -> &'static str {
    match d {
      SplitDirection::Horizontal => "right",
      SplitDirection::Vertical => "down",
    }
  }
}

impl Default for HerdrBackend {
  fn default() -> Self { Self::new() }
}

impl Backend for HerdrBackend {
  fn capabilities(&self) -> BackendCapabilities {
    BackendCapabilities {
      explicit_window_indices: false,
      window_working_directories: true,
      pane_working_directories: true,
      pane_environment_variables: true,
      session_environment_variables: false,
      scoped_environment_variables: false,
      pane_splits: true,
      pane_names: false,
      layouts: false,
      pane_focus: false,
      direct_process_execution: false,
      output_capture: false,
      wait_for_output: false,
      attach: true,
      reconciliation: false,
      worktrees: false,
      notifications: false,
    }
  }

  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError> {
    match policy {
      ExistingWorkspacePolicy::Reconcile => {
        return Err(BackendError::Unsupported(
          "reconciliation for the Herdr backend; use `--if-exists reuse` or replace manually"
            .into(),
        ));
      }
      ExistingWorkspacePolicy::Reuse
      | ExistingWorkspacePolicy::Fail
      | ExistingWorkspacePolicy::Replace
      | ExistingWorkspacePolicy::Prompt => {}
    }
    let _workspace_lock = workspace_lock(&plan.name)?;
    self.ensure_server()?;

    match self.lookup_workspace(&plan.name)? {
      WorkspaceLookup::Found(id) => {
        let effective_policy = if policy == ExistingWorkspacePolicy::Prompt {
          crate::backend::prompt_for_replacement(&plan.name)?
        } else {
          policy
        };
        match effective_policy {
          ExistingWorkspacePolicy::Reuse => {
            return Ok(ApplyOutcome::Reused(WorkspaceHandle { id }));
          }
          ExistingWorkspacePolicy::Fail => {
            return Err(BackendError::AlreadyExists(plan.name.clone()));
          }
          ExistingWorkspacePolicy::Replace => {
            self.herdr(&["workspace", "close", &id])?;
          }
          ExistingWorkspacePolicy::Prompt | ExistingWorkspacePolicy::Reconcile => {
            unreachable!("prompt is resolved before applying the policy")
          }
        }
      }
      WorkspaceLookup::NotFound => {}
    }

    run_before_script(plan)?;

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_string());
    let created: HerdrResponse<WorkspaceCreateResult> = match self.herdr_typed(&[
      "workspace",
      "create",
      "--cwd",
      &starting_dir,
      "--label",
      &plan.name,
      "--no-focus",
    ]) {
      Ok(response) => response,
      Err(create_error) => match self.lookup_workspace(&plan.name) {
        Ok(WorkspaceLookup::Found(id)) => {
          let effective_policy = if policy == ExistingWorkspacePolicy::Prompt {
            crate::backend::prompt_for_replacement(&plan.name)?
          } else {
            policy
          };
          return match effective_policy {
            ExistingWorkspacePolicy::Reuse => Ok(ApplyOutcome::Reused(WorkspaceHandle { id })),
            ExistingWorkspacePolicy::Fail => Err(BackendError::AlreadyExists(plan.name.clone())),
            ExistingWorkspacePolicy::Replace => Err(BackendError::CommandFailed(format!(
              "{create_error}; workspace appeared during replacement"
            ))),
            ExistingWorkspacePolicy::Prompt | ExistingWorkspacePolicy::Reconcile => {
              unreachable!("prompt is resolved before applying the policy")
            }
          };
        }
        Ok(WorkspaceLookup::NotFound) => return Err(create_error),
        Err(lookup_error) => {
          return Err(BackendError::CommandFailed(format!(
            "{create_error}; could not determine whether the workspace exists: {lookup_error}"
          )));
        }
      },
    };
    let workspace_id = created.result.workspace.workspace_id;
    let root_tab = created.result.tab.tab_id;
    let root_pane = created.result.root_pane.pane_id;

    let configuration = (|| -> Result<(), BackendError> {
      let mut active_tab: Option<String> = None;

      for (i, window) in plan.windows.iter().enumerate() {
        let wdir = window
          .starting_dir
          .clone()
          .unwrap_or_else(|| starting_dir.clone());
        let root_pane_spec = window.panes.first();
        let root_dir = root_pane_spec
          .and_then(|pane| pane.starting_dir.clone())
          .unwrap_or_else(|| wdir.clone());
        let root_env = root_pane_spec
          .map(|pane| pane.env.clone())
          .unwrap_or_default();
        let mut root_tab_to_close: Option<String> = None;
        let (tab_id, mut cur_pane) = if i == 0 {
          if root_dir != starting_dir || !root_env.is_empty() {
            let (tab_id, pane_id) =
              self.create_tab(&workspace_id, &root_dir, &window.name, &root_env)?;
            root_tab_to_close = Some(root_tab.clone());
            (tab_id, pane_id)
          } else {
            // Reuse the auto-created root tab for the first window.
            self.herdr(&["tab", "rename", &root_tab, &window.name])?;
            (root_tab.clone(), root_pane.clone())
          }
        } else {
          self.create_tab(&workspace_id, &root_dir, &window.name, &root_env)?
        };

        for (j, pane) in window.panes.iter().enumerate() {
          if j != 0 {
            cur_pane = split_pane(self, &cur_pane, pane)?;
          }
          for pre in [&plan.command_before, &window.command_before]
            .into_iter()
            .flatten()
          {
            self.herdr(&["pane", "run", &cur_pane, pre])?;
          }
          for cmd in &pane.commands {
            let command = match cmd {
              CommandSpec::Shell(s) => s.clone(),
            };
            self.herdr(&["pane", "run", &cur_pane, &command])?;
          }
        }

        if let Some(root_tab) = root_tab_to_close {
          self.herdr(&["tab", "close", &root_tab])?;
        }

        if window.active {
          active_tab = Some(tab_id);
        }
      }

      if let Some(tab) = active_tab {
        self.herdr(&["tab", "focus", &tab])?;
        self.herdr(&["workspace", "focus", &workspace_id])?;
      }
      Ok(())
    })();

    if let Err(error) = configuration {
      let cleanup = self
        .herdr(&["workspace", "close", &workspace_id])
        .map(|_| ());
      return Err(match cleanup {
        Ok(()) => error,
        Err(cleanup_error) => {
          BackendError::CommandFailed(format!("{error}; cleanup failed: {cleanup_error}"))
        }
      });
    }

    Ok(ApplyOutcome::Created(WorkspaceHandle { id: workspace_id }))
  }

  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError> {
    // Focus the workspace in the session that owns it, then exec into the Herdr
    // TUI client for that session (does not return). The plain `herdr` launch
    // attaches to the default session, so pass the selected session explicitly
    // when muxrs is using a named session through HERDR_SESSION.
    let _ = self.herdr(&["workspace", "focus", &handle.id]);
    let e = Command::new("herdr")
      .arg("--session")
      .arg(effective_session())
      .exec();
    Err(BackendError::CommandFailed(format!("failed to attach to herdr: {e}")))
  }
}

/// Return the Herdr session selected for CLI commands.
///
/// Herdr's TUI client needs the session passed explicitly with `--session`,
/// even when CLI commands select it through `HERDR_SESSION`.
fn effective_session() -> String {
  std::env::var("HERDR_SESSION").unwrap_or_else(|_| "default".to_string())
}

/// Acquire an interprocess lock for a Herdr workspace identity.
fn workspace_lock(name: &str) -> Result<std::fs::File, BackendError> {
  let session = effective_session();
  let mut hasher = Sha256::new();
  hasher.update(session.as_bytes());
  hasher.update([0]);
  hasher.update(name.as_bytes());
  let digest = format!("{:x}", hasher.finalize());
  let directory = std::env::var_os("XDG_RUNTIME_DIR")
    .map(std::path::PathBuf::from)
    .unwrap_or_else(std::env::temp_dir);
  let path = directory.join(format!("muxrs-herdr-{digest}.lock"));
  let file = std::fs::OpenOptions::new()
    .create(true)
    .truncate(false)
    .read(true)
    .write(true)
    .open(&path)
    .map_err(|error| {
      BackendError::CommandFailed(format!("failed to open workspace lock {:?}: {error}", path))
    })?;
  file.lock_exclusive().map_err(|error| {
    BackendError::CommandFailed(format!("failed to lock workspace identity '{}': {error}", name))
  })?;
  Ok(file)
}

/// Build a `pane split` call for `pane` and return the new pane id.
fn split_pane(backend: &HerdrBackend, pane: &str, spec: &PanePlan) -> Result<String, BackendError> {
  let mut args: Vec<String> = vec![
    "pane".into(),
    "split".into(),
    "--pane".into(),
    pane.into(),
    "--direction".into(),
    HerdrBackend::split_direction_arg(spec.split.unwrap_or(SplitDirection::Horizontal)).into(),
    "--no-focus".into(),
  ];
  if let Some(d) = &spec.starting_dir {
    args.push("--cwd".into());
    args.push(d.clone());
  }
  for (k, v) in &spec.env {
    args.push("--env".into());
    args.push(format!("{k}={v}"));
  }
  let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
  let response: HerdrResponse<PaneSplitResult> = backend.herdr_typed(&a)?;
  Ok(response.result.pane.pane_id)
}

#[derive(Debug, Deserialize)]
struct PaneSplitResult {
  pane: PaneSummary,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parses_workspace_create_response() {
    let response: HerdrResponse<WorkspaceCreateResult> =
      serde_json::from_value(serde_json::json!({
        "id": "cli:workspace:create",
        "result": {
          "type": "workspace_created",
          "workspace": {
            "workspace_id": "w1",
            "label": "api"
          },
          "tab": {
            "tab_id": "w1:t1"
          },
          "root_pane": {
            "pane_id": "w1:p1"
          }
        }
      }))
      .unwrap();

    assert_eq!(response.result.workspace.workspace_id, "w1");
    assert_eq!(response.result.tab.tab_id, "w1:t1");
    assert_eq!(response.result.root_pane.pane_id, "w1:p1");
  }

  #[test]
  fn parses_workspace_list_response() {
    let response: HerdrResponse<WorkspaceListResult> = serde_json::from_value(serde_json::json!({
      "id": "cli:workspace:list",
      "result": {
        "type": "workspace_list",
        "workspaces": [{
          "workspace_id": "w1",
          "label": "api"
        }]
      }
    }))
    .unwrap();

    assert_eq!(response.result.workspaces.len(), 1);
    assert_eq!(response.result.workspaces[0].label, "api");
  }

  #[test]
  fn empty_response_cannot_be_typed_as_a_required_result() {
    let result = serde_json::from_value::<HerdrResponse<PaneSplitResult>>(Value::Null);
    assert!(result.is_err());
  }

  #[test]
  fn malformed_creation_response_is_rejected() {
    let result =
      serde_json::from_value::<HerdrResponse<WorkspaceCreateResult>>(serde_json::json!({
        "result": {
          "workspace": {
            "label": "api"
          },
          "tab": {
            "tab_id": "w1:t1"
          },
          "root_pane": {
            "pane_id": "w1:p1"
          }
        }
      }));
    assert!(result.is_err());
  }

  #[test]
  fn advanced_external_features_are_not_reported_as_muxrs_capabilities() {
    let capabilities = HerdrBackend::new().capabilities();
    assert!(!capabilities.output_capture);
    assert!(!capabilities.wait_for_output);
    assert!(!capabilities.worktrees);
    assert!(!capabilities.notifications);
  }
}
