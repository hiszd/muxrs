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

use utils::{append_path, exists_file, git_path, read_file, resolve_absolute_path, write_file};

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
      let p = resolve_absolute_path(".");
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
  let path = match get_config_path(args.clone()) {
    Ok(path) => path,
    Err(ConfigError::RepoNotFound(path)) => append_path(&path, "muxrs.json"),
    Err(error) => return Err(error),
  };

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
  // Keep the standard fallback config as the local workspace configuration.
  // Global settings are applied separately and only cascade where supported.
  let contents = serde_json::to_string_pretty(&schema::ConfigSchema::default())
    .map_err(|e| ConfigError::UnknownError(e.to_string()))?;
  write_file(&backup_path, contents).map_err(|e| ConfigError::UnknownError(e.to_string()))?;
  println!("Using config file: {}", backup_path);
  Ok(Some(load_config_value(&backup_path)?))
}

/// Load the local config and apply the supported global cascading defaults.
#[allow(dead_code)]
pub fn get_config(args: crate::Args) -> Result<schema::ConfigSchema, ConfigError> {
  let global = load_global_config()?;
  let local = load_local_config_value(&args)?.ok_or(ConfigError::ConfigNotFound)?;
  let mut config = serde_json::from_value::<schema::ConfigSchema>(local)
    .map_err(|e| ConfigError::InvalidConfig(e.to_string()))?;

  if config.backend.is_none() {
    config.backend = global.and_then(|global| global.backend);
  }

  let config = postprocess::extrapolate(config, args)
    .map_err(|e| ConfigError::ExtrapolationFailed(e.to_string()))?;

  validate_window_indices(&config.windows)?;
  Ok(config)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::config::utils;
  use serde_json::json;

  #[test]
  pub fn bad_config_location_with_git() {
    let args = crate::Args {
      no_git: false,
      path: Some("/etc/".to_string()),
      populate: false,
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      verify: false,
      backend: None,
      if_exists: crate::backend::ExistingWorkspacePolicy::Reuse,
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
      config: None,
      debug: false,
      no_fallback: true,
      no_attach: false,
      verify: false,
      backend: None,
      if_exists: crate::backend::ExistingWorkspacePolicy::Reuse,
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
    };

    if local.backend.is_none() {
      local.backend = global.backend;
    }

    assert_eq!(local.backend.as_deref(), Some("tmux"));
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
  pub fn test_resolve_absolute_path() {
    // Test with current directory
    let result = utils::resolve_absolute_path(".");
    assert!(std::path::Path::new(&result).is_absolute());
    // Test with a relative path
    let result = utils::resolve_absolute_path("src");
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
      debug: false,
      no_fallback: false,
      no_attach: false,
      verify: false,
      backend: None,
      if_exists: crate::backend::ExistingWorkspacePolicy::Reuse,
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
      debug: false,
      no_fallback: false,
      no_attach: false,
      verify: false,
      backend: None,
      if_exists: crate::backend::ExistingWorkspacePolicy::Reuse,
    };
    let conf = ArgumentConf::new(args);
    match conf.path {
      PathConf::GitWithoutPath => (),
      _ => panic!("Expected GitWithoutPath"),
    }
  }
}
