use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{
  Deserialize,
  Serialize,
};

/// Represents the complete muxrs configuration loaded from muxrs.json.
///
/// This is the root configuration structure that defines a tmux session
/// with its windows and panes.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct ConfigSchema {
  /// The tmux session configuration (name and default starting directory)
  pub session: SessionSchema,
  /// List of windows to create in the tmux session.
  /// Defaults to an empty vec if not specified.
  #[serde(default)]
  pub windows: Vec<WindowSchema>,
  /// Script to run before building the tmux session (new sessions only).
  /// Runs via `sh -c`. If the script exits non-zero, session creation is aborted.
  /// Supports variable substitution (e.g. `%selected_directory%`).
  #[serde(default)]
  pub before_script: Option<String>,
}

impl ConfigSchema {
  /// Creates a new ConfigSchema with the given session and windows.
  #[allow(dead_code)]
  pub fn new(session: SessionSchema, windows: Vec<WindowSchema>) -> ConfigSchema {
    ConfigSchema {
      session,
      windows,
      before_script: None,
    }
  }
}

impl Default for ConfigSchema {
  fn default() -> Self {
    ConfigSchema {
      before_script: None,
      session: SessionSchema {
        name: "%selected_directory_short%".to_string(),
        starting_dir: Some("%selected_directory%".to_string()),
        command_before: None,
        environment: None,
      },
      windows: vec![
        WindowSchema {
          name: "nvim".to_string(),
          starting_dir: None,
          focus: Some(true),
          index: None,
          layout: None,
          command_before: None,
          environment: None,
          panes: Some(vec![PaneSchema {
            command: Some(vec!["nvim".to_string()]),
            is_vertical_split: None,
            focus: None,
            environment: None,
          }]),
        },
        WindowSchema {
          name: "terminal".to_string(),
          starting_dir: None,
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
}

/// Defines a tmux session with a name and optional default starting directory.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct SessionSchema {
  /// Name of the tmux session. Can use variables like `%selected_directory_short%`.
  pub name: String,
  /// Default starting directory for windows. Windows can override this.
  pub starting_dir: Option<String>,
  /// Command to run in every pane before its specific commands.
  /// Useful for version managers (nvm, rbenv), activating virtualenvs, etc.
  /// Supports variable substitution (e.g. `%selected_directory%`).
  /// Windows can override/append with their own `command_before`.
  #[serde(default)]
  pub command_before: Option<String>,
  /// Environment variables to set for the entire session.
  /// Applied after session creation. Windows and panes can override these.
  /// Both keys and values support variable substitution.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
}

/// Defines a window within a tmux session.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct WindowSchema {
  /// Name of the window (displayed in tmux status bar).
  pub name: String,
  /// Starting directory for this window. If None, uses session's starting_dir.
  pub starting_dir: Option<String>,
  /// If true, this window will be selected/activated after session creation.
  /// Also accepts the legacy key `set_active` for backward compatibility.
  #[serde(alias = "set_active")]
  pub focus: Option<bool>,
  /// Custom tmux window index (optional). Must be unique across all windows.
  /// Reasonable value < 1000. If None, auto-assigns based on position + base_index.
  pub index: Option<usize>,
  /// Tmux window layout string (e.g. "main-vertical", "even-horizontal", "tiled").
  /// Applied after all panes are created. If None, tmux default layout is used.
  #[serde(default)]
  pub layout: Option<String>,
  /// List of panes to create in this window. Each pane can run a command.
  /// Defaults to None (single pane with no command).
  /// Per-window command to run before pane commands.
  /// Runs after the session-level `command_before` (if set) and before
  /// each pane's commands. Supports variable substitution.
  #[serde(default)]
  pub command_before: Option<String>,
  /// Environment variables for this window's panes.
  /// Overrides session-level variables with the same key.
  /// Both keys and values support variable substitution.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
  #[serde(default)]
  pub panes: Option<Vec<PaneSchema>>,
}

// TODO: Add support for starting_dir on each pane
/// Defines a pane within a window.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct PaneSchema {
  /// Commands to execute in this pane, in order (e.g. ["nvim"], ["npm install", "npm run dev"]).
  pub command: Option<Vec<String>>,
  /// If true, split vertically; if false or None, split horizontally.
  pub is_vertical_split: Option<bool>, // dictates split direction [9]
  /// If true, this pane will be focused/selected after all panes are created.
  /// Only one pane per window can be focused; the first one wins if multiple are set.
  #[serde(default)]
  pub focus: Option<bool>,
  /// Environment variables for this specific pane.
  /// Overrides both session-level and window-level variables with the same key.
  /// Both keys and values support variable substitution.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
}
