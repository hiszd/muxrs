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

use crate::backend::{
  Backend, BackendCapabilities, BackendError, CommandSpec, CreateOutcome, IfExists, SplitDirection,
  WindowPlan, WorkspaceHandle, WorkspacePlan,
};
use crate::config::schema::{SessionSchema, WindowSchema};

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
  /// Creates a new tmux session or returns an error if it already exists.
  ///
  /// # Arguments
  /// * `session` - The session schema containing name and starting directory
  ///
  /// # Returns
  /// A new `Session` instance, or TmuxError if creation fails.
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
    vertical: bool,
  ) -> Result<(), TmuxError> {
    match command::split_window(
      &self.name,
      window_id,
      self.config.starting_dir.clone(),
      window_sdir,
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
}

/// Capabilities of the tmux backend.
pub fn tmux_capabilities() -> BackendCapabilities {
  BackendCapabilities {
    explicit_window_indices: true,
    pane_working_directories: true,
    pane_environment_variables: false,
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
  pub fn new() -> TmuxBackend {
    TmuxBackend
  }
}

impl Default for TmuxBackend {
  fn default() -> Self {
    Self::new()
  }
}

impl Backend for TmuxBackend {
  fn capabilities(&self) -> BackendCapabilities {
    tmux_capabilities()
  }

  fn create_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: IfExists,
  ) -> Result<CreateOutcome, BackendError> {
    use command::*;
    use query::*;

    let exists =
      session_exists(plan.name.clone()).map_err(|e| BackendError::CommandFailed(e.to_string()))?;
    if exists {
      match policy {
        IfExists::Attach | IfExists::NoOp => {
          return Ok(CreateOutcome::AlreadyExisted(WorkspaceHandle {
            id: plan.name.clone(),
          }));
        }
        IfExists::Fail => return Err(BackendError::AlreadyExists(plan.name.clone())),
        IfExists::Replace => {
          kill_session(&plan.name).map_err(|e| BackendError::CommandFailed(e.to_string()))?;
        }
      }
    }

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_string());
    new_session(plan.name.clone(), Some(starting_dir.clone()))
      .map_err(|e| BackendError::CommandFailed(e.to_string()))?;

    let session = Session::new(SessionSchema {
      name: plan.name.clone(),
      starting_dir: plan.starting_dir.clone(),
    });
    let base_index = session.base_index;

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

      if !window.panes.is_empty() {
        for (j, pane) in window.panes.iter().enumerate() {
          if j != 0 {
            let vertical = matches!(pane.split, Some(SplitDirection::Vertical));
            session
              .split_window(&window.name, window.starting_dir.clone(), vertical)
              .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
          }
          if let Some(cmd) = &pane.command {
            let command = match cmd {
              CommandSpec::Shell(s) => s.clone(),
            };
            session
              .send_keys(&window_schema(window), &command, None)
              .map_err(|e| BackendError::CommandFailed(e.to_string()))?;
          }
        }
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

    Ok(CreateOutcome::Created(WorkspaceHandle {
      id: plan.name.clone(),
    }))
  }

  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError> {
    // On success this execs the tmux client and never returns.
    let err = command::attach(&SessionSchema {
      name: handle.id.clone(),
      starting_dir: None,
    });
    Err(BackendError::CommandFailed(err.to_string()))
  }
}

/// Build a `WindowSchema` view for tmux commands that take one.
fn window_schema(w: &WindowPlan) -> WindowSchema {
  WindowSchema {
    name: w.name.clone(),
    starting_dir: w.starting_dir.clone(),
    set_active: Some(w.active),
    index: w.index,
    panes: None,
  }
}
