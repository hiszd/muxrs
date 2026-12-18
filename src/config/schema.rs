use std::collections::{
  BTreeMap,
  HashMap,
};

use schemars::JsonSchema;
use serde::{
  Deserialize,
  Serialize,
};

/// Generates the JSON Schema for the `if_exists` selector.
fn existing_workspace_policy_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
  schemars::json_schema!({
    "type": ["string", "null"],
    "enum": ["reuse", "fail", "replace", "prompt", null]
  })
}

/// Represents the complete muxrs configuration loaded from muxrs.json.
///
/// This is the root configuration structure that defines a workspace with
/// windows (or tabs) and panes.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct ConfigSchema {
  /// The session configuration (name and default starting directory).
  pub session: SessionSchema,
  /// List of windows to create. Defaults to an empty vec if not specified.
  #[serde(default)]
  pub windows: Vec<WindowSchema>,
  /// Optional backend selector: "tmux" (default) or "herdr".
  ///
  /// Selection precedence is CLI flag, `MUXRS_BACKEND` environment variable,
  /// then this field. Selector names are case-insensitive.
  #[serde(default)]
  pub backend: Option<String>,
  /// Default action when a workspace with the configured name already exists.
  ///
  /// Resolution precedence is `--if-exists`, `MUXRS_IF_EXISTS`, local config,
  /// global config, then `prompt`. Invalid values warn and fall back.
  #[serde(default)]
  #[schemars(schema_with = "existing_workspace_policy_schema")]
  pub if_exists: Option<String>,
  /// Script to run before building the workspace (new workspaces only).
  ///
  /// Runs via `sh -c`. A non-zero exit aborts workspace creation. Supports
  /// variable substitution (e.g. `%selected_directory%`).
  #[serde(default)]
  pub before_script: Option<String>,
  /// zmux-specific options. Ignored by every other backend.
  #[serde(default)]
  pub zmux: Option<ZmuxConfigSchema>,
}

/// Global settings that cascade into local configurations.
///
/// Global configuration is intentionally limited to user-level defaults. The
/// workspace layout, session name, windows, and panes remain local to a
/// project. Local `backend` and `if_exists` values override these defaults.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct GlobalConfigSchema {
  /// Optional JSON Schema reference used by editor/LSP integrations.
  #[serde(rename = "$schema", default)]
  pub schema: Option<String>,
  /// Default backend used when the local config does not specify one.
  #[serde(default)]
  pub backend: Option<String>,
  /// Default existence policy used when the local config does not specify one.
  #[serde(default)]
  pub if_exists: Option<String>,
}

impl ConfigSchema {
  /// Creates a new `ConfigSchema` with the given session and windows.
  #[allow(dead_code)]
  pub fn new(session: SessionSchema, windows: Vec<WindowSchema>) -> ConfigSchema {
    ConfigSchema {
      session,
      windows,
      backend: None,
      if_exists: None,
      before_script: None,
      zmux: None,
    }
  }
}

impl Default for ConfigSchema {
  fn default() -> Self {
    ConfigSchema {
      before_script: None,
      backend: None,
      if_exists: None,
      zmux: None,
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
          workspace: None,
          focus: Some(true),
          index: None,
          layout: None,
          command_before: None,
          environment: None,
          panes: Some(vec![PaneSchema {
            name: None,
            command: Some(vec!["nvim".to_string()]),
            is_vertical_split: None,
            starting_dir: None,
            env: None,
            focus: None,
            environment: None,
          }]),
        },
        WindowSchema {
          name: "terminal".to_string(),
          starting_dir: None,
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
}

/// Defines a session (or workspace) with a name and optional starting directory.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct SessionSchema {
  /// Name of the session. Can use variables like `%selected_directory_short%`.
  pub name: String,
  /// Default starting directory for windows. Windows can override this.
  pub starting_dir: Option<String>,
  /// Command to run in every pane before its specific commands.
  ///
  /// Useful for version managers (nvm, rbenv), activating virtualenvs, etc.
  /// Supports variable substitution. Windows can override with their own
  /// `command_before`.
  #[serde(default)]
  pub command_before: Option<String>,
  /// Environment variables applied to the whole workspace.
  ///
  /// Windows and panes can override these with the same key. Both keys and
  /// values support variable substitution.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
}

/// Defines a window (or tab) within a workspace.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct WindowSchema {
  /// Name of the window (displayed in the status bar).
  pub name: String,
  /// Starting directory for this window. Falls back to the session directory.
  pub starting_dir: Option<String>,
  /// Name of the zmux Workspace this window's Tabs belong to.
  ///
  /// References an entry in `zmux.workspaces`. Windows without a reference
  /// belong to the first declared zmux Workspace. Ignored by other backends.
  #[serde(default)]
  pub workspace: Option<String>,
  /// If true, select this window after the workspace is created.
  ///
  /// Also accepts the legacy key `set_active` for backward compatibility.
  #[serde(alias = "set_active")]
  pub focus: Option<bool>,
  /// Custom window index. Must be unique when specified.
  pub index: Option<usize>,
  /// Tmux layout string (e.g. "main-vertical", "tiled").
  #[serde(default)]
  pub layout: Option<String>,
  /// Command to run in each pane before the pane's own commands.
  #[serde(default)]
  pub command_before: Option<String>,
  /// Environment variables for this window's panes.
  ///
  /// Overrides session-level variables with the same key.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
  /// Panes to create in this window. `None` means a single default pane.
  #[serde(default)]
  pub panes: Option<Vec<PaneSchema>>,
}

/// Defines a pane within a window.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct PaneSchema {
  /// Optional pane name.
  ///
  /// The zmux backend uses this as the Tab name. tmux and Herdr reject named panes.
  #[serde(default)]
  pub name: Option<String>,
  /// Commands to execute in this pane, in order.
  pub command: Option<Vec<String>>,
  /// If true, split vertically; if false or None, split horizontally.
  pub is_vertical_split: Option<bool>,
  /// Optional working directory for this pane (capability-gated).
  pub starting_dir: Option<String>,
  /// Environment variables for processes launched in this pane.
  ///
  /// Herdr supports this directly; tmux rejects it as unsupported.
  #[serde(default)]
  pub env: Option<BTreeMap<String, String>>,
  /// If true, focus this pane after all panes are created.
  #[serde(default)]
  pub focus: Option<bool>,
  /// Environment variables for this specific pane.
  ///
  /// Overrides session- and window-level variables with the same key.
  #[serde(default)]
  pub environment: Option<HashMap<String, String>>,
}

/// zmux-specific configuration.
///
/// Only the zmux backend reads this block; every other backend ignores it.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct ZmuxConfigSchema {
  /// Workspaces to create in the Session, in creation order.
  ///
  /// The first entry is the default Workspace: windows without a
  /// `workspace` reference belong to it, and attachment lands on it unless
  /// an explicit focus overrides it. Declared Workspaces are created even
  /// when no window references them.
  pub workspaces: Vec<ZmuxWorkspaceSchema>,
}

/// A zmux Workspace within a Session.
#[derive(JsonSchema, Serialize, Deserialize, Debug, Clone)]
pub struct ZmuxWorkspaceSchema {
  /// Name of the Workspace. Windows reference it via `workspace`.
  pub name: String,
  /// Starting directory for new Tabs in this Workspace.
  ///
  /// Falls back to the session directory. A window or pane `starting_dir`
  /// is still applied with a `cd` inside its Tab on top of this baseline.
  #[serde(default)]
  pub starting_dir: Option<String>,
  /// If true, focus this Workspace (its first Tab) after creation.
  ///
  /// Also accepts the legacy key `focus` for consistency with windows.
  /// The last explicit focus in the config wins.
  #[serde(default, alias = "focus")]
  pub set_active: Option<bool>,
}
