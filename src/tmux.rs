//! # Tmux Module
//!
//! This module provides Rust bindings for tmux operations.
//! It is split into two submodules:
//!
//! - `command`: Functions that execute tmux commands (new-session, new-window, send-keys, etc.)
//! - `query`: Functions that query tmux state (list-windows, has-session, etc.)
//!
//! ## Session Management
//!
//! The `Session` struct is the main interface for interacting with a tmux session.
//! It provides methods to create windows, split panes, send commands, and more.

use crate::{
  backend::{
    ApplyOutcome,
    Backend,
    BackendCapabilities,
    BackendError,
    CommandSpec,
    ExistingWorkspacePolicy,
    SplitDirection,
    WindowPlan,
    WorkspaceHandle,
    WorkspacePlan,
    run_before_script,
  },
  config::schema::{
    SessionSchema,
    WindowSchema,
  },
};

pub mod command;
pub mod query;

#[allow(dead_code)]
#[derive(thiserror::Error, Debug)]
pub enum TmuxError {
  #[error("Could not create session: {0}")]
  CouldNotCreateSession(String),
  #[error("Unknown Error: {0}")]
  UnknownError(String),
}

/// Represents a tmux session with its configuration.
///
/// This struct provides methods to manage windows, panes, and commands
/// within the tmux session.
pub struct Session {
  name: String,
  config: SessionSchema,
  pub base_index: usize, // Store base-index offset (public for access from main.rs)
}

impl Session {
  /// Creates a handle for a tmux session.
  ///
  /// Session creation is owned by [`TmuxBackend`], which applies the
  /// configured existing-workspace policy before invoking tmux commands.
  pub fn new(session: SessionSchema) -> Session {
    let base_index = query::get_base_index();
    Session {
      name: session.name.clone(),
      config: session,
      base_index,
    }
  }

  /* --------------------------------------------------------- */
  /* -----------------------Queries--------------------------- */
  /* --------------------------------------------------------- */

  // // tmux list-sessions
  // #[allow(dead_code)]
  // pub fn list_sessions() -> Result<Option<Vec<String>>, TmuxError> {
  //   match Command::new("tmux").arg("list-sessions").output() {
  //     Ok(output) => {
  //       let strng = String::from_utf8_lossy(&output.stdout).to_string();
  //       println!("output: {}", strng);
  //       if output.status.success() {
  //         return Ok(Some(Vec::new()));
  //       } else {
  //         return Ok(None);
  //       }
  //     }
  //     Err(e) => Err(TmuxError::UnknownError(e.to_string())),
  //   }
  // }

  /* --------------------------------------------------------- */
  /* -----------------------Actions--------------------------- */
  /* --------------------------------------------------------- */

  /// Renames a window in the tmux session.
  ///
  /// # Arguments
  /// * `index` - The window index (0, 1, 2, etc.)
  /// * `name` - Current window name (used in target specification)
  /// * `new_name` - The new name for the window
  pub fn rename_window(&self, index: usize, name: &str) -> Result<(), TmuxError> {
    // `index` is already the real tmux index; the caller adds base-index.
    match command::rename_window(index, &self.name, name) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Respawns a window with a new starting directory.
  ///
  /// # Arguments
  /// * `window_name` - The window identifier to respawn
  /// * `path` - The new starting directory for the window
  pub fn respawn_window(&self, window_name: &str, path: &str) -> Result<(), TmuxError> {
    match command::respawn_window(&self.name, window_name, path) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Creates a new window in the tmux session.
  ///
  /// # Arguments
  /// * `config` - The window schema containing name and starting directory
  pub fn new_window(&self, config: &WindowSchema) -> Result<(), TmuxError> {
    match command::new_window(&self.config, config) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Creates a new window at a specific index in the tmux session.
  ///
  /// # Arguments
  /// * `config` - The window schema containing name and starting directory
  /// * `index` - The window index to create at
  pub fn new_window_with_index(
    &self,
    config: &WindowSchema,
    index: usize,
  ) -> Result<(), TmuxError> {
    match command::new_window_with_index(&self.config, config, index) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Kills a window in the tmux session.
  ///
  /// # Arguments
  /// * `window_id` - The window identifier to kill
  pub fn kill_window(&self, window_id: &str) -> Result<(), TmuxError> {
    match command::kill_window(&self.config.name, window_id) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Splits a window into multiple panes.
  ///
  /// # Arguments
  /// * `window_id` - The window identifier to split
  /// * `window_sdir` - Window's starting directory
  /// * `vertical` - If true, split vertically; otherwise horizontal
  pub fn split_window(
    &self,
    window_id: &str,
    window_sdir: Option<String>,
    pane_sdir: Option<String>,
    vertical: bool,
  ) -> Result<(), TmuxError> {
    match command::split_window(
      &self.name,
      window_id,
      self.config.starting_dir.clone(),
      window_sdir,
      pane_sdir,
      vertical,
    ) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Sends keystrokes/commands to a pane in a window.
  ///
  /// # Arguments
  /// * `window` - The window schema
  /// * `keys` - The keys/command to send
  /// * `pane` - Optional pane index (None for default pane)
  pub fn send_keys(
    &self,
    window: &crate::config::schema::WindowSchema,
    keys: &str,
    pane: Option<usize>,
  ) -> Result<(), TmuxError> {
    match command::send_keys(&self.config.name, &window.name, keys, pane) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Selects/focuses a window in the tmux session.
  ///
  /// # Arguments
  /// * `window` - The window schema containing the window name
  pub fn select_window(&self, window: &WindowSchema) -> Result<(), TmuxError> {
    match command::select_window(&self.config.name, &window.name) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Selects/focuses a specific pane in a window.
  ///
  /// # Arguments
  /// * `window` - The window schema containing the window name
  /// * `pane_index` - The pane index to select (0-based)
  pub fn select_pane(&self, window: &WindowSchema, pane_index: usize) -> Result<(), TmuxError> {
    match command::select_pane(&self.name, &window.name, pane_index) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Sets an environment variable in the tmux session.
  ///
  /// # Arguments
  /// * `key` - The environment variable name
  /// * `value` - The environment variable value
  pub fn set_environment(&self, key: &str, value: &str) -> Result<(), TmuxError> {
    match command::set_environment(&self.name, key, value) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }

  /// Applies a layout to a window in the tmux session.
  ///
  /// # Arguments
  /// * `window_index` - The window index
  /// * `layout` - The layout string (e.g. "main-vertical", "even-horizontal")
  pub fn select_layout(&self, window_index: usize, layout: &str) -> Result<(), TmuxError> {
    // `window_index` is already the real tmux index.
    match command::select_layout(&self.name, window_index, layout) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }
}

/// Capabilities of the tmux backend.
pub fn tmux_capabilities() -> BackendCapabilities {
  BackendCapabilities {
    explicit_window_indices: true,
    window_working_directories: true,
    pane_working_directories: true,
    pane_environment_variables: false,
    session_environment_variables: true,
    scoped_environment_variables: true,
    pane_splits: true,
    pane_names: false,
    layouts: true,
    pane_focus: true,
    direct_process_execution: false,
    output_capture: false,
    wait_for_output: false,
    attach: true,
    reconciliation: false,
    worktrees: false,
    notifications: false,
  }
}

/// tmux implementation of the [`Backend`](crate::backend::Backend) trait.
pub struct TmuxBackend;

impl TmuxBackend {
  pub fn new() -> TmuxBackend { TmuxBackend }
}

impl Default for TmuxBackend {
  fn default() -> Self { Self::new() }
}

impl Backend for TmuxBackend {
  fn capabilities(&self) -> BackendCapabilities { tmux_capabilities() }

  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError> {
    use command::*;
    use query::*;

    match policy {
      ExistingWorkspacePolicy::Reconcile => {
        return Err(BackendError::Unsupported(
          "reconciliation for the tmux backend; use `--if-exists reuse` or replace manually".into(),
        ));
      }
      ExistingWorkspacePolicy::Reuse
      | ExistingWorkspacePolicy::Fail
      | ExistingWorkspacePolicy::Replace
      | ExistingWorkspacePolicy::Prompt => {}
    }

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_string());

    if session_exists(plan.name.clone()).map_err(|e| BackendError::CommandFailed(e.to_string()))? {
      let effective_policy = if policy == ExistingWorkspacePolicy::Prompt {
        crate::backend::prompt_for_replacement(&plan.name)?
      } else {
        policy
      };
      return match effective_policy {
        ExistingWorkspacePolicy::Reuse => Ok(ApplyOutcome::Reused(WorkspaceHandle {
          id: plan.name.clone(),
        })),
        ExistingWorkspacePolicy::Fail => Err(BackendError::AlreadyExists(plan.name.clone())),
        ExistingWorkspacePolicy::Replace => Err(BackendError::Unsupported(format!(
          "replacement of tmux session '{}'; remove it with `tmux kill-session -t {}` first or choose `--if-exists reuse`/`--if-exists fail`",
          plan.name, plan.name
        ))),
        ExistingWorkspacePolicy::Prompt | ExistingWorkspacePolicy::Reconcile => {
          unreachable!("prompt is resolved before applying the policy")
        }
      };
    }

    run_before_script(plan)?;
    new_session(plan.name.clone(), Some(starting_dir.clone()))
      .map_err(|e| BackendError::CommandFailed(e.to_string()))?;

    let session = Session::new(SessionSchema {
      name: plan.name.clone(),
      starting_dir: plan.starting_dir.clone(),
      command_before: None,
      environment: None,
    });
    let base_index = session.base_index;

    for (key, value) in &plan.environment {
      session
        .set_environment(key, value)
        .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
    }

    let configuration = (|| -> Result<(), BackendError> {
      let mut active_windows: Vec<WindowPlan> = Vec::new();
      for (i, window) in plan.windows.iter().enumerate() {
        let wdir = window
          .starting_dir
          .clone()
          .unwrap_or_else(|| starting_dir.clone());
        let window_idx = window.index.unwrap_or(i + base_index);

        if i == 0 {
          session
            .respawn_window(&window_idx.to_string(), &wdir)
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
          session
            .rename_window(window_idx, &window.name)
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        } else {
          session
            .new_window(&window_schema(window))
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        }

        for (key, value) in &window.environment {
          session
            .set_environment(key, value)
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        }

        let mut focused_pane: Option<usize> = None;
        if !window.panes.is_empty() {
          for (j, pane) in window.panes.iter().enumerate() {
            if j == 0 {
              if let Some(pane_dir) = &pane.starting_dir {
                command::respawn_pane(&plan.name, &window.name, pane_dir)
                  .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
              }
            } else {
              let vertical = matches!(pane.split, Some(SplitDirection::Vertical));
              session
                .split_window(
                  &window.name,
                  window.starting_dir.clone(),
                  pane.starting_dir.clone(),
                  vertical,
                )
                .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
            }

            if pane.focus && focused_pane.is_none() {
              focused_pane = Some(j);
            } else if pane.focus {
              tracing::warn!(
                "multiple panes marked as focused in window '{}'; using pane {}",
                window.name,
                focused_pane.unwrap_or_default()
              );
            }

            for (key, value) in &pane.environment {
              session
                .set_environment(key, value)
                .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
            }

            for pre in [&plan.command_before, &window.command_before]
              .into_iter()
              .flatten()
            {
              session
                .send_keys(&window_schema(window), pre, None)
                .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
            }
            for cmd in &pane.commands {
              let command = match cmd {
                CommandSpec::Shell(s) => s.clone(),
              };
              session
                .send_keys(&window_schema(window), &command, None)
                .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
            }
          }
        }

        if let Some(layout) = &window.layout {
          session
            .select_layout(window_idx, layout)
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        }
        if let Some(pane_idx) = focused_pane {
          session
            .select_pane(&window_schema(window), pane_idx)
            .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        }

        if window.active {
          active_windows.push(window.clone());
        }
      }

      if !active_windows.is_empty() {
        session
          .select_window(&window_schema(&active_windows[0]))
          .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
      }
      Ok(())
    })();

    if let Err(error) = configuration {
      let cleanup =
        command::kill_session(&plan.name).map_err(|e| BackendError::CommandFailed(e.to_string()));
      return Err(match cleanup {
        Ok(()) => error,
        Err(cleanup_error) => {
          BackendError::CommandFailed(format!("{error}; cleanup failed: {cleanup_error}"))
        }
      });
    }

    Ok(ApplyOutcome::Created(WorkspaceHandle {
      id: plan.name.clone(),
    }))
  }

  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError> {
    // On success this execs the tmux client and never returns.
    let err = command::attach(&SessionSchema {
      name: handle.id.clone(),
      starting_dir: None,
      command_before: None,
      environment: None,
    });
    Err(BackendError::CommandFailed(err.to_string()))
  }
}

/// Build a `WindowSchema` view for tmux commands that take one.
fn window_schema(w: &WindowPlan) -> WindowSchema {
  WindowSchema {
    name: w.name.clone(),
    starting_dir: w.starting_dir.clone(),
    workspace: None,
    focus: Some(w.active),
    index: w.index,
    layout: w.layout.clone(),
    command_before: w.command_before.clone(),
    environment: Some(w.environment.iter().cloned().collect()),
    panes: None,
  }
}
