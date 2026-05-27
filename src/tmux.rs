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

use crate::config::schema::{
  SessionSchema,
  WindowSchema,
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
  /// Creates a new tmux session or returns an error if it already exists.
  ///
  /// # Arguments
  /// * `session` - The session schema containing name and starting directory
  ///
  /// # Returns
  /// A new `Session` instance, or TmuxError if creation fails.
  pub fn new(session: SessionSchema) -> Result<Session, TmuxError> {
    // Query tmux base-index before creating session
    let base_index = query::get_base_index();

    match query::session_exists(session.name.clone()) {
      Ok(b) => match b {
        false => {
          match command::new_session(
            session.name.clone(),
            Some(session.starting_dir.clone().unwrap_or(".".to_string())),
          ) {
            Ok(_) => {}
            Err(e) => {
              return Err(TmuxError::CouldNotCreateSession(e.to_string()));
            }
          }
          Ok(Session {
            name: session.name.clone(),
            config: session,
            base_index, // Store it
          })
        }
        true => Err(TmuxError::CouldNotCreateSession("Session already exists".to_string())),
      },
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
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
    let actual_index = index + self.base_index; // ✅ Adjust for base-index
    match command::rename_window(actual_index, &self.name, name) {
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
    let actual_index = window_index + self.base_index;
    match command::select_layout(&self.name, actual_index, layout) {
      Ok(_) => Ok(()),
      Err(e) => Err(TmuxError::UnknownError(e.to_string())),
    }
  }
}
