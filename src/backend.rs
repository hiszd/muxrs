//! # Backend module
//!
//! Defines the backend-agnostic workspace model and the [`Backend`] trait that
//! concrete backends (tmux, herdr) implement.
//!
//! The orchestrator builds a [`WorkspacePlan`] from the loaded config and hands
//! it to a [`Backend`]. Backend-specific details (target strings, `base-index`,
//! `send-keys`) stay inside the concrete backend.

use std::io::{
  self,
  Write,
};

use crate::config::schema::ConfigSchema;

/// Direction in which a pane is split relative to its sibling.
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
  /// Run `command` through the pane's shell.
  Shell(String),
}

/// A pane within a window.
#[derive(Debug, Clone)]
pub struct PanePlan {
  /// Optional pane name; only backends with `pane_names` may use it.
  pub name: Option<String>,
  /// Commands to run in this pane, in order.
  pub commands: Vec<CommandSpec>,
  /// Split direction relative to the previous pane; `None` for the root pane.
  pub split: Option<SplitDirection>,
  /// Optional per-pane working directory (capability-gated).
  pub starting_dir: Option<String>,
  /// Environment for processes launched by this pane (capability-gated).
  pub env: Vec<(String, String)>,
  /// Whether this pane should be focused after creation (capability-gated).
  pub focus: bool,
  /// Session-style environment overrides applied before this pane's commands.
  pub environment: Vec<(String, String)>,
}

/// A zmux Workspace within a Session (zmux backend only).
#[derive(Debug, Clone)]
pub struct ZmuxWorkspacePlan {
  pub name: String,
  /// Starting directory for new Tabs; falls back to the session directory.
  pub starting_dir: Option<String>,
  /// Whether this Workspace should be focused after creation.
  pub set_active: bool,
}

/// A window (or tab) within a workspace.
#[derive(Debug, Clone)]
pub struct WindowPlan {
  pub name: String,
  /// Name of the zmux Workspace this window belongs to (zmux backend only).
  pub workspace: Option<String>,
  /// Explicit window index; unsupported by backends without that capability.
  pub index: Option<usize>,
  pub starting_dir: Option<String>,
  pub panes: Vec<PanePlan>,
  pub active: bool,
  /// Tmux layout string; unsupported by backends without that capability.
  pub layout: Option<String>,
  /// Command run in each pane before that pane's own commands.
  pub command_before: Option<String>,
  /// Window-level environment overrides.
  pub environment: Vec<(String, String)>,
}

/// A complete, backend-agnostic description of the workspace to create.
#[derive(Debug, Clone)]
pub struct WorkspacePlan {
  pub name: String,
  pub starting_dir: Option<String>,
  pub windows: Vec<WindowPlan>,
  /// Optional backend selector carried from config (CLI/env win over this).
  pub backend: Option<String>,
  /// Script run before creating a new workspace (capability-independent).
  pub before_script: Option<String>,
  /// Session-level command run in every pane before pane commands.
  pub command_before: Option<String>,
  /// Session-level environment variables.
  pub environment: Vec<(String, String)>,
  /// zmux Workspaces to create, in creation order (zmux backend only).
  pub zmux_workspaces: Vec<ZmuxWorkspacePlan>,
}

fn sorted_env(env: &Option<std::collections::HashMap<String, String>>) -> Vec<(String, String)> {
  let mut values: Vec<_> = env.clone().unwrap_or_default().into_iter().collect();
  values.sort_by(|a, b| a.0.cmp(&b.0));
  values
}

impl WorkspacePlan {
  /// Convert the loaded config into a neutral plan.
  pub fn from_config(config: &ConfigSchema) -> WorkspacePlan {
    let windows = config
      .windows
      .iter()
      .map(|w| WindowPlan {
        name: w.name.clone(),
        workspace: w.workspace.clone(),
        index: w.index,
        starting_dir: w.starting_dir.clone(),
        active: w.focus.unwrap_or(false),
        layout: w.layout.clone(),
        command_before: w.command_before.clone(),
        environment: sorted_env(&w.environment),
        panes: w
          .panes
          .clone()
          .unwrap_or_default()
          .into_iter()
          .map(|p| PanePlan {
            name: p.name.clone(),
            commands: p
              .command
              .clone()
              .unwrap_or_default()
              .into_iter()
              .map(CommandSpec::Shell)
              .collect(),
            split: p.is_vertical_split.map(|vertical| {
              if vertical {
                SplitDirection::Vertical
              } else {
                SplitDirection::Horizontal
              }
            }),
            starting_dir: p.starting_dir.clone(),
            env: p.env.clone().unwrap_or_default().into_iter().collect(),
            focus: p.focus.unwrap_or(false),
            environment: sorted_env(&p.environment),
          })
          .collect(),
      })
      .collect();

    WorkspacePlan {
      name: config.session.name.clone(),
      starting_dir: config.session.starting_dir.clone(),
      windows,
      backend: config.backend.clone(),
      before_script: config.before_script.clone(),
      command_before: config.session.command_before.clone(),
      environment: sorted_env(&config.session.environment),
      zmux_workspaces: config
        .zmux
        .as_ref()
        .map(|zmux| {
          zmux
            .workspaces
            .iter()
            .map(|w| ZmuxWorkspacePlan {
              name: w.name.clone(),
              starting_dir: w.starting_dir.clone(),
              set_active: w.set_active.unwrap_or(false),
            })
            .collect()
        })
        .unwrap_or_default(),
    }
  }

  /// Validate that the plan only uses features the backend supports.
  pub fn validate_against(&self, caps: &BackendCapabilities) -> Result<(), BackendError> {
    if let Some(detail) = unsupported_details(self, caps).into_iter().next() {
      return Err(BackendError::Unsupported(detail));
    }
    Ok(())
  }
}

/// Describe unsupported plan fields with their config locations.
fn unsupported_details(plan: &WorkspacePlan, caps: &BackendCapabilities) -> Vec<String> {
  let mut details = Vec::new();

  if !caps.explicit_window_indices {
    for (index, window) in plan.windows.iter().enumerate() {
      if let Some(value) = window.index {
        details.push(format!(
          "windows[{index}] ({:?}).index = {value} (explicit window indices are not supported)",
          window.name
        ));
      }
    }
  }

  if !caps.window_working_directories {
    for (index, window) in plan.windows.iter().enumerate() {
      if let Some(directory) = &window.starting_dir {
        details.push(format!(
          "windows[{index}] ({:?}).starting_dir = {directory:?} (window working directories are not supported)",
          window.name
        ));
      }
    }
  }

  if !caps.pane_working_directories {
    for (index, window) in plan.windows.iter().enumerate() {
      for (pane_index, pane) in window.panes.iter().enumerate() {
        if let Some(directory) = &pane.starting_dir {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].starting_dir = {directory:?} (per-pane working directories are not supported)",
            window.name
          ));
        }
      }
    }
  }

  if !caps.pane_environment_variables {
    for (index, window) in plan.windows.iter().enumerate() {
      for (pane_index, pane) in window.panes.iter().enumerate() {
        for (key, _) in &pane.env {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].env key {key:?} (per-pane process environment is not supported)",
            window.name
          ));
        }
      }
    }
  }

  if !caps.session_environment_variables {
    for (key, _) in &plan.environment {
      details.push(format!(
        "session.environment key {key:?} (session environment variables are not supported)"
      ));
    }
  }

  if !caps.scoped_environment_variables {
    for (index, window) in plan.windows.iter().enumerate() {
      for (key, _) in &window.environment {
        details.push(format!(
          "windows[{index}] ({:?}).environment key {key:?} (window environment overrides are not supported)",
          window.name
        ));
      }
      for (pane_index, pane) in window.panes.iter().enumerate() {
        for (key, _) in &pane.environment {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].environment key {key:?} (pane environment overrides are not supported)",
            window.name
          ));
        }
      }
    }
  }

  if !caps.layouts {
    for (index, window) in plan.windows.iter().enumerate() {
      if let Some(layout) = &window.layout {
        details.push(format!(
          "windows[{index}] ({:?}).layout = {layout:?} (window layouts are not supported)",
          window.name
        ));
      }
    }
  }

  if !caps.pane_splits {
    for (index, window) in plan.windows.iter().enumerate() {
      for (pane_index, pane) in window.panes.iter().enumerate() {
        if let Some(direction) = pane.split {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].is_vertical_split = {} (explicit pane split direction is not supported)",
            window.name,
            matches!(direction, SplitDirection::Vertical)
          ));
        }
      }
    }
  }

  if !caps.pane_focus {
    for (index, window) in plan.windows.iter().enumerate() {
      for (pane_index, pane) in window.panes.iter().enumerate() {
        if pane.focus {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].focus = true (per-pane focus is not supported)",
            window.name
          ));
        }
      }
    }
  }

  if !caps.pane_names {
    for (index, window) in plan.windows.iter().enumerate() {
      for (pane_index, pane) in window.panes.iter().enumerate() {
        if let Some(name) = &pane.name {
          details.push(format!(
            "windows[{index}] ({:?}).panes[{pane_index}].name = {name:?} (named panes are not supported)",
            window.name
          ));
        }
      }
    }
  }

  details
}

/// Report unsupported plan features without failing, for best-effort backends.
///
/// Each mismatch is written both to the application log and to stderr with the
/// exact config field that will be skipped.
pub fn warn_unsupported(plan: &WorkspacePlan, caps: &BackendCapabilities, backend_name: &str) {
  for detail in unsupported_details(plan, caps) {
    tracing::warn!("{backend_name} backend cannot apply {detail}; skipping it");
  }
}

/// Run the configured `before_script` for a workspace that is about to be created.
pub fn run_before_script(plan: &WorkspacePlan) -> Result<(), BackendError> {
  let Some(script) = &plan.before_script else {
    return Ok(());
  };
  let status = std::process::Command::new("sh")
    .arg("-c")
    .arg(script)
    .status()
    .map_err(|e| BackendError::CommandFailed(format!("failed to execute before_script: {e}")))?;
  if !status.success() {
    return Err(BackendError::CommandFailed(format!(
      "before_script failed with exit code {:?}",
      status.code()
    )));
  }
  tracing::info!("Executed before_script");
  Ok(())
}

/// Opaque handle to a created workspace.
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
  pub explicit_window_indices: bool,
  pub window_working_directories: bool,
  pub pane_working_directories: bool,
  pub pane_environment_variables: bool,
  pub session_environment_variables: bool,
  pub scoped_environment_variables: bool,
  pub pane_splits: bool,
  pub pane_names: bool,
  pub layouts: bool,
  pub pane_focus: bool,
  pub direct_process_execution: bool,
  pub output_capture: bool,
  pub wait_for_output: bool,
  pub attach: bool,
  pub reconciliation: bool,
  pub worktrees: bool,
  pub notifications: bool,
}

/// Errors raised by backend operations, independent of any backend.
#[derive(thiserror::Error, Debug)]
pub enum BackendError {
  #[error("backend does not support: {0}")]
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
  #[error("unknown existence policy: {0}")]
  UnknownPolicy(String),
}

/// Environment variable that selects the default existence policy.
pub const IF_EXISTS_ENV_VAR: &str = "MUXRS_IF_EXISTS";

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

impl ExistingWorkspacePolicy {
  /// Parse a config or environment selector.
  ///
  /// `reconcile` is intentionally excluded because no backend supports it yet.
  pub fn parse(selector: &str) -> Result<Self, BackendError> {
    match selector.trim().to_ascii_lowercase().as_str() {
      "reuse" => Ok(Self::Reuse),
      "fail" => Ok(Self::Fail),
      "replace" => Ok(Self::Replace),
      "prompt" => Ok(Self::Prompt),
      other => Err(BackendError::UnknownPolicy(other.to_string())),
    }
  }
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
  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError>;
}

/// Supported backend kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
  Tmux,
  Herdr,
  Zmux,
}

impl BackendKind {
  /// Parse a backend name.
  pub fn parse(s: &str) -> Result<BackendKind, BackendError> {
    match s.to_lowercase().as_str() {
      "tmux" => Ok(BackendKind::Tmux),
      "herdr" => Ok(BackendKind::Herdr),
      "zmux" => Ok(BackendKind::Zmux),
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

/// Resolve the effective existence policy: CLI flag > env var > config > prompt.
///
/// Invalid CLI values are rejected by clap. Invalid environment and config
/// values warn and are skipped so that the next source can be used.
pub fn resolve_existing_workspace_policy(
  args: &crate::Args,
  config: &ConfigSchema,
) -> ExistingWorkspacePolicy {
  let env_policy = std::env::var(IF_EXISTS_ENV_VAR).ok();
  resolve_existing_workspace_policy_with_env(args, config, env_policy.as_deref())
}

fn resolve_existing_workspace_policy_with_env(
  args: &crate::Args,
  config: &ConfigSchema,
  env_policy: Option<&str>,
) -> ExistingWorkspacePolicy {
  if let Some(policy) = args.if_exists {
    return policy;
  }

  if let Some(selector) = env_policy.filter(|selector| !selector.trim().is_empty()) {
    match ExistingWorkspacePolicy::parse(selector) {
      Ok(policy) => return policy,
      Err(error) => tracing::warn!(
        "ignoring invalid {IF_EXISTS_ENV_VAR} selector '{selector}': {error}; using the next default"
      ),
    }
  }

  if let Some(selector) = &config.if_exists {
    match ExistingWorkspacePolicy::parse(selector) {
      Ok(policy) => return policy,
      Err(error) => tracing::warn!(
        "ignoring invalid config if_exists selector '{selector}': {error}; using prompt"
      ),
    }
  }

  ExistingWorkspacePolicy::Prompt
}

/// Warn when the resolved policy cannot be fully applied by the backend.
///
/// Tmux cannot replace an existing session. The warning is emitted before any
/// backend work starts; the backend still reports the error if the session
/// exists.
pub fn warn_if_existing_workspace_policy_unsupported(
  kind: BackendKind,
  policy: ExistingWorkspacePolicy,
) {
  if kind == BackendKind::Tmux && policy == ExistingWorkspacePolicy::Replace {
    tracing::warn!(
      "tmux cannot replace an existing session; an existing session will cause an error"
    );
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
///
/// The optional socket selector is only used by the zmux backend.
pub fn create_backend(kind: BackendKind, socket: Option<&str>) -> Box<dyn Backend> {
  match kind {
    BackendKind::Tmux => Box::new(crate::tmux::TmuxBackend::new()),
    BackendKind::Herdr => Box::new(crate::herdr::HerdrBackend::new()),
    BackendKind::Zmux => Box::new(crate::zmux::ZmuxBackend::new(socket)),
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
  fn default() -> Self { Self::new() }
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
  fn capabilities(&self) -> BackendCapabilities { self.caps }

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
  use std::collections::BTreeMap;

  use super::*;
  use crate::config::schema::{
    ConfigSchema,
    PaneSchema,
    SessionSchema,
    WindowSchema,
  };

  fn sample_config() -> ConfigSchema {
    ConfigSchema {
      session: SessionSchema {
        name: "proj".into(),
        starting_dir: Some("/tmp/proj".into()),
        command_before: None,
        environment: None,
      },
      backend: None,
      if_exists: None,
      before_script: None,
      zmux: None,
      windows: vec![
        WindowSchema {
          name: "editor".into(),
          starting_dir: None,
          workspace: None,
          focus: Some(true),
          index: None,
          layout: None,
          command_before: None,
          environment: None,
          panes: Some(vec![PaneSchema {
            name: None,
            command: Some(vec!["nvim".into()]),
            is_vertical_split: None,
            starting_dir: None,
            env: None,
            focus: None,
            environment: None,
          }]),
        },
        WindowSchema {
          name: "term".into(),
          starting_dir: Some("/tmp/proj/b".into()),
          workspace: None,
          focus: None,
          index: None,
          layout: None,
          command_before: None,
          environment: None,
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
    assert_eq!(plan.windows[0].panes[0].commands, vec![CommandSpec::Shell("nvim".into())]);
    assert_eq!(plan.windows[1].starting_dir.as_deref(), Some("/tmp/proj/b"));
  }

  #[test]
  fn plan_carries_zmux_workspaces_and_window_references() {
    let mut config = sample_config();
    config.zmux = Some(crate::config::schema::ZmuxConfigSchema {
      workspaces: vec![crate::config::schema::ZmuxWorkspaceSchema {
        name: "work".into(),
        starting_dir: Some("/tmp/proj/work".into()),
        set_active: Some(true),
      }],
    });
    config.windows[0].workspace = Some("work".into());

    let plan = WorkspacePlan::from_config(&config);
    assert_eq!(plan.zmux_workspaces.len(), 1);
    assert_eq!(plan.zmux_workspaces[0].name, "work");
    assert_eq!(plan.zmux_workspaces[0].starting_dir.as_deref(), Some("/tmp/proj/work"));
    assert!(plan.zmux_workspaces[0].set_active);
    assert_eq!(plan.windows[0].workspace.as_deref(), Some("work"));
    assert_eq!(plan.windows[1].workspace, None);
  }

  #[test]
  fn plan_preserves_pane_working_directory_and_environment() {
    let mut env = BTreeMap::new();
    env.insert("RUST_LOG".to_string(), "debug".to_string());
    let mut config = sample_config();
    config.backend = Some("herdr".into());
    config.windows[0].panes = Some(vec![PaneSchema {
      name: None,
      command: Some(vec!["cargo test".into()]),
      is_vertical_split: None,
      starting_dir: Some("/tmp/proj/tests".into()),
      env: Some(env),
      focus: None,
      environment: None,
    }]);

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
  fn rejects_named_panes_for_tmux_and_herdr_but_accepts_them_for_zmux() {
    let mut plan = WorkspacePlan::from_config(&sample_config());
    plan.windows[0].panes[0].name = Some("editor".into());
    assert!(
      plan
        .validate_against(&crate::tmux::TmuxBackend::new().capabilities())
        .is_err()
    );
    assert!(
      plan
        .validate_against(&crate::herdr::HerdrBackend::new().capabilities())
        .is_err()
    );
    assert!(
      crate::zmux::ZmuxBackend::new(None)
        .capabilities()
        .pane_names
    );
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
      completions: None,
      print_schema: false,
      backend: selector.map(str::to_string),
      if_exists: None,
      path: None,
      socket: None,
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

  #[test]
  fn parses_zmux_selector() {
    assert_eq!(BackendKind::parse("ZMUX").unwrap(), BackendKind::Zmux);
  }

  fn policy_args(policy: Option<ExistingWorkspacePolicy>) -> crate::Args {
    let mut args = backend_args(None);
    args.if_exists = policy;
    args
  }

  #[test]
  fn existence_policy_parse_accepts_config_selectors() {
    assert_eq!(ExistingWorkspacePolicy::parse(" REUSE ").unwrap(), ExistingWorkspacePolicy::Reuse);
    assert!(ExistingWorkspacePolicy::parse("reconcile").is_err());
  }

  #[test]
  fn existence_policy_resolution_precedence() {
    let config = ConfigSchema {
      if_exists: Some("fail".into()),
      ..sample_config()
    };

    assert_eq!(
      resolve_existing_workspace_policy_with_env(
        &policy_args(Some(ExistingWorkspacePolicy::Replace)),
        &config,
        Some("reuse")
      ),
      ExistingWorkspacePolicy::Replace
    );
    assert_eq!(
      resolve_existing_workspace_policy_with_env(&policy_args(None), &config, Some("REPLACE")),
      ExistingWorkspacePolicy::Replace
    );
    assert_eq!(
      resolve_existing_workspace_policy_with_env(&policy_args(None), &config, None),
      ExistingWorkspacePolicy::Fail
    );
  }

  #[test]
  fn invalid_existence_policy_env_falls_back_to_config() {
    let config = ConfigSchema {
      if_exists: Some("fail".into()),
      ..sample_config()
    };
    assert_eq!(
      resolve_existing_workspace_policy_with_env(&policy_args(None), &config, Some("bogus")),
      ExistingWorkspacePolicy::Fail
    );
  }

  #[test]
  fn existence_policy_defaults_to_prompt() {
    assert_eq!(
      resolve_existing_workspace_policy_with_env(&policy_args(None), &sample_config(), None),
      ExistingWorkspacePolicy::Prompt
    );
  }

  #[test]
  fn unsupported_details_include_config_paths() {
    let mut plan = WorkspacePlan::from_config(&sample_config());
    plan.windows[1].layout = Some("tiled".into());
    plan.windows[1].starting_dir = Some("~/.config".into());
    plan.windows[0].panes[0].starting_dir = Some("~/src".into());
    let caps = crate::zmux::ZmuxBackend::new(None).capabilities();
    let details = unsupported_details(&plan, &caps);
    assert!(
      !details
        .iter()
        .any(|detail| detail.contains("windows[1] (\"term\").starting_dir"))
    );
    assert!(
      !details
        .iter()
        .any(|detail| detail.contains("windows[0] (\"editor\").panes[0].starting_dir"))
    );
    assert!(
      details
        .iter()
        .any(|detail| detail.contains("windows[1] (\"term\").layout = \"tiled\""))
    );
  }

  #[test]
  fn implicit_split_direction_is_not_reported_as_unsupported() {
    let mut config = sample_config();
    let first_pane = config.windows[0].panes.as_ref().unwrap()[0].clone();
    let mut implicit_pane = first_pane.clone();
    implicit_pane.is_vertical_split = None;
    config.windows[0].panes = Some(vec![first_pane, implicit_pane]);
    let plan = WorkspacePlan::from_config(&config);
    let caps = crate::zmux::ZmuxBackend::new(None).capabilities();
    assert!(
      !unsupported_details(&plan, &caps)
        .iter()
        .any(|detail| detail.contains("is_vertical_split"))
    );

    let mut explicit = plan;
    explicit.windows[0].panes[1].split = Some(SplitDirection::Vertical);
    assert!(
      unsupported_details(&explicit, &caps)
        .iter()
        .any(|detail| detail.contains("is_vertical_split = true"))
    );
  }

  #[test]
  fn unsupported_error_identifies_the_field() {
    let mut plan = WorkspacePlan::from_config(&sample_config());
    plan.windows[0].panes[0].name = Some("editor".into());
    let error = plan
      .validate_against(&crate::tmux::TmuxBackend::new().capabilities())
      .unwrap_err();
    assert!(error.to_string().contains("windows[0] (\"editor\")"));
  }
}
