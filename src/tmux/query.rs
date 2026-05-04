//! # Tmux Query Module
//!
//! This module provides functions to query tmux state and information.
//! Unlike the `command` module which executes actions, this module
//! retrieves information about existing sessions, windows, and panes.
//!
//! ## Available Queries
//! - `get_windows`: Lists all windows in a tmux session
//! - `session_exists`: Checks if a session with the given name exists
//! - `list_sessions`: Lists all existing tmux sessions

use std::process::Command;

use regex::Regex;

use crate::config::schema::SessionSchema;

#[allow(dead_code)]
#[derive(Debug)]
pub struct TmuxSession {
  name: String,
  windows: Vec<TmuxWindow>,
}

#[allow(dead_code)]
#[derive(Debug)]
pub struct TmuxWindow {
  name: String,
  active: bool,
  last: bool,
  panes: usize,
}

#[allow(dead_code)]
#[derive(thiserror::Error, Debug)]
/// Errors that can occur when querying tmux state.
pub enum TmuxQueryError {
  /// An unknown error occurred during the query operation.
  #[error("Unknown Error: {0}")]
  UnknownError(String),
}

/// Retrieves all windows in the specified tmux session.
///
/// # Arguments
/// * `session` - The session schema containing the session name
///
/// # Returns
/// A vector of TmuxWindow structs, or TmuxQueryError on failure.
pub fn get_windows(session: &SessionSchema) -> Result<Vec<TmuxWindow>, TmuxQueryError> {
  match Command::new("tmux")
    .arg("list-windows")
    .arg("-t")
    .arg(session.name.clone())
    .output()
  {
    Ok(output) => {
      let strng = String::from_utf8_lossy(&output.stdout).to_string();
      tracing::info!("list-windows");
      // go over each line of the output
      let lines = strng.lines().collect::<Vec<&str>>();
      let mut windows = Vec::new();
      let re =
        Regex::new(r"(?P<num>\d): (?P<name>\w+)(?P<indicator>\W?)\s\((?P<panes>\d+) panes\)")
          .unwrap();
      for line in lines {
        // get the name of the window by starting at character 2
        // the lines could look like any of the following lines:
        // 0: nvim (2 panes) [254x66] [layout 0bdc,254x66,0,0{127x66,0,0,69,126x66,128,0,70}] @64
        // 1: terminal- (1 panes) [254x66] [layout 6523,254x66,0,0,71] @65
        // 2: fish* (1 panes) [254x66] [layout 6526,254x66,0,0,74] @68 (active)
        let mat = match re.captures(line) {
          Some(mat) => mat,
          None => return Err(TmuxQueryError::UnknownError("Could not parse line".to_string())),
        };
        let indicator = match mat.name("indicator") {
          Some(indicator) => indicator.as_str(),
          None => " ",
        };
        let wind = TmuxWindow {
          name: mat.name("name").unwrap().as_str().to_string(),
          panes: mat.name("panes").unwrap().as_str().parse().unwrap(),
          active: indicator == "*",
          last: indicator == "-",
        };
        windows.push(wind);
      }
      Ok(windows)
    }
    Err(e) => {
      tracing::error!("Error: {}", e);
      Err(TmuxQueryError::UnknownError(e.to_string()))
    }
  }
}

// pub fn get_sessions() -> Result<Vec, TmuxEncodeError> {
// }

// tmux has-session -t {name}
/// Returns true if the session exists
#[allow(dead_code)]
pub fn session_exists(name: String) -> Result<bool, TmuxQueryError> {
  match list_sessions() {
    Ok(v) => {
      if v.contains(&name) {
        Ok(true)
      } else {
        Ok(false)
      }
    }
    Err(e) => Err(e),
  }
}

#[allow(dead_code)]
/// Retrieves the tmux base-index option (default window index).
///
/// # Returns
/// The base-index value (usually 0 or 1), defaults to 0 if not set.
pub fn get_base_index() -> usize {
  match Command::new("tmux")
    .arg("show-options")
    .arg("-g")
    .arg("base-index")
    .output()
  {
    Ok(output) => {
      if output.status.success() {
        let string = String::from_utf8_lossy(&output.stdout).to_string();
        // Output format: "base-index 1"
        if let Some(value) = string.split_whitespace().nth(1) {
          return value.trim().parse().unwrap_or(0);
        }
      }
      0 // Default if not set
    }
    Err(_) => 0, // Default on error
  }
}

pub fn list_sessions() -> Result<Vec<String>, TmuxQueryError> {
  match Command::new("tmux")
    .arg("list-sessions")
    .arg("-F")
    .arg("'#S'")
    .output()
  {
    Ok(output) => {
      let strng = String::from_utf8_lossy(&output.stdout).to_string();
      let svec: Vec<String> = strng
        .lines()
        .map(|s| s.to_string().replace("'", ""))
        .collect();
      Ok(svec)
    }
    Err(e) => Err(TmuxQueryError::UnknownError(e.to_string())),
  }
}
