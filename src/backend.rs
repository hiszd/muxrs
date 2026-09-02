//! # Backend module
//!
//! Defines the backend-agnostic workspace model and the [`Backend`] trait that
//! concrete backends (tmux, herdr) implement.
//!
//! The orchestrator builds a [`WorkspacePlan`] from the loaded config and hands
//! it to a [`Backend`]. It never issues backend-specific commands directly, so
//! tmux concepts (target strings, `base-index`, `send-keys`) stay trapped inside
//! the tmux backend.

use crate::config::schema::ConfigSchema;

/// Direction in which a pane is split relative to its sibling.
///
/// The names describe the *result*, not backend terminology:
/// - `Horizontal`: panes placed side by side (a vertical divider between them).
/// - `Vertical`: panes stacked (a horizontal divider between them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
  /// Side-by-side panes (tmux `-h`, Herdr `right`).
  Horizontal,
  /// Stacked panes (tmux `-v`, Herdr `down`).
  Vertical,
}

/// A command to execute inside a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSpec {
  /// Run `command` through the pane's shell (text sent then Enter).
  Shell(String),
}

/// A pane within a window.
#[derive(Debug, Clone)]
pub struct PanePlan {
  /// Command to run in this pane, if any.
  pub command: Option<CommandSpec>,
  /// Split direction used to create this pane relative to the previous one.
  /// `None` for the first (root) pane of a window.
  pub split: Option<SplitDirection>,
  /// Optional per-pane working directory (capability-gated).
  pub starting_dir: Option<String>,
  /// Optional per-pane environment variables (capability-gated).
  pub env: Vec<(String, String)>,
}

/// A window/tab within a workspace.
#[derive(Debug, Clone)]
pub struct WindowPlan {
  pub name: String,
  /// Optional explicit index. Unsupported by backends without
  /// `explicit_window_indices` capability.
  pub index: Option<usize>,
  pub starting_dir: Option<String>,
  pub panes: Vec<PanePlan>,
  pub active: bool,
}

/// A complete, backend-agnostic description of the workspace to create.
#[derive(Debug, Clone)]
pub struct WorkspacePlan {
  pub name: String,
  pub starting_dir: Option<String>,
  pub windows: Vec<WindowPlan>,
  /// Optional backend selector carried from config (CLI/env win over this).
  pub backend: Option<String>,
}

impl WorkspacePlan {
  /// Convert the loaded config into a neutral plan.
  pub fn from_config(config: &ConfigSchema) -> WorkspacePlan {
    let windows = config
      .windows
      .iter()
      .map(|w| WindowPlan {
        name: w.name.clone(),
        index: w.index,
        starting_dir: w.starting_dir.clone(),
        active: w.set_active.unwrap_or(false),
        panes: w
          .panes
          .clone()
          .unwrap_or_default()
          .into_iter()
          .enumerate()
          .map(|(j, p)| PanePlan {
            command: p.command.clone().map(CommandSpec::Shell),
            split: if j == 0 {
              None
            } else {
              Some(if p.is_vertical_split.unwrap_or(false) {
                SplitDirection::Vertical
              } else {
                SplitDirection::Horizontal
              })
            },
            starting_dir: None,
            env: Vec::new(),
          })
          .collect(),
      })
      .collect();
    WorkspacePlan {
      name: config.session.name.clone(),
      starting_dir: config.session.starting_dir.clone(),
      windows,
      backend: config.backend.clone(),
    }
  }

  /// Validate that the plan only uses features the backend supports.
  pub fn validate_against(&self, caps: &BackendCapabilities) -> Result<(), BackendError> {
    if !caps.explicit_window_indices && self.windows.iter().any(|w| w.index.is_some()) {
      return Err(BackendError::Unsupported("explicit window indices".to_string()));
    }
    if !caps.pane_working_directories
      && self
        .windows
        .iter()
        .any(|w| w.starting_dir.is_some() || w.panes.iter().any(|p| p.starting_dir.is_some()))
    {
      return Err(BackendError::Unsupported("per-window/per-pane working directories".to_string()));
    }
    if !caps.pane_environment_variables
      && self
        .windows
        .iter()
        .any(|w| w.panes.iter().any(|p| !p.env.is_empty()))
    {
      return Err(BackendError::Unsupported("per-pane environment variables".to_string()));
    }
    Ok(())
  }
}

/// Opaque handle to a created workspace. The orchestrator never interprets it.
#[derive(Debug, Clone)]
pub struct WorkspaceHandle {
  pub id: String,
}

/// Opaque handle to a window/tab.
#[derive(Debug, Clone)]
pub struct WindowHandle {
  pub id: String,
}

/// Opaque handle to a pane.
#[derive(Debug, Clone)]
pub struct PaneHandle {
  pub id: String,
}

/// Features a backend may or may not support.
#[derive(Debug, Clone, Copy)]
pub struct BackendCapabilities {
  /// Explicit numeric window indices.
  pub explicit_window_indices: bool,
  /// Per-window/per-pane working directories.
  pub pane_working_directories: bool,
  /// Per-pane environment variables.
  pub pane_environment_variables: bool,
  /// Spawn a process directly (vs. typing into a shell).
  pub direct_process_execution: bool,
  /// Read pane output back.
  pub output_capture: bool,
  /// Wait for pane output / agent state.
  pub wait_for_output: bool,
  /// Can make a workspace visible to the user (attach/focus).
  pub attach: bool,
  /// Can reconcile/replace an existing workspace.
  pub reconciliation: bool,
  /// Native git worktree workspaces.
  pub worktrees: bool,
  /// Can show user notifications.
  pub notifications: bool,
}

/// Errors raised by backend operations, independent of any backend.
#[derive(thiserror::Error, Debug)]
pub enum BackendError {
  #[error("backend does not support feature: {0}")]
  Unsupported(String),
  #[error("workspace already exists: {0}")]
  AlreadyExists(String),
  #[error("backend command failed: {0}")]
  CommandFailed(String),
  #[error("failed to parse backend response: {0}")]
  ParseError(String),
  #[error("unknown backend error: {0}")]
  Unknown(String),
}

/// What to do if the target workspace already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfExists {
  /// Attach to the existing workspace (do not recreate).
  Attach,
  /// Do nothing and report the existing workspace.
  NoOp,
  /// Return an error.
  Fail,
  /// Kill the existing workspace and recreate it.
  Replace,
}

/// Result of [`Backend::create_workspace`].
#[derive(Debug, Clone)]
pub enum CreateOutcome {
  Created(WorkspaceHandle),
  AlreadyExisted(WorkspaceHandle),
}

impl CreateOutcome {
  /// The handle, whether created or already existing.
  pub fn handle(&self) -> &WorkspaceHandle {
    match self {
      CreateOutcome::Created(h) | CreateOutcome::AlreadyExisted(h) => h,
    }
  }
}

/// A multiplexer/runtime backend (tmux, herdr, fake, ...).
pub trait Backend {
  /// Report which optional features this backend supports.
  fn capabilities(&self) -> BackendCapabilities;

  /// Create the workspace described by `plan`.
  ///
  /// Honors `policy` when a workspace with the same name already exists.
  fn create_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: IfExists,
  ) -> Result<CreateOutcome, BackendError>;

  /// Make the workspace visible to the user (attach/focus).
  ///
  /// For tmux and herdr this execs into the client and does not return on
  /// success; on failure it returns an error.
  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError>;
}

/// Supported backend kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
  Tmux,
  Herdr,
}

impl BackendKind {
  /// Parse a backend name.
  pub fn parse(s: &str) -> Result<BackendKind, BackendError> {
    match s.to_lowercase().as_str() {
      "tmux" => Ok(BackendKind::Tmux),
      "herdr" => Ok(BackendKind::Herdr),
      other => Err(BackendError::Unknown(format!("unknown backend: {other}"))),
    }
  }
}

/// Resolve which backend to use: CLI flag > env var > config > default tmux.
pub fn resolve_backend(
  args: &crate::Args,
  config: &ConfigSchema,
) -> Result<BackendKind, BackendError> {
  if let Some(b) = &args.backend {
    return BackendKind::parse(b);
  }
  if let Ok(b) = std::env::var("MUXRS_BACKEND")
    && !b.is_empty()
  {
    return BackendKind::parse(&b);
  }
  if let Some(b) = &config.backend {
    return BackendKind::parse(b);
  }
  Ok(BackendKind::Tmux)
}

/// Construct a backend by kind.
pub fn create_backend(kind: BackendKind) -> Box<dyn Backend> {
  match kind {
    BackendKind::Tmux => Box::new(crate::tmux::TmuxBackend::new()),
    BackendKind::Herdr => Box::new(crate::herdr::HerdrBackend::new()),
  }
}

#[cfg(test)]
/// A backend that records what it was asked to do, for tests.
pub struct FakeBackend {
  pub created: Vec<WorkspacePlan>,
  pub attached: Vec<String>,
  pub caps: BackendCapabilities,
}

#[cfg(test)]
impl FakeBackend {
  pub fn new() -> Self {
    Self {
      created: Vec::new(),
      attached: Vec::new(),
      caps: crate::tmux::TmuxBackend::new().capabilities(),
    }
  }
}

#[cfg(test)]
impl Backend for FakeBackend {
  fn capabilities(&self) -> BackendCapabilities {
    self.caps
  }

  fn create_workspace(
    &mut self,
    plan: &WorkspacePlan,
    _policy: IfExists,
  ) -> Result<CreateOutcome, BackendError> {
    self.created.push(plan.clone());
    Ok(CreateOutcome::Created(WorkspaceHandle {
      id: plan.name.clone(),
    }))
  }

  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError> {
    self.attached.push(handle.id.clone());
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::config::schema::{ConfigSchema, PaneSchema, SessionSchema, WindowSchema};

  fn sample_config() -> ConfigSchema {
    ConfigSchema {
      session: SessionSchema {
        name: "proj".into(),
        starting_dir: Some("/tmp/proj".into()),
      },
      backend: None,
      windows: vec![
        WindowSchema {
          name: "editor".into(),
          starting_dir: None,
          set_active: Some(true),
          index: None,
          panes: Some(vec![PaneSchema {
            command: Some("nvim".into()),
            is_vertical_split: None,
          }]),
        },
        WindowSchema {
          name: "term".into(),
          starting_dir: Some("/tmp/proj/b".into()),
          set_active: None,
          index: None,
          panes: None,
        },
      ],
    }
  }

  #[test]
  fn plan_from_config() {
    let plan = WorkspacePlan::from_config(&sample_config());
    assert_eq!(plan.name, "proj");
    assert_eq!(plan.windows.len(), 2);
    assert!(plan.windows[0].active);
    assert_eq!(plan.windows[0].panes[0].command, Some(CommandSpec::Shell("nvim".into())));
    assert_eq!(plan.windows[1].starting_dir.as_deref(), Some("/tmp/proj/b"));
  }

  #[test]
  fn rejects_explicit_indices_without_capability() {
    let mut plan = WorkspacePlan::from_config(&sample_config());
    plan.windows[0].index = Some(3);
    let caps = BackendCapabilities {
      explicit_window_indices: false,
      ..crate::tmux::TmuxBackend::new().capabilities()
    };
    assert!(plan.validate_against(&caps).is_err());
  }

  #[test]
  fn fake_backend_records_plan_and_attach() {
    let mut b = FakeBackend::new();
    let plan = WorkspacePlan::from_config(&sample_config());
    let out = b.create_workspace(&plan, IfExists::Attach).unwrap();
    assert_eq!(out.handle().id, "proj");
    assert_eq!(b.created.len(), 1);
    b.attach(out.handle()).unwrap();
    assert_eq!(b.attached, vec!["proj".to_string()]);
  }
}
