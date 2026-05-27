//! # Config Post-Processing Module
//!
//! This module handles variable extrapolation in muxrs configuration files.
//! Variables like `%current_directory%` and `%selected_directory%` are
//! replaced with their actual values at runtime.
//!
//! ## Supported Variables
//!
//! | Variable | Description |
//! |----------|-------------|
//! | `%current_directory%` | Current working directory |
//! | `%current_directory_short%` | Basename of current directory |
//! | `%selected_directory%` | Path from CLI argument or current directory |
//! | `%selected_directory_short%` | Basename of selected directory |
//!
//! ## Usage
//!
//! The `extrapolate` function processes a `ConfigSchema` and replaces
//! all variable references with their actual values based on the provided arguments.

use std::collections::HashMap;

use regex::Regex;

use super::schema::{
  ConfigSchema,
  PaneSchema,
  SessionSchema,
  WindowSchema,
};

#[allow(dead_code)]
#[derive(Clone, Debug)]
struct Capture {
  pub cap: String,
  pub start: usize,
  pub end: usize,
}

#[allow(dead_code)]
#[derive(thiserror::Error, Debug)]
pub enum ExtrapolationError {
  #[error("No path specified: {0}")]
  NoPath(String),
  #[error("Invalid replacement: {0}")]
  InvalidReplacement(String),
  #[error("Unknown Error: {0}")]
  UnknownError(String),
}

/// Sanitizes a name for use as a tmux session/window identifier.
///
/// Tmux target format is `session:window.pane`, so special characters
/// like `.` can cause parsing ambiguity. This function replaces
/// problematic characters with `_`.
///
/// # Arguments
/// * `name` - The raw name to sanitize
///
/// # Returns
/// A sanitized name safe for tmux targets.
fn sanitize_name(name: &str) -> String {
  name
    .chars()
    .map(|c| match c {
      '.' | '/' | '\\' | ' ' => '_', // Replace problematic chars with _
      _ => c,
    })
    .collect()
}

/// Processes environment variable mappings, running both keys and values through variable substitution.
///
/// # Arguments
/// * `env_vars` - Optional HashMap of environment variables to process
/// * `args` - Command-line arguments (used for path resolution)
///
/// # Returns
/// An optional processed HashMap with all variables replaced, or an error.
fn process_env_vars(
  env_vars: Option<HashMap<String, String>>,
  args: crate::Args,
) -> Result<Option<HashMap<String, String>>, ExtrapolationError> {
  match env_vars {
    Some(map) => {
      let mut processed = HashMap::new();
      for (key, value) in map {
        let processed_key = process(key, args.clone())?;
        let processed_value = process(value, args.clone())?;
        processed.insert(processed_key, processed_value);
      }
      Ok(Some(processed))
    }
    None => Ok(None),
  }
}

/// Processes a configuration and replaces all variable references with actual values.
///
/// # Arguments
/// * `config` - The configuration schema to process
/// * `args` - Command-line arguments (used for path resolution)
///
/// # Returns
/// A new `ConfigSchema` with all variables replaced, or an error.
pub fn extrapolate(
  config: ConfigSchema,
  args: crate::Args,
) -> Result<ConfigSchema, ExtrapolationError> {
  Ok(ConfigSchema {
    before_script: config
      .before_script
      .clone()
      .map(|s| process(s, args.clone()))
      .transpose()?,
    session: SessionSchema {
      name: sanitize_name(&process(config.session.name.clone(), args.clone())?),
      starting_dir: {
        config
          .session
          .starting_dir
          .clone()
          .map(|s| process(s, args.clone()).map(|p| super::utils::resolve_path(&p)))
          .transpose()?
      },
      command_before: config
        .session
        .command_before
        .clone()
        .map(|s| process(s, args.clone()))
        .transpose()?,
      environment: process_env_vars(config.session.environment.clone(), args.clone())?,
    },
    windows: {
      config
        .windows
        .iter()
        .map(|w| {
          Ok(WindowSchema {
            name: sanitize_name(&process(w.name.clone(), args.clone())?),
            starting_dir: {
              w.starting_dir
                .as_ref()
                .map(|s| {
                  process(s.to_string(), args.clone()).map(|p| super::utils::resolve_path(&p))
                })
                .transpose()?
            },
            focus: w.focus,
            index: w.index,
            layout: w.layout.clone(),
            command_before: w
              .command_before
              .as_ref()
              .map(|s| process(s.to_string(), args.clone()))
              .transpose()?,
            environment: process_env_vars(w.environment.clone(), args.clone())?,
            panes: w
              .panes
              .as_ref()
              .map(|panes| {
                panes
                  .iter()
                  .map(|p| {
                    let command = p
                      .command
                      .as_ref()
                      .map(|cmds| {
                        cmds
                          .iter()
                          .map(|cmd| process(cmd.clone(), args.clone()))
                          .collect::<Result<Vec<_>, _>>()
                      })
                      .transpose()?;
                    Ok(PaneSchema {
                      command,
                      is_vertical_split: p.is_vertical_split,
                      focus: p.focus,
                      environment: process_env_vars(p.environment.clone(), args.clone())?,
                    })
                  })
                  .collect::<Result<Vec<_>, _>>()
              })
              .transpose()?,
          })
        })
        .collect::<Result<Vec<WindowSchema>, ExtrapolationError>>()?
    },
  })
}

fn process(s: String, args: crate::Args) -> Result<String, ExtrapolationError> {
  tracing::info!("processing: {:?}", &s);
  match find(s.clone()) {
    Some(c) => {
      let mut buf = s;
      for i in c {
        buf = replace(buf, i, args.clone())?;
      }
      tracing::info!("processed: {}", buf);
      Ok(buf.to_string())
    }
    None => Ok(s),
  }
}

/// Finds all variable references (text surrounded by %) in a string.
///
/// # Arguments
/// * `s` - The string to search for variable references
///
/// # Returns
/// A vector of `Capture` structs representing each variable reference, or None if no variables found.
fn find(s: String) -> Option<Vec<Capture>> {
  // create a new regex that will test to see if there is any characters surrounded by % and
  // capture them for replacement
  tracing::info!("finding: {:?}", s);
  match Regex::new(r"(%[^%]+%)") {
    Ok(re) => {
      let results: Vec<Capture> = re
        .captures_iter(&s)
        .flat_map(|c| {
          c.iter()
            .enumerate()
            .skip(1) // skip index 0 (the full match)
            .filter_map(|(_, m)| {
              m.map(|n| Capture {
                cap: n.as_str().to_string(),
                start: n.start(),
                end: n.end(),
              })
            })
            .collect::<Vec<_>>()
        })
        .collect();
      if results.is_empty() {
        None
      } else {
        Some(results)
      }
    }
    Err(_) => None, // Regex should always compile since it's a constant string
  }
}

fn replace(rp: String, c: Capture, args: crate::Args) -> Result<String, ExtrapolationError> {
  tracing::info!("replacing: {}, capture: {:?}", rp, c);
  match get_replacement(c.cap.clone(), args.clone()) {
    Ok(s) => Ok(rp.split(&c.cap).collect::<Vec<&str>>().join(&s)),
    Err(e) => Err(e),
  }
}

fn get_replacement(s: String, args: crate::Args) -> Result<String, ExtrapolationError> {
  match s.as_str() {
    "%current_directory%" => match std::env::current_dir() {
      Ok(d) => Ok(d.to_string_lossy().to_string()),
      Err(e) => Err(ExtrapolationError::UnknownError(e.to_string())),
    },
    "%current_directory_short%" => {
      let cdir = std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .to_string();
      let v: Vec<&str> = cdir.split("/").collect();
      Ok(v.last().unwrap().to_string())
    }
    "%selected_directory%" => match args.path {
      Some(s) => Ok(s),
      None => match get_replacement("%current_directory%".to_string(), args) {
        Ok(s) => Ok(s),
        Err(e) => Err(e),
      },
    },
    "%selected_directory_short%" => match args.path {
      Some(s) => {
        let v: Vec<&str> = s.split("/").collect();
        let raw_name = if s.ends_with("/") {
          v.get(v.len() - 2).unwrap().to_string()
        } else {
          v.last().unwrap().to_string()
        };
        Ok(raw_name)
      }
      None => match get_replacement("%current_directory_short%".to_string(), args) {
        Ok(s) => Ok(s),
        Err(e) => Err(e),
      },
    },
    _ => Err(ExtrapolationError::InvalidReplacement(s.clone())),
  }
}
