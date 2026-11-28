//! # Tmux Command Module
//!
//! This module provides Rust bindings for executing tmux commands.
//! Each function corresponds to a specific tmux command.
//!
//! ## Available Commands
//! - `new_session`: Creates a new tmux session
//! - `attach`: Attaches to an existing tmux session
//! - `kill_window`: Kills a tmux window
//! - `select_window`: Selects/focuses a tmux window
//! - `split_window`: Splits a window into multiple panes
//! - `new_window`: Creates a new window in a session
//! - `rename_window`: Renames an existing window
//! - `respawn_window`: Respawns a window with a new command
//! - `send_keys`: Sends keystrokes to a pane

use std::{
  os::unix::process::CommandExt,
  process::{
    Command,
    Output,
  },
};

use crate::config::schema::SessionSchema;

#[allow(dead_code)]
#[derive(thiserror::Error, Debug)]
pub enum TmuxCommandError {
  #[error("Could not create session: {0}")]
  CouldNotCreateSession(String),
  #[error("Unknown Error: {0}")]
  UnknownError(String),
}

fn check_output(operation: &str, output: Output) -> Result<(), TmuxCommandError> {
  if output.status.success() {
    Ok(())
  } else {
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(TmuxCommandError::UnknownError(format!(
      "{operation} failed ({}): {}",
      output.status,
      stderr.trim()
    )))
  }
}

/// Creates a new tmux session with the given name and optional starting directory.
///
/// # Arguments
/// * `name` - Name of the new session
/// * `start_dir` - Optional starting directory for the session
///
/// # Returns
/// Ok(()) on success, or TmuxCommandError on failure.
// tmux new-session -d -s {session_name}
#[allow(dead_code)]
pub fn new_session(name: String, start_dir: Option<String>) -> Result<(), TmuxCommandError> {
  let mut cmd = Command::new("tmux");
  cmd.arg("new-session").arg("-d").arg("-s").arg(name);
  if let Some(sd) = start_dir {
    cmd.arg("-c").arg(sd);
  }
  match cmd.output() {
    Ok(output) => check_output("tmux new-session", output),
    Err(e) => Err(TmuxCommandError::CouldNotCreateSession(e.to_string())),
  }
}

/// Kills an existing tmux session by name.
///
/// # Arguments
/// * `name` - Name of the session to kill
// tmux kill-session -t {name}
#[allow(dead_code)]
pub fn kill_session(name: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("kill-session")
    .arg("-t")
    .arg(name)
    .output()
  {
    Ok(output) => check_output("tmux kill-session", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Attaches to an existing tmux session.
///
/// # Arguments
/// * `session` - The session schema containing the session name to attach to
///
/// Note: This function uses `exec()` which replaces the current process.
// tmux focus-window -t {sessionname}:{windowname}
#[allow(dead_code)]
pub fn attach(session: &SessionSchema) -> TmuxCommandError {
  let e = Command::new("tmux")
    .arg("attach")
    .arg("-t")
    .arg(&session.name)
    .exec();
  TmuxCommandError::UnknownError(e.to_string())
}

/* **********************************************
*                Window Commands
********************************************** */

/// Kills a window in a tmux session.
///
/// # Arguments
/// * `session_id` - The session identifier
/// * `window_id` - The window identifier to kill
// tmux
#[allow(dead_code)]
pub fn kill_window(session_id: &str, window_id: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("kill-window")
    .arg("-t")
    .arg(format!("{}:{}", &session_id, &window_id))
    .output()
  {
    Ok(output) => check_output("tmux kill-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Selects/focuses a window in a tmux session.
///
/// # Arguments
/// * `session_id` - The session identifier
/// * `window_id` - The window identifier to select
// tmux select-window -t {session}:{window}
#[allow(dead_code)]
pub fn select_window(session_id: &str, window_id: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("select-window")
    .arg("-t")
    .arg(format!("{}:{}", &session_id, &window_id))
    .output()
  {
    Ok(output) => check_output("tmux select-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Applies a layout to a window in a tmux session.
///
/// # Arguments
/// * `session_id` - The session identifier
/// * `window_index` - The window index
/// * `layout` - The layout string (e.g. "main-vertical", "even-horizontal")
// tmux select-layout -t {session}:{window} {layout}
#[allow(dead_code)]
pub fn select_layout(
  session_id: &str,
  window_index: usize,
  layout: &str,
) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("select-layout")
    .arg("-t")
    .arg(format!("{}:{}", session_id, window_index))
    .arg(layout)
    .output()
  {
    Ok(_) => Ok(()),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Splits a window into multiple panes.
///
/// # Arguments
/// * `session_id` - The session identifier
/// * `window_id` - The window identifier to split
/// * `session_sdir` - Session's starting directory (fallback)
/// * `window_sdir` - Window's starting directory
/// * `pane_sdir` - Pane's starting directory, overriding the window directory
/// * `vertical` - If true, split vertically; otherwise horizontal
// tmux split-window -t {session}:{window}
#[allow(dead_code)]
pub fn split_window(
  session_id: &str,
  window_id: &str,
  session_sdir: Option<String>,
  window_sdir: Option<String>,
  pane_sdir: Option<String>,
  vertical: bool,
) -> Result<(), TmuxCommandError> {
  let sdir = pane_sdir
    .or(window_sdir)
    .or(session_sdir)
    .unwrap_or(".".to_string());
  match Command::new("tmux")
    .arg("split-window")
    .arg("-t")
    .arg(format!("{}:{}", session_id, window_id))
    .arg("-c")
    .arg(sdir)
    .arg(if vertical { "-v" } else { "-h" })
    .output()
  {
    Ok(output) => check_output("tmux split-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Creates a new window in a tmux session.
///
/// # Arguments
/// * `session` - The session schema
/// * `window` - The window schema containing name and starting directory
// tmux new-window -t {session}:{index} -n {window_name}
#[allow(dead_code)]
pub fn new_window(
  session: &crate::config::schema::SessionSchema,
  window: &crate::config::schema::WindowSchema,
) -> Result<(), TmuxCommandError> {
  let path = match window.starting_dir.clone() {
    Some(p) => p,
    None => session.starting_dir.clone().unwrap_or(".".to_string()),
  };
  match Command::new("tmux")
    .arg("new-window")
    .arg("-t")
    .arg(session.name.clone())
    .arg("-n")
    .arg(window.name.clone())
    .arg("-c")
    .arg(path)
    .output()
  {
    Ok(output) => check_output("tmux new-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Creates a new window in a tmux session at a specific index.
///
/// # Arguments
/// * `session` - The session schema
/// * `window` - The window schema containing name and starting directory
/// * `index` - The window index to create at
// tmux new-window -t {session}:{index} -n {window_name}
#[allow(dead_code)]
pub fn new_window_with_index(
  session: &crate::config::schema::SessionSchema,
  window: &crate::config::schema::WindowSchema,
  index: usize,
) -> Result<(), TmuxCommandError> {
  let path = match window.starting_dir.clone() {
    Some(p) => p,
    None => session.starting_dir.clone().unwrap_or(".".to_string()),
  };
  match Command::new("tmux")
    .arg("new-window")
    .arg("-t")
    .arg(format!("{}:{}", session.name, index))
    .arg("-n")
    .arg(window.name.clone())
    .arg("-c")
    .arg(path)
    .output()
  {
    Ok(output) => {
      let strng = String::from_utf8_lossy(&output.stdout).to_string();
      println!("output: {}", strng);
      Ok(())
    }
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Renames a window in a tmux session.
///
/// # Arguments
/// * `index` - The window index (0, 1, 2, etc.)
/// * `name` - Current window name (used in target specification)
/// * `new_name` - The new name for the window
// tmux rename-window -t {session}:0 {window_name}
#[allow(dead_code)]
pub fn rename_window(index: usize, name: &str, new_name: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("rename-window")
    .arg("-t")
    .arg(format!("{}:{}", name, index))
    .arg(new_name)
    .output()
  {
    Ok(output) => check_output("tmux rename-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Respawns a window with a new starting directory, replacing its initial shell.
///
/// The `-k` flag is required when creating a workspace because `new-session`
/// starts an initial shell that is still active.
///
/// # Arguments
/// * `session_id` - The session identifier
/// * `window_id` - The window identifier to respawn
/// * `path` - The new starting directory for the window
// tmux respawn-window -t {session_id}:{window_id} -c {path}
#[allow(dead_code)]
pub fn respawn_window(
  session_id: &str,
  window_id: &str,
  path: &str,
) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("respawn-window")
    .arg("-k")
    .arg("-t")
    .arg(format!("{}:{}", session_id, window_id))
    .arg("-c")
    .arg(path)
    .output()
  {
    Ok(output) => check_output("tmux respawn-window", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Selects/focuses a specific pane in a window.
///
/// # Arguments
/// * `session_name` - The session name
/// * `window_name` - The window name
/// * `pane_index` - The pane index to select
// tmux select-pane -t {session}:{window}.{pane_index}
#[allow(dead_code)]
pub fn select_pane(
  session_name: &str,
  window_name: &str,
  pane_index: usize,
) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("select-pane")
    .arg("-t")
    .arg(format!("{}:{}.{}", session_name, window_name, pane_index))
    .output()
  {
    Ok(_) => Ok(()),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Sets an environment variable in a tmux session.
///
/// # Arguments
/// * `session_name` - The session name
/// * `key` - The environment variable name
/// * `value` - The environment variable value
// tmux set-environment -t {session} {key} {value}
#[allow(dead_code)]
pub fn set_environment(session_name: &str, key: &str, value: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("set-environment")
    .arg("-t")
    .arg(session_name)
    .arg(key)
    .arg(value)
    .output()
  {
    Ok(_) => Ok(()),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/* **********************************************
*                Pane Commands
********************************************** */

/// Respawns the active pane in a tmux window with a new working directory.
///
/// # Arguments
/// * `session_id` - The tmux session identifier
/// * `window_id` - The tmux window identifier
/// * `path` - The pane's starting directory
pub fn respawn_pane(session_id: &str, window_id: &str, path: &str) -> Result<(), TmuxCommandError> {
  match Command::new("tmux")
    .arg("respawn-pane")
    .arg("-k")
    .arg("-t")
    .arg(format!("{}:{}", session_id, window_id))
    .arg("-c")
    .arg(path)
    .output()
  {
    Ok(output) => check_output("tmux respawn-pane", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}

/// Sends keystrokes/commands to a pane in a tmux window.
///
/// # Arguments
/// * `session_name` - The session name
/// * `window_name` - The window name
/// * `keys` - The keys/command to send
/// * `pane` - Optional pane index (None for default pane)
pub fn send_keys(
  session_name: &str,
  window_name: &str,
  keys: &str,
  pane: Option<usize>,
) -> Result<(), TmuxCommandError> {
  let id = match pane {
    Some(p) => format!("{}:{}.{}", session_name, window_name, p),
    None => format!("{}:{}", session_name, window_name),
  };
  match Command::new("tmux")
    .arg("send-keys")
    .arg("-t")
    .arg(id)
    .arg(keys)
    .arg("C-m")
    .output()
  {
    Ok(output) => check_output("tmux send-keys", output),
    Err(e) => Err(TmuxCommandError::UnknownError(e.to_string())),
  }
}
