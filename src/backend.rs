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
use std::io::{self, Write};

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
            starting_dir: p.starting_dir.clone(),
            env: p.env.clone().unwrap_or_default().into_iter().collect(),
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
  #[error("multiple workspaces match the configured name: {0}")]
  AmbiguousWorkspace(String),
  #[error("backend command failed: {0}")]
  CommandFailed(String),
  #[error("failed to parse backend response: {0}")]
  ParseError(String),
  #[error("unknown backend error: {0}")]
  Unknown(String),
}

/// What to do if the target workspace already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ExistingWorkspacePolicy {
  /// Reuse the existing workspace without changing its contents.
  Reuse,
  /// Return an error instead of reusing the workspace.
  Fail,
  /// Destroy the existing workspace and recreate it.
  Replace,
  /// Ask whether to replace an existing workspace, defaulting to reuse.
  Prompt,
  /// Update the existing workspace to match the plan.
  Reconcile,
}

/// Result of [`Backend::ensure_workspace`].
#[derive(Debug, Clone)]
pub enum ApplyOutcome {
  /// A new workspace was created and configured.
  Created(WorkspaceHandle),
  /// An existing workspace was returned unchanged.
  Reused(WorkspaceHandle),
}

impl ApplyOutcome {
  /// The handle, whether created or reused.
  pub fn handle(&self) -> &WorkspaceHandle {
    match self {
      ApplyOutcome::Created(h) | ApplyOutcome::Reused(h) => h,
    }
  }
}

/// A multiplexer/runtime backend (tmux, herdr, fake, ...).
pub trait Backend {
  /// Report which optional features this backend supports.
  fn capabilities(&self) -> BackendCapabilities;

  /// Ensure the workspace described by `plan` exists.
  ///
  /// Honors `policy` when a workspace with the same name already exists.
  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError>;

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
///
/// An invalid CLI selector is an error. Invalid environment selectors are
/// ignored silently, while invalid config selectors are ignored with a warning.
pub fn resolve_backend(
  args: &crate::Args,
  config: &ConfigSchema,
) -> Result<BackendKind, BackendError> {
  let env_backend = std::env::var("MUXRS_BACKEND").ok();
  resolve_backend_with_env(args, config, env_backend.as_deref())
}

fn resolve_backend_with_env(
  args: &crate::Args,
  config: &ConfigSchema,
  env_backend: Option<&str>,
) -> Result<BackendKind, BackendError> {
  if let Some(selector) = &args.backend {
    return BackendKind::parse(selector);
  }

  if let Some(selector) = env_backend.filter(|selector| !selector.is_empty())
    && let Ok(backend) = BackendKind::parse(selector)
  {
    return Ok(backend);
  }

  if let Some(selector) = &config.backend {
    match BackendKind::parse(selector) {
      Ok(backend) => return Ok(backend),
      Err(error) => tracing::warn!(
        "ignoring invalid config backend selector '{selector}': {error}; falling back to tmux"
      ),
    }
  }

  Ok(BackendKind::Tmux)
}

/// Warn about every invalid backend selector present in the invocation.
///
/// This is used by `--verify`, which validates selector syntax without letting
/// invalid selectors make an otherwise valid configuration fail.
pub fn warn_invalid_backend_selectors(args: &crate::Args, config: &ConfigSchema) {
  let env_backend = std::env::var("MUXRS_BACKEND").ok();
  warn_invalid_backend_selectors_with_env(args, config, env_backend.as_deref());
}

fn warn_invalid_backend_selectors_with_env(
  args: &crate::Args,
  config: &ConfigSchema,
  env_backend: Option<&str>,
) {
  if let Some(selector) = &args.backend
    && let Err(error) = BackendKind::parse(selector)
  {
    tracing::warn!("invalid CLI backend selector '{selector}': {error}");
  }

  if let Some(selector) = env_backend.filter(|selector| !selector.is_empty())
    && let Err(error) = BackendKind::parse(selector)
  {
    tracing::warn!("invalid MUXRS_BACKEND selector '{selector}': {error}");
  }

  if let Some(selector) = &config.backend
    && let Err(error) = BackendKind::parse(selector)
  {
    tracing::warn!("invalid config backend selector '{selector}': {error}");
  }
}

/// Ask whether an existing workspace should be replaced.
///
/// An empty response, EOF, or any answer other than `y`/`yes` chooses reuse.
pub fn prompt_for_replacement(_name: &str) -> Result<ExistingWorkspacePolicy, BackendError> {
  print!("Workspace exists. Would you like to replace it? (y/N) ");
  io::stdout()
    .flush()
    .map_err(|error| BackendError::CommandFailed(format!("failed to display prompt: {error}")))?;
  let mut answer = String::new();
  io::stdin().read_line(&mut answer).map_err(|error| {
    BackendError::CommandFailed(format!("failed to read prompt response: {error}"))
  })?;
  if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
    Ok(ExistingWorkspacePolicy::Replace)
  } else {
    Ok(ExistingWorkspacePolicy::Reuse)
  }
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
  pub existing: bool,
}

#[cfg(test)]
impl Default for FakeBackend {
  fn default() -> Self {
    Self::new()
  }
}

#[cfg(test)]
impl FakeBackend {
  pub fn new() -> Self {
    Self {
      created: Vec::new(),
      attached: Vec::new(),
      caps: crate::tmux::TmuxBackend::new().capabilities(),
      existing: false,
    }
  }

  pub fn with_existing_workspace() -> Self {
    Self {
      existing: true,
      ..Self::new()
    }
  }
}

#[cfg(test)]
impl Backend for FakeBackend {
  fn capabilities(&self) -> BackendCapabilities {
    self.caps
  }

  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError> {
    if self.existing {
      return match policy {
        ExistingWorkspacePolicy::Reuse => Ok(ApplyOutcome::Reused(WorkspaceHandle {
          id: plan.name.clone(),
        })),
        ExistingWorkspacePolicy::Fail => Err(BackendError::AlreadyExists(plan.name.clone())),
        ExistingWorkspacePolicy::Replace
        | ExistingWorkspacePolicy::Prompt
        | ExistingWorkspacePolicy::Reconcile => {
          Err(BackendError::Unsupported(format!("{policy:?}")))
        }
      };
    }
    self.created.push(plan.clone());
    Ok(ApplyOutcome::Created(WorkspaceHandle {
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
  use std::collections::BTreeMap;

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
            starting_dir: None,
            env: None,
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
  fn plan_preserves_pane_working_directory_and_environment() {
    let mut env = BTreeMap::new();
    env.insert("RUST_LOG".to_string(), "debug".to_string());
    let config = ConfigSchema {
      session: SessionSchema {
        name: "proj".into(),
        starting_dir: Some("/tmp/proj".into()),
      },
      backend: Some("herdr".into()),
      windows: vec![WindowSchema {
        name: "tests".into(),
        starting_dir: None,
        set_active: None,
        index: None,
        panes: Some(vec![PaneSchema {
          command: Some("cargo test".into()),
          is_vertical_split: None,
          starting_dir: Some("/tmp/proj/tests".into()),
          env: Some(env),
        }]),
      }],
    };

    let plan = WorkspacePlan::from_config(&config);
    assert_eq!(plan.windows[0].panes[0].starting_dir.as_deref(), Some("/tmp/proj/tests"));
    assert_eq!(plan.windows[0].panes[0].env, vec![("RUST_LOG".into(), "debug".into())]);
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
  fn rejects_pane_environment_for_tmux_but_accepts_it_for_herdr() {
    let mut plan = WorkspacePlan::from_config(&sample_config());
    plan.windows[0].panes[0].env = vec![("RUST_LOG".into(), "debug".into())];
    let tmux_caps = crate::tmux::TmuxBackend::new().capabilities();
    let herdr_caps = crate::herdr::HerdrBackend::new().capabilities();
    assert!(plan.validate_against(&tmux_caps).is_err());
    assert!(plan.validate_against(&herdr_caps).is_ok());
  }

  #[test]
  fn fake_backend_records_plan_and_attach() {
    let mut b = FakeBackend::new();
    let plan = WorkspacePlan::from_config(&sample_config());
    let out = b
      .ensure_workspace(&plan, ExistingWorkspacePolicy::Reuse)
      .unwrap();
    assert_eq!(out.handle().id, "proj");
    assert_eq!(b.created.len(), 1);
    b.attach(out.handle()).unwrap();
    assert_eq!(b.attached, vec!["proj".to_string()]);
  }

  #[test]
  fn existing_workspace_policy_is_independent_of_attach() {
    let plan = WorkspacePlan::from_config(&sample_config());
    let mut b = FakeBackend::with_existing_workspace();
    assert!(matches!(
      b.ensure_workspace(&plan, ExistingWorkspacePolicy::Reuse),
      Ok(ApplyOutcome::Reused(_))
    ));
    assert!(matches!(
      b.ensure_workspace(&plan, ExistingWorkspacePolicy::Fail),
      Err(BackendError::AlreadyExists(_))
    ));
  }

  fn backend_args(selector: Option<&str>) -> crate::Args {
    crate::Args {
      config: None,
      no_git: false,
      debug: false,
      no_fallback: false,
      no_attach: true,
      verify: false,
      populate: false,
      backend: selector.map(str::to_string),
      if_exists: ExistingWorkspacePolicy::Reuse,
      path: None,
    }
  }

  #[test]
  fn backend_selection_prefers_environment_over_config() {
    let args = backend_args(None);
    let config = ConfigSchema {
      backend: Some("tmux".into()),
      ..sample_config()
    };
    assert_eq!(
      resolve_backend_with_env(&args, &config, Some("HERDR")).unwrap(),
      BackendKind::Herdr
    );
  }

  #[test]
  fn invalid_environment_selector_falls_back_to_config() {
    let args = backend_args(None);
    let config = ConfigSchema {
      backend: Some("herdr".into()),
      ..sample_config()
    };
    assert_eq!(
      resolve_backend_with_env(&args, &config, Some("invalid")).unwrap(),
      BackendKind::Herdr
    );
  }

  #[test]
  fn empty_environment_selector_is_unset() {
    let args = backend_args(None);
    let config = ConfigSchema {
      backend: Some("herdr".into()),
      ..sample_config()
    };
    assert_eq!(resolve_backend_with_env(&args, &config, Some("")).unwrap(), BackendKind::Herdr);
  }

  #[test]
  fn invalid_config_selector_falls_back_to_tmux() {
    let args = backend_args(None);
    let config = ConfigSchema {
      backend: Some("invalid".into()),
      ..sample_config()
    };
    assert_eq!(resolve_backend_with_env(&args, &config, None).unwrap(), BackendKind::Tmux);
  }

  #[test]
  fn invalid_cli_selector_is_an_error() {
    let args = backend_args(Some("invalid"));
    assert!(resolve_backend_with_env(&args, &sample_config(), None).is_err());
  }
}
