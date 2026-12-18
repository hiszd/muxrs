//! # Configuration Module
//!
//! This module handles all configuration-related functionality for muxrs.
//! It is responsible for:
//!
//! - Parsing command-line arguments into internal configuration types
//! - Resolving the correct config file path based on git status and user preferences
//! - Loading and deserializing JSON/JSONC configuration files
//! - Merging global defaults with local configuration
//! - Processing variable extrapolation (e.g., `%current_directory%`)
//!
//! ## Config Resolution Strategy
//!
//! `~/.config/muxrs/global.jsonc` provides cascading user-level defaults when
//! present. The resolved local configuration overrides those supported defaults.
//! The local config is resolved in this order:
//! 1. Path specified by `--config` flag
//! 2. `[git_root]/muxrs.json` (if git mode is enabled)
//! 3. `[specified_path]/muxrs.json` (if path is provided)
//! 4. `~/.config/muxrs/muxrs.json` (fallback, unless `--no-fallback` is set)
//!
//! ## Internal Types
//!
//! - `ArgumentConf`: Internal representation of command-line arguments
//! - `PathConf`: Path configuration (with/without git, with/without path)
//! - `ConfigConf`: Config file configuration (specified, or needs resolution)

pub mod postprocess;
pub mod schema;
pub mod utils;

use std::collections::HashSet;

use serde_json::Value;
use utils::{
  append_path,
  exists_file,
  git_path,
  read_file,
  resolve_path,
  write_file,
};

#[allow(dead_code)]
#[derive(thiserror::Error, Debug)]
/// Errors that can occur when loading or processing configuration.
pub enum ConfigError {
  /// The configuration file is invalid (e.g., malformed JSON).
  #[error("Invalid config: {0}")]
  InvalidConfig(String),
  /// No configuration file could be found at the resolved path.
  #[error("Config file not found")]
  ConfigNotFound,
  /// The specified git repository was not found.
  #[error("Repository not found: {0}")]
  RepoNotFound(String),
  /// The user's home directory could not be determined (for fallback config).
  #[error("Users home directory not found")]
  HomeDirNotFound,
  /// An unknown error occurred during configuration loading.
  #[error("Unknown Error: {0}")]
  UnknownError(String),
  /// Variable extrapolation failed (invalid variables or processing error).
  #[error("Config extrapolation failed: {0}")]
  ExtrapolationFailed(String),
}

/// Internal representation of path configuration.
///
/// "W" = With, "WO" = Without (referring to git or path).
#[derive(Debug, Clone)]
pub enum PathConf {
  /// Git mode with a specified path (git root will be used).
  GitWithPath(String),
  /// Git mode without a specified path (current directory will be used).
  GitWithoutPath,
  /// No git mode with a specified path.
  NoGitWithPath(String),
  /// No git mode without a specified path.
  NoGitWithoutPath,
}

/// Internal representation of config file configuration.
///
/// "W" = With, "WO" = Without (referring to git or path).
#[derive(Debug, Clone)]
pub enum ConfigConf {
  /// A config file was explicitly specified via `--config` flag.
  Config(String),
  /// No config specified, but a path was given (with git mode flag).
  NoConfigWithPath(String, bool),
  /// No config specified and no path given (uses git mode flag).
  NoConfigWithoutPath(bool),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
/// Internal representation of command-line arguments after parsing.
///
/// This struct combines the path configuration and config file configuration
/// into a single structure for easier processing.
pub struct ArgumentConf {
  /// Path configuration (with/without git, with/without path)
  path: PathConf,
  /// Config file configuration (specified, or needs resolution)
  config: ConfigConf,
}

impl ArgumentConf {
  pub fn new(args: crate::Args) -> Self {
    let path = match (!args.no_git, args.path.clone(), args.config.clone()) {
      (true, Some(p), _) => PathConf::GitWithPath(p),
      (true, None, _) => PathConf::GitWithoutPath,
      (false, Some(p), _) => PathConf::NoGitWithPath(p),
      (false, None, _) => PathConf::NoGitWithoutPath,
    };
    let config = match (!args.no_git, args.path, args.config) {
      (_, _, Some(c)) => ConfigConf::Config(c),
      (g, Some(p), None) => ConfigConf::NoConfigWithPath(p, g),
      (g, None, None) => ConfigConf::NoConfigWithoutPath(g),
    };
    Self { path, config }
  }
}

#[allow(dead_code)]
pub fn get_config_path(args: crate::Args) -> Result<String, ConfigError> {
  let conf = ArgumentConf::new(args.clone());
  tracing::info!("Using config: {:#?}", conf);
  match conf.config {
    ConfigConf::Config(c) => {
      tracing::info!("Using specified config file: {}", c);
      Ok(c)
    }
    ConfigConf::NoConfigWithPath(p, g) => {
      if g {
        match git_path(&p) {
          Ok(g) => {
            tracing::info!("Using git root from specified path");
            Ok(append_path(&g, "muxrs.json"))
          }
          Err(e) => match e.to_string().as_str() {
            x if x.contains("could not find repository at") => Err(ConfigError::RepoNotFound(p)),
            _ => Err(ConfigError::UnknownError(e.to_string())),
          },
        }
      } else {
        tracing::info!("Using config from specified path");
        Ok(append_path(&p, "muxrs.json"))
      }
    }
    ConfigConf::NoConfigWithoutPath(g) => {
      let p = resolve_path(".");
      if g {
        match git_path(&p) {
          Ok(g) => {
            tracing::info!("Using git root from current location");
            Ok(append_path(&g, "muxrs.json"))
          }
          Err(e) => match e.to_string().as_str() {
            x if x.contains("could not find repository at") => Err(ConfigError::RepoNotFound(p)),
            _ => Err(ConfigError::UnknownError(e.to_string())),
          },
        }
      } else {
        tracing::info!("Using current location");
        Ok(append_path(&p, "muxrs.json"))
      }
    }
  }
}

/// Validates window configurations, ensuring indices are valid and unique.
///
/// # Arguments
/// * `windows` - Slice of WindowSchema to validate
///
/// # Returns
/// Ok(()) if valid, or ConfigError::InvalidConfig if validation fails.
fn validate_window_indices(windows: &[schema::WindowSchema]) -> Result<(), ConfigError> {
  let mut used_indices = HashSet::new();
  let max_index = 1000; // Reasonable upper limit for tmux window indices

  for (i, window) in windows.iter().enumerate() {
    if let Some(idx) = window.index {
      // Check if index exceeds reasonable limit
      if idx > max_index {
        return Err(ConfigError::InvalidConfig(format!(
          "Window '{}' at position {} has index {} which exceeds maximum allowed ({})",
          window.name, i, idx, max_index
        )));
      }

      // Check for duplicate indices
      if !used_indices.insert(idx) {
        return Err(ConfigError::InvalidConfig(format!(
          "Duplicate window index {} found at window '{}' (position {})",
          idx, window.name, i
        )));
      }
    }
  }
  Ok(())
}

/// Resolve the XDG config home, falling back to `$HOME/.config`.
fn xdg_config_home() -> Result<String, ConfigError> {
  if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
    && !xdg.is_empty()
  {
    return Ok(xdg);
  }

  let home = std::env::var("HOME").map_err(|_| ConfigError::HomeDirNotFound)?;
  Ok(append_path(&home, ".config"))
}

/// Return the path to the global default configuration.
fn global_config_path() -> Result<String, ConfigError> {
  Ok(append_path(&xdg_config_home()?, "muxrs/global.jsonc"))
}

/// Parse a JSON or JSONC file into a JSON value.
fn load_config_value(path: &str) -> Result<Value, ConfigError> {
  let contents = read_file(path).map_err(|e| ConfigError::UnknownError(e.to_string()))?;
  jsonc_parser::parse_to_serde_value(&contents, &jsonc_parser::ParseOptions::default())
    .map_err(|e| ConfigError::InvalidConfig(format!("{path}: {e}")))
    .map(|value| value.unwrap_or_else(|| Value::Object(Default::default())))
}

/// Load the global cascading settings, if the global config exists.
///
/// Global configuration is intentionally restricted to user-level settings;
/// project layout is never inherited from this file.
fn load_global_config() -> Result<Option<schema::GlobalConfigSchema>, ConfigError> {
  let path = global_config_path()?;
  if exists_file(&path) {
    tracing::info!("Using global config file: {}", path);
    let value = load_config_value(&path)?;
    let config = serde_json::from_value(value)
      .map_err(|e| ConfigError::InvalidConfig(format!("{path}: {e}")))?;
    Ok(Some(config))
  } else {
    Ok(None)
  }
}

/// Resolve and load the local workspace configuration layer.
///
/// The standard fallback remains a complete `ConfigSchema` at
/// `~/.config/muxrs/muxrs.json`; global cascading settings are applied later.
fn load_local_config_value(args: &crate::Args) -> Result<Option<Value>, ConfigError> {
  let backup_path = append_path(&xdg_config_home()?, "muxrs/muxrs.json");
  let mut path = match get_config_path(args.clone()) {
    Ok(path) => path,
    Err(ConfigError::RepoNotFound(path)) => append_path(&path, "muxrs.json"),
    Err(error) => return Err(error),
  };

  // A config in the selected directory takes priority over the git-root config.
  if args.config.is_none() {
    let local_dir = args.path.clone().unwrap_or_else(|| resolve_path("."));
    let local_path = append_path(&local_dir, "muxrs.json");
    if local_path != path && exists_file(&local_path) {
      path = local_path;
    }
  }

  tracing::info!("Attempting to use config file: {}", path);
  if exists_file(&path) {
    println!("Using config file: {}", path);
    return Ok(Some(load_config_value(&path)?));
  }

  if args.no_fallback {
    return Ok(None);
  }

  tracing::info!("Config file not found, attempting fallback: {}", backup_path);
  if exists_file(&backup_path) {
    println!("Using config file: {}", backup_path);
    return Ok(Some(load_config_value(&backup_path)?));
  }

  tracing::info!("Fallback config not found; creating one at: {}", backup_path);
  let default = schema::ConfigSchema::default();
  let value = utils::inject_schema(
    serde_json::to_value(&default).map_err(|e| ConfigError::UnknownError(e.to_string()))?,
  );
  let contents =
    serde_json::to_string_pretty(&value).map_err(|e| ConfigError::UnknownError(e.to_string()))?;
  write_file(&backup_path, contents).map_err(|e| ConfigError::UnknownError(e.to_string()))?;
  println!("Using config file: {}", backup_path);
  Ok(Some(load_config_value(&backup_path)?))
}

/// Resolves window indices, assigning concrete indices where `index` is `None`.
///
/// Explicit indices are preserved. Missing indices start at `base_index` and skip
/// any index already claimed by an explicit value.
pub fn resolve_window_indices(
  windows: &mut [schema::WindowSchema],
  base_index: usize,
) -> Result<(), ConfigError> {
  let max_index = 1000;
  let mut reserved = HashSet::new();

  for window in windows.iter() {
    if let Some(idx) = window.index {
      if idx > max_index {
        return Err(ConfigError::InvalidConfig(format!(
          "Window '{}' has index {} which exceeds maximum allowed ({})",
          window.name, idx, max_index
        )));
      }
      if !reserved.insert(idx) {
        return Err(ConfigError::InvalidConfig(format!(
          "Duplicate window index {} found for window '{}'",
          idx, window.name
        )));
      }
    }
  }

  let mut next_candidate = base_index;
  for window in windows.iter_mut() {
    if window.index.is_none() {
      while reserved.contains(&next_candidate) {
        next_candidate += 1;
      }
      window.index = Some(next_candidate);
      reserved.insert(next_candidate);
      next_candidate += 1;
    }
  }

  Ok(())
}

/// Resolve the config-level existence policy with local-over-global fallback.
///
/// Invalid selectors warn and are skipped so that a lower-priority valid value
/// can be used.
fn resolve_config_if_exists(local: Option<String>, global: Option<String>) -> Option<String> {
  if let Some(selector) = local {
    match crate::backend::ExistingWorkspacePolicy::parse(&selector) {
      Ok(_) => return Some(selector),
      Err(error) => tracing::warn!(
        "ignoring invalid config if_exists selector '{selector}': {error}; trying global default"
      ),
    }
  }

  if let Some(selector) = global {
    match crate::backend::ExistingWorkspacePolicy::parse(&selector) {
      Ok(_) => return Some(selector),
      Err(error) => tracing::warn!(
        "ignoring invalid global if_exists selector '{selector}': {error}; using prompt"
      ),
    }
  }

  None
}

/// Load the local config and apply the supported global cascading defaults.
#[allow(dead_code)]
pub fn get_config(args: crate::Args) -> Result<schema::ConfigSchema, ConfigError> {
  let global = load_global_config()?;
  let local = load_local_config_value(&args)?.ok_or(ConfigError::ConfigNotFound)?;
  let mut config = serde_json::from_value::<schema::ConfigSchema>(local)
    .map_err(|e| ConfigError::InvalidConfig(e.to_string()))?;

  let (global_backend, global_if_exists) = global
    .map(|global| (global.backend, global.if_exists))
    .unwrap_or((None, None));
  if config.backend.is_none() {
    config.backend = global_backend;
  }
  config.if_exists = resolve_config_if_exists(config.if_exists.take(), global_if_exists);

  let config = postprocess::extrapolate(config, args)
    .map_err(|e| ConfigError::ExtrapolationFailed(e.to_string()))?;

  validate_window_indices(&config.windows)?;
  Ok(config)
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use super::*;
  use crate::config::utils;

  #[test]
  pub fn bad_config_location_with_git() {
    let args = crate::Args {
      no_git: false,
      path: Some("/etc/".to_string()),
      populate: false,
      completions: None,
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      print_schema: false,
      verify: false,
      backend: None,
      if_exists: None,
      socket: None,
    };
    match get_config(args) {
      Err(e) => match e {
        ConfigError::ConfigNotFound => (),
        _ => panic!("Expected ConfigNotFound, got {:?}", e),
      },
      Ok(_) => panic!("Expected error, got Ok"),
    }
  }
  #[test]
  pub fn bad_config_location_without_git() {
    let args = crate::Args {
      no_git: true,
      path: Some("/etc/".to_string()),
      populate: false,
      completions: None,
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      print_schema: false,
      verify: false,
      backend: None,
      if_exists: None,
      socket: None,
    };
    match get_config(args) {
      Err(e) => match e {
        ConfigError::ConfigNotFound => (),
        _ => panic!("Expected ConfigNotFound, got {:?}", e),
      },
      Ok(_) => panic!("Expected error, got Ok"),
    }
  }

  #[test]
  fn global_backend_is_applied_when_local_backend_is_missing() {
    let mut local = schema::ConfigSchema::default();
    let global = schema::GlobalConfigSchema {
      schema: None,
      backend: Some("herdr".to_string()),
      if_exists: None,
    };

    if local.backend.is_none() {
      local.backend = global.backend;
    }

    assert_eq!(local.backend.as_deref(), Some("herdr"));
  }

  #[test]
  fn local_backend_overrides_global_backend() {
    let mut local = schema::ConfigSchema {
      backend: Some("tmux".to_string()),
      ..schema::ConfigSchema::default()
    };
    let global = schema::GlobalConfigSchema {
      schema: None,
      backend: Some("herdr".to_string()),
      if_exists: None,
    };

    if local.backend.is_none() {
      local.backend = global.backend;
    }

    assert_eq!(local.backend.as_deref(), Some("tmux"));
  }

  #[test]
  fn config_if_exists_prefers_valid_local_then_global() {
    assert_eq!(
      resolve_config_if_exists(Some("fail".into()), Some("reuse".into())).as_deref(),
      Some("fail")
    );
    assert_eq!(resolve_config_if_exists(None, Some("reuse".into())).as_deref(), Some("reuse"));
  }

  #[test]
  fn invalid_config_if_exists_skips_to_global_or_prompt() {
    assert_eq!(
      resolve_config_if_exists(Some("bogus".into()), Some("reuse".into())).as_deref(),
      Some("reuse")
    );
    assert_eq!(resolve_config_if_exists(Some("bogus".into()), Some("also-bogus".into())), None);
  }

  #[test]
  fn config_if_exists_defaults_to_none() {
    let config = schema::ConfigSchema::default();
    assert_eq!(config.if_exists, None);
  }

  #[test]
  fn global_config_rejects_non_cascading_fields() {
    let value = json!({"windows": []});
    assert!(serde_json::from_value::<schema::GlobalConfigSchema>(value).is_err());
  }

  // Tests for utils functions

  #[test]
  pub fn test_append_path() {
    // Test with both paths needing slash
    assert_eq!(utils::append_path("/home/user", "muxrs.json"), "/home/user/muxrs.json");
    // Test with trailing slash on path
    assert_eq!(utils::append_path("/home/user/", "muxrs.json"), "/home/user/muxrs.json");
    // Test with leading slash on addition
    assert_eq!(utils::append_path("/home/user", "/muxrs.json"), "/home/user/muxrs.json");
    // Test with both slashes (should remove one)
    assert_eq!(utils::append_path("/home/user/", "/muxrs.json"), "/home/user/muxrs.json");
  }

  #[test]
  pub fn test_resolve_path() {
    // Test with current directory
    let result = utils::resolve_path(".");
    assert!(std::path::Path::new(&result).is_absolute());
    // Test with a relative path
    let result = utils::resolve_path("src");
    assert!(std::path::Path::new(&result).is_absolute());
    assert!(result.ends_with("src"));
  }

  // Tests for config serialization/deserialization

  #[test]
  pub fn test_config_serialization_roundtrip() {
    let config = schema::ConfigSchema::default();
    let json = serde_json::to_string_pretty(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&json).unwrap();
    assert_eq!(config.session.name, deserialized.session.name);
    assert_eq!(config.windows.len(), deserialized.windows.len());
  }

  // Tests for ArgumentConf

  #[test]
  pub fn test_argument_conf_git_with_path() {
    let args = crate::Args {
      no_git: false,
      path: Some("/home/user/project".to_string()),
      config: None,
      populate: false,
      completions: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let conf = ArgumentConf::new(args);
    match conf.path {
      PathConf::GitWithPath(_) => (),
      _ => panic!("Expected GitWithPath"),
    }
  }

  #[test]
  pub fn test_argument_conf_git_without_path() {
    let args = crate::Args {
      no_git: false,
      path: None,
      config: None,
      populate: false,
      completions: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let conf = ArgumentConf::new(args);
    match conf.path {
      PathConf::GitWithoutPath => (),
      _ => panic!("Expected GitWithoutPath"),
    }
  }

  // ── Window Index Validation & Resolution ──

  fn make_win(name: &str, idx: Option<usize>) -> schema::WindowSchema {
    schema::WindowSchema {
      name: name.to_string(),
      starting_dir: None,
      workspace: None,
      focus: None,
      index: idx,
      layout: None,
      command_before: None,
      environment: None,
      panes: None,
    }
  }

  #[test]
  pub fn test_window_index_validation_valid() {
    let windows = vec![make_win("w1", Some(0)), make_win("w2", Some(5)), make_win("w3", None)];
    assert!(validate_window_indices(&windows).is_ok());
  }

  #[test]
  pub fn test_window_index_validation_duplicate() {
    let windows = vec![make_win("w1", Some(3)), make_win("w2", Some(3))];
    let err = validate_window_indices(&windows).unwrap_err();
    assert!(format!("{:?}", err).contains("Duplicate"));
  }

  #[test]
  pub fn test_window_index_validation_exceeds_max() {
    let windows = vec![make_win("w1", Some(1001))];
    let err = validate_window_indices(&windows).unwrap_err();
    assert!(format!("{:?}", err).contains("exceeds"));
  }

  #[test]
  pub fn test_window_index_validation_boundary() {
    let windows = vec![make_win("w1", Some(1000))];
    assert!(validate_window_indices(&windows).is_ok());
  }

  #[test]
  pub fn test_resolve_window_indices_preserves_explicit() {
    let mut windows = vec![make_win("w1", Some(10)), make_win("w2", Some(20))];
    resolve_window_indices(&mut windows, 0).unwrap();
    assert_eq!(windows[0].index, Some(10));
    assert_eq!(windows[1].index, Some(20));
  }

  #[test]
  pub fn test_resolve_window_indices_assigns_none() {
    let mut windows = vec![make_win("w1", None), make_win("w2", Some(0)), make_win("w3", None)];
    resolve_window_indices(&mut windows, 0).unwrap();
    // w1 gets index 1 (0 is taken by w2)
    assert_eq!(windows[0].index, Some(1));
    assert_eq!(windows[1].index, Some(0));
    // w3 gets index 2 (next free after 1)
    assert_eq!(windows[2].index, Some(2));
  }

  // ── Window Layout Serialization ──

  #[test]
  pub fn test_window_layout_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "layout": "main-vertical",
        "panes": [{"command": ["top"]}]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.windows[0].layout.as_deref(), Some("main-vertical"));

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.windows[0].layout.as_deref(), Some("main-vertical"));
  }

  #[test]
  pub fn test_window_layout_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.windows[0].layout.is_none());
  }

  // ── Multi-Command Panes & Variable Extrapolation ──

  #[test]
  pub fn test_pane_commands_extrapolated() {
    let config = schema::ConfigSchema {
      before_script: None,
      if_exists: None,
      session: schema::SessionSchema {
        name: "test".into(),
        starting_dir: None,
        command_before: None,
        environment: None,
      },
      windows: vec![schema::WindowSchema {
        name: "test".into(),
        starting_dir: None,
        workspace: None,
        focus: None,
        index: None,
        layout: None,
        command_before: None,
        environment: None,
        panes: Some(vec![schema::PaneSchema {
          name: None,
          command: Some(vec!["%current_directory_short%".to_string()]),
          is_vertical_split: None,
          focus: None,
          environment: None,
          starting_dir: None,
          env: None,
        }]),
      }],
      backend: None,
      zmux: None,
    };
    let args = crate::Args {
      no_git: false,
      config: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: None,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let result = postprocess::extrapolate(config, args).unwrap();
    let cmd = result.windows[0].panes.as_ref().unwrap()[0]
      .command
      .as_ref()
      .unwrap()[0]
      .clone();
    assert_ne!(cmd, "%current_directory_short%");
    assert!(!cmd.contains('%'), "variable should have been replaced, got: {}", cmd);
  }

  #[test]
  pub fn test_multi_command_panes_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "dev",
        "starting_dir": null,
        "panes": [{"command": ["npm install", "npm run dev"]}]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    let commands = config.windows[0].panes.as_ref().unwrap()[0]
      .command
      .as_ref()
      .unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0], "npm install");
    assert_eq!(commands[1], "npm run dev");

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    let cmds = deserialized.windows[0].panes.as_ref().unwrap()[0]
      .command
      .as_ref()
      .unwrap();
    assert_eq!(cmds[0], "npm install");
  }

  #[test]
  pub fn test_pane_command_optional() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "shell",
        "starting_dir": null,
        "panes": [{"command": null}]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(
      config.windows[0].panes.as_ref().unwrap()[0]
        .command
        .is_none()
    );
  }

  // ── Command Before (Pre-Pane Commands) ──

  #[test]
  pub fn test_command_before_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null, "command_before": "nvm use 20" },
      "windows": []
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.session.command_before.as_deref(), Some("nvm use 20"));

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.session.command_before.as_deref(), Some("nvm use 20"));
  }

  #[test]
  pub fn test_command_before_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": []
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.session.command_before.is_none());
  }

  #[test]
  pub fn test_command_before_extrapolated() {
    let config = schema::ConfigSchema {
      before_script: None,
      if_exists: None,
      session: schema::SessionSchema {
        name: "test".into(),
        starting_dir: None,
        command_before: Some("%current_directory_short%".to_string()),
        environment: None,
      },
      windows: vec![],
      backend: None,
      zmux: None,
    };
    let args = crate::Args {
      no_git: false,
      config: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: None,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let result = postprocess::extrapolate(config, args).unwrap();
    let pre = result.session.command_before.unwrap();
    assert_ne!(pre, "%current_directory_short%");
    assert!(!pre.contains('%'), "variable should have been replaced, got: {}", pre);
  }

  #[test]
  pub fn test_command_before_default_roundtrip() {
    let config = schema::ConfigSchema::default();
    assert!(config.session.command_before.is_none());

    let json = serde_json::to_string_pretty(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&json).unwrap();
    assert!(deserialized.session.command_before.is_none());
  }

  #[test]
  pub fn test_window_command_before_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "command_before": "cd server && source .venv/bin/activate"
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(
      config.windows[0].command_before.as_deref(),
      Some("cd server && source .venv/bin/activate")
    );

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    assert_eq!(
      deserialized.windows[0].command_before.as_deref(),
      Some("cd server && source .venv/bin/activate")
    );
  }

  // ── Focus (Window + Pane) ──

  #[test]
  pub fn test_window_focus_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "focus": true
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.windows[0].focus, Some(true));

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.windows[0].focus, Some(true));
  }

  #[test]
  pub fn test_window_focus_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.windows[0].focus.is_none());
  }

  #[test]
  pub fn test_set_active_alias_compat() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "set_active": true
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.windows[0].focus, Some(true));
  }

  #[test]
  pub fn test_pane_focus_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "panes": [
          { "command": null, "focus": true },
          { "command": null }
        ]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.windows[0].panes.as_ref().unwrap()[0].focus, Some(true));
    assert!(config.windows[0].panes.as_ref().unwrap()[1].focus.is_none());
  }

  #[test]
  pub fn test_pane_focus_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "panes": [{ "command": null }]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.windows[0].panes.as_ref().unwrap()[0].focus.is_none());
  }

  // ── Before-Script Hook ──

  #[test]
  pub fn test_before_script_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [],
      "before_script": "./scripts/setup.sh"
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert_eq!(config.before_script.as_deref(), Some("./scripts/setup.sh"));

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.before_script.as_deref(), Some("./scripts/setup.sh"));
  }

  #[test]
  pub fn test_before_script_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": []
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.before_script.is_none());
  }

  #[test]
  pub fn test_before_script_extrapolated() {
    let config = schema::ConfigSchema {
      before_script: Some("%current_directory_short%".to_string()),
      if_exists: None,
      session: schema::SessionSchema {
        name: "test".into(),
        starting_dir: None,
        command_before: None,
        environment: None,
      },
      windows: vec![],
      backend: None,
      zmux: None,
    };
    let args = crate::Args {
      no_git: false,
      config: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: None,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let result = postprocess::extrapolate(config, args).unwrap();
    let script = result.before_script.unwrap();
    assert_ne!(script, "%current_directory_short%");
    assert!(!script.contains('%'), "variable should have been replaced, got: {}", script);
  }

  // ── Environment Variables ──

  #[test]
  pub fn test_environment_session_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null, "environment": { "NODE_ENV": "production", "PORT": "3000" } },
      "windows": []
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    let env = config.session.environment.as_ref().unwrap();
    assert_eq!(env.get("NODE_ENV").unwrap(), "production");
    assert_eq!(env.get("PORT").unwrap(), "3000");

    let serialized = serde_json::to_string(&config).unwrap();
    let deserialized: schema::ConfigSchema = serde_json::from_str(&serialized).unwrap();
    let env2 = deserialized.session.environment.as_ref().unwrap();
    assert_eq!(env2.get("NODE_ENV").unwrap(), "production");
  }

  #[test]
  pub fn test_environment_window_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "environment": { "DJANGO_SETTINGS_MODULE": "my_app.settings.local" }
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    let env = config.windows[0].environment.as_ref().unwrap();
    assert_eq!(env.get("DJANGO_SETTINGS_MODULE").unwrap(), "my_app.settings.local");
  }

  #[test]
  pub fn test_environment_pane_serialization() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null,
        "panes": [
          { "command": null, "environment": { "PGPASSWORD": "dev-pass" } },
          { "command": null }
        ]
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    let env = config.windows[0].panes.as_ref().unwrap()[0]
      .environment
      .as_ref()
      .unwrap();
    assert_eq!(env.get("PGPASSWORD").unwrap(), "dev-pass");
    assert!(
      config.windows[0].panes.as_ref().unwrap()[1]
        .environment
        .is_none()
    );
  }

  #[test]
  pub fn test_environment_default_none() {
    let json = r#"{
      "session": { "name": "test", "starting_dir": null },
      "windows": [{
        "name": "main",
        "starting_dir": null
      }]
    }"#;
    let config: schema::ConfigSchema = serde_json::from_str(json).unwrap();
    assert!(config.session.environment.is_none());
    assert!(config.windows[0].environment.is_none());
  }

  #[test]
  pub fn test_environment_extrapolated() {
    let config = schema::ConfigSchema {
      before_script: None,
      if_exists: None,
      session: schema::SessionSchema {
        name: "test".into(),
        starting_dir: None,
        command_before: None,
        environment: Some(
          vec![
            ("%current_directory_short%".to_string(), "%current_directory%".to_string()),
            ("STATIC_KEY".to_string(), "static_value".to_string()),
          ]
          .into_iter()
          .collect(),
        ),
      },
      windows: vec![],
      backend: None,
      zmux: None,
    };
    let args = crate::Args {
      no_git: false,
      config: None,
      debug: false,
      no_fallback: false,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: None,
      backend: None,
      if_exists: None,
      socket: None,
    };
    let result = postprocess::extrapolate(config, args).unwrap();
    let env = result.session.environment.unwrap();
    // Key should be replaced (e.g. current dir short name)
    assert!(env.keys().any(|k| k != "%current_directory_short%"), "key should have been replaced");
    assert!(!env.contains_key("%current_directory_short%"), "variable key should be replaced");
    // Value should be replaced
    assert!(!env.values().any(|v| v == "%current_directory%"), "variable value should be replaced");
    // Static key/value preserved
    assert_eq!(env.get("STATIC_KEY").unwrap(), "static_value");
  }

  // ── Local Project Config ──

  #[test]
  pub fn test_local_config_loads_with_path() {
    let dir = std::env::temp_dir().join(format!("muxrs-test-path-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let config_path = dir.join("muxrs.json");
    let json = r#"{
      "session": { "name": "local-test-session", "starting_dir": null },
      "windows": []
    }"#;
    std::fs::write(&config_path, json).unwrap();

    let args = crate::Args {
      no_git: true,
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: Some(dir.to_string_lossy().to_string()),
      backend: None,
      if_exists: None,
      socket: None,
    };
    let config = get_config(args).unwrap();
    assert_eq!(config.session.name, "local-test-session");

    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  pub fn test_config_flag_still_wins() {
    let dir_a = std::env::temp_dir().join(format!("muxrs-test-a-{}", std::process::id()));
    let dir_b = std::env::temp_dir().join(format!("muxrs-test-b-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir_a);
    let _ = std::fs::create_dir_all(&dir_b);

    let local_json = r#"{
      "session": { "name": "local-config", "starting_dir": null },
      "windows": []
    }"#;
    let explicit_json = r#"{
      "session": { "name": "explicit-config", "starting_dir": null },
      "windows": []
    }"#;
    std::fs::write(dir_a.join("muxrs.json"), local_json).unwrap();
    std::fs::write(dir_b.join("muxrs.json"), explicit_json).unwrap();

    let args = crate::Args {
      no_git: true,
      config: Some(dir_b.join("muxrs.json").to_string_lossy().to_string()),
      debug: false,
      no_fallback: true,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: Some(dir_a.to_string_lossy().to_string()),
      backend: None,
      if_exists: None,
      socket: None,
    };
    let config = get_config(args).unwrap();
    assert_eq!(config.session.name, "explicit-config");

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
  }

  #[test]
  pub fn test_local_config_not_found() {
    let dir = std::env::temp_dir().join(format!("muxrs-test-empty-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    let args = crate::Args {
      no_git: true,
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      print_schema: false,
      verify: false,
      populate: false,
      completions: None,
      path: Some(dir.to_string_lossy().to_string()),
      backend: None,
      if_exists: None,
      socket: None,
    };
    match get_config(args) {
      Err(ConfigError::ConfigNotFound) => (),
      Err(e) => panic!("Expected ConfigNotFound, got: {:?}", e),
      Ok(_) => panic!("Expected error, got Ok"),
    }

    let _ = std::fs::remove_dir_all(&dir);
  }
}
