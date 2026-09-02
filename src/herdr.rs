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
  Backend, BackendCapabilities, BackendError, CommandSpec, CreateOutcome, IfExists, PanePlan,
  SplitDirection, WorkspaceHandle, WorkspacePlan,
};

/// Herdr implementation of the `Backend` trait.
pub struct HerdrBackend;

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
    // Start the headless server in the background.
    let _ = Command::new("herdr")
      .arg("server")
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn();
    // Give the server a moment to come up.
    std::thread::sleep(std::time::Duration::from_millis(500));
    Ok(())
  }

  /// Whether the Herdr server is reachable.
  fn server_up(&self) -> bool {
    Command::new("herdr")
      .args(["workspace", "list", "--json"])
      .output()
      .map(|o| o.status.success())
      .unwrap_or(false)
  }

  /// Resolve a workspace id by its label.
  fn workspace_id_by_label(&self, label: &str) -> Result<String, BackendError> {
    let list = self.herdr(&["workspace", "list", "--json"])?;
    let arr = list
      .get("result")
      .and_then(|r| r.as_array())
      .ok_or_else(|| BackendError::ParseError("herdr workspace list missing result".into()))?;
    for w in arr {
      if w.get("label").and_then(|l| l.as_str()) == Some(label)
        && let Some(id) = w.get("workspace_id").and_then(|l| l.as_str())
      {
        return Ok(id.to_string());
      }
    }
    Err(BackendError::ParseError(format!("herdr workspace '{label}' not found")))
  }

  fn kill_workspace(&self, label: &str) -> Result<(), BackendError> {
    let id = self.workspace_id_by_label(label)?;
    self.herdr(&["workspace", "close", &id])?;
    Ok(())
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
      reconciliation: true,
      worktrees: true,
      notifications: true,
    }
  }

  fn create_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: IfExists,
  ) -> Result<CreateOutcome, BackendError> {
    self.ensure_server()?;

    let exists = self.workspace_id_by_label(&plan.name).is_ok();
    if exists {
      match policy {
        IfExists::Attach | IfExists::NoOp => {
          let id = self.workspace_id_by_label(&plan.name)?;
          return Ok(CreateOutcome::AlreadyExisted(WorkspaceHandle { id }));
        }
        IfExists::Fail => return Err(BackendError::AlreadyExists(plan.name.clone())),
        IfExists::Replace => self.kill_workspace(&plan.name)?,
      }
    }

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_string());
    let created = self.herdr(&[
      "workspace",
      "create",
      "--cwd",
      &starting_dir,
      "--label",
      &plan.name,
      "--no-focus",
    ])?;
    let workspace_id = json_str(&created, &["result", "workspace", "workspace_id"])?;
    let root_tab = json_str(&created, &["result", "tab", "tab_id"])?;
    let root_pane = json_str(&created, &["result", "root_pane", "pane_id"])?;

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

    Ok(CreateOutcome::Created(WorkspaceHandle { id: workspace_id }))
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
