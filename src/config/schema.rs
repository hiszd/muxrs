use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Represents the complete muxrs configuration loaded from muxrs.json.
///
/// This is the root configuration structure that defines a tmux session
/// with its windows and panes.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ConfigSchema {
  /// The tmux session configuration (name and default starting directory)
  pub session: SessionSchema,
  /// List of windows to create in the tmux session.
  /// Defaults to an empty vec if not specified.
  #[serde(default)]
  pub windows: Vec<WindowSchema>,
  /// Optional backend selector: "tmux" (default) or "herdr".
  /// Selection precedence is CLI flag, `MUXRS_BACKEND` environment variable,
  /// then this field. Selector names are case-insensitive.
  #[serde(default)]
  pub backend: Option<String>,
}

/// Global settings that cascade into local configurations.
///
/// Global configuration is intentionally limited to user-level defaults. The
/// workspace layout, session name, windows, and panes remain local to a
/// project. A local `backend` overrides this global backend when specified.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct GlobalConfigSchema {
  /// Optional JSON Schema reference used by editor/LSP integrations.
  #[serde(rename = "$schema", default)]
  pub schema: Option<String>,
  /// Default backend used when the local config does not specify one.
  #[serde(default)]
  pub backend: Option<String>,
}

impl ConfigSchema {
  /// Creates a new ConfigSchema with the given session and windows.
  #[allow(dead_code)]
  pub fn new(session: SessionSchema, windows: Vec<WindowSchema>) -> ConfigSchema {
    ConfigSchema {
      session,
      windows,
      backend: None,
    }
  }
}

impl Default for ConfigSchema {
  fn default() -> Self {
    ConfigSchema {
      session: SessionSchema {
        name: "%selected_directory_short%".to_string(),
        starting_dir: Some("%selected_directory%".to_string()),
      },
      windows: vec![
        WindowSchema {
          name: "nvim".to_string(),
          starting_dir: None,
          set_active: Some(true),
          index: None, // ✅ Auto-assign (will be 0 or base_index)
          panes: Some(vec![PaneSchema {
            command: Some("nvim".to_string()),
            is_vertical_split: None,
            starting_dir: None,
            env: None,
          }]),
        },
        WindowSchema {
          name: "terminal".to_string(),
          starting_dir: None,
          set_active: None,
          index: None, // ✅ Auto-assign (will be 1 or base_index+1)
          panes: None,
        },
      ],
      backend: None,
    }
  }
}

/// Defines a tmux session with a name and optional default starting directory.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SessionSchema {
  /// Name of the tmux session. Can use variables like `%selected_directory_short%`.
  pub name: String,
  /// Default starting directory for windows. Windows can override this.
  pub starting_dir: Option<String>,
}

/// Defines a window within a tmux session.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WindowSchema {
  /// Name of the window (displayed in tmux status bar).
  pub name: String,
  /// Starting directory for this window. If None, uses session's starting_dir.
  pub starting_dir: Option<String>,
  /// If true, this window will be selected/activated after session creation.
  pub set_active: Option<bool>,
  /// Custom tmux window index (optional). Must be unique across all windows.
  /// Reasonable value < 1000. If None, auto-assigns based on position + base_index.
  pub index: Option<usize>,
  /// List of panes to create in this window. Each pane can run a command.
  /// Defaults to None (single pane with no command).
  #[serde(default)]
  pub panes: Option<Vec<PaneSchema>>,
}

/// Defines a pane within a window.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PaneSchema {
  /// Command to execute in this pane (e.g., "nvim", "top", "htop").
  pub command: Option<String>,
  /// If true, split vertically; if false or None, split horizontally.
  pub is_vertical_split: Option<bool>, // dictates split direction [9]
  /// Optional working directory for this pane.
  pub starting_dir: Option<String>,
  /// Environment variables for processes launched in this pane.
  #[serde(default)]
  pub env: Option<BTreeMap<String, String>>,
}
