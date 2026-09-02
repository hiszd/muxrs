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

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::backend::{
  ApplyOutcome, Backend, BackendCapabilities, BackendError, CommandSpec, ExistingWorkspacePolicy,
  PanePlan, SplitDirection, WorkspaceHandle, WorkspacePlan,
};

/// Herdr implementation of the `Backend` trait.
pub struct HerdrBackend;

enum WorkspaceLookup {
  Found(String),
  NotFound,
}

impl HerdrBackend {
  pub fn new() -> HerdrBackend {
    HerdrBackend
  }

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
    serde_json::from_str(&stdout)
      .map_err(|e| BackendError::ParseError(format!("invalid herdr JSON ({e}): {stdout}")))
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
      .args(["workspace", "list", "--json"])
      .output()
      .map(|o| o.status.success())
      .unwrap_or(false)
  }

  /// Look up a workspace by its configured label.
  ///
  /// `NotFound` is deliberately distinct from transport and response errors.
  fn lookup_workspace(&self, label: &str) -> Result<WorkspaceLookup, BackendError> {
    let list = self.herdr(&["workspace", "list", "--json"])?;
    let result = list
      .get("result")
      .ok_or_else(|| BackendError::ParseError("herdr workspace list missing result".into()))?;
    let arr = result.as_array().or_else(|| {
      result
        .get("workspaces")
        .and_then(|workspaces| workspaces.as_array())
    });
    let arr = arr.ok_or_else(|| {
      BackendError::ParseError("herdr workspace list result is not an array".into())
    })?;

    let matches: Vec<&Value> = arr
      .iter()
      .filter(|w| w.get("label").and_then(|l| l.as_str()) == Some(label))
      .collect();
    match matches.as_slice() {
      [] => Ok(WorkspaceLookup::NotFound),
      [workspace] => workspace
        .get("workspace_id")
        .and_then(|id| id.as_str())
        .map(|id| WorkspaceLookup::Found(id.to_string()))
        .ok_or_else(|| BackendError::ParseError("workspace is missing workspace_id".into())),
      _ => Err(BackendError::AmbiguousWorkspace(label.to_string())),
    }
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
  fn default() -> Self {
    Self::new()
  }
}

impl Backend for HerdrBackend {
  fn capabilities(&self) -> BackendCapabilities {
    BackendCapabilities {
      explicit_window_indices: false,
      pane_working_directories: true,
      pane_environment_variables: true,
      direct_process_execution: false,
      output_capture: true,
      wait_for_output: true,
      attach: true,
      reconciliation: false,
      worktrees: true,
      notifications: true,
    }
  }

  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError> {
    match policy {
      ExistingWorkspacePolicy::Replace | ExistingWorkspacePolicy::Reconcile => {
        return Err(BackendError::Unsupported(format!("{policy:?} for the Herdr backend")));
      }
      ExistingWorkspacePolicy::Reuse | ExistingWorkspacePolicy::Fail => {}
    }
    self.ensure_server()?;

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_string());
    let created = match self.herdr(&[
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
          return match policy {
            ExistingWorkspacePolicy::Reuse => Ok(ApplyOutcome::Reused(WorkspaceHandle { id })),
            ExistingWorkspacePolicy::Fail => Err(BackendError::AlreadyExists(plan.name.clone())),
            ExistingWorkspacePolicy::Replace | ExistingWorkspacePolicy::Reconcile => {
              unreachable!("unsupported policies returned above")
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
    let workspace_id = json_str(&created, &["result", "workspace", "workspace_id"])?;
    let root_tab = json_str(&created, &["result", "tab", "tab_id"])?;
    let root_pane = json_str(&created, &["result", "root_pane", "pane_id"])?;

    let configuration = (|| -> Result<(), BackendError> {
      let mut active_tab: Option<String> = None;

      for (i, window) in plan.windows.iter().enumerate() {
        let (tab_id, mut cur_pane) = if i == 0 {
          // Reuse the auto-created root tab for the first window.
          self.herdr(&["tab", "rename", &root_tab, &window.name])?;
          (root_tab.clone(), root_pane.clone())
        } else {
          let wdir = window
            .starting_dir
            .clone()
            .unwrap_or_else(|| starting_dir.clone());
          let t = self.herdr(&[
            "tab",
            "create",
            "--workspace",
            &workspace_id,
            "--cwd",
            &wdir,
            "--label",
            &window.name,
            "--no-focus",
          ])?;
          let tid = json_str(&t, &["result", "tab", "tab_id"])?;
          let pid = json_str(&t, &["result", "root_pane", "pane_id"])?;
          (tid, pid)
        };

        for (j, pane) in window.panes.iter().enumerate() {
          if j != 0 {
            cur_pane = split_pane(self, &cur_pane, pane)?;
          }
          if let Some(cmd) = &pane.command {
            let command = match cmd {
              CommandSpec::Shell(s) => s.clone(),
            };
            self.herdr(&["pane", "run", &cur_pane, &command])?;
          }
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
    // Focus the workspace, then exec into the Herdr TUI client (does not return).
    let _ = self.herdr(&["workspace", "focus", &handle.id]);
    let e = Command::new("herdr").exec();
    Err(BackendError::CommandFailed(format!("failed to attach to herdr: {e}")))
  }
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
  let sp = backend.herdr(&a)?;
  json_str(&sp, &["result", "pane", "pane_id"])
}

/// Extract a string field from a nested JSON response by path.
fn json_str(v: &Value, path: &[&str]) -> Result<String, BackendError> {
  let mut cur = v;
  for p in path {
    cur = cur
      .get(p)
      .ok_or_else(|| BackendError::ParseError(format!("missing '{p}' in herdr response")))?;
  }
  cur
    .as_str()
    .map(|s| s.to_string())
    .ok_or_else(|| BackendError::ParseError("expected string in herdr response".into()))
}
