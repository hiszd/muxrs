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
//! | `%project_hash%` | Stable SHA-256 hash of the canonical project root |
//! | `%project_hash_short%` | First 12 characters of the project hash |
//!
//! ## Usage
//!
//! The `extrapolate` function processes a `ConfigSchema` and replaces
//! all variable references with their actual values based on the provided arguments.

use std::collections::{
  BTreeMap,
  HashMap,
};

use regex::Regex;
use sha2::{
  Digest,
  Sha256,
};

use super::schema::{
  ConfigSchema,
  PaneSchema,
  SessionSchema,
  WindowSchema,
  ZmuxConfigSchema,
  ZmuxWorkspaceSchema,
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

/// Sanitizes a name for use as a backend session/window/pane identifier.
///
/// Tmux target format is `session:window.pane` and zmux rejects `:` in names,
/// so special characters like `.` and `:` can cause parsing ambiguity. This
/// function replaces problematic characters with `_`.
///
/// # Arguments
/// * `name` - The raw name to sanitize
///
/// # Returns
/// A sanitized name safe for backend targets.
fn sanitize_name(name: &str) -> String {
  name
    .chars()
    .map(|c| match c {
      ':' | '.' | '/' | '\\' | ' ' => '_', // Replace problematic chars with _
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
            workspace: w
              .workspace
              .as_ref()
              .map(|name| {
                process(name.clone(), args.clone()).map(|processed| sanitize_name(&processed))
              })
              .transpose()?,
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
                    let starting_dir = p
                      .starting_dir
                      .as_ref()
                      .map(|s| process(s.clone(), args.clone()))
                      .transpose()?;
                    let env = p
                      .env
                      .as_ref()
                      .map(|env| {
                        env
                          .iter()
                          .map(|(key, value)| {
                            Ok((key.clone(), process(value.clone(), args.clone())?))
                          })
                          .collect::<Result<BTreeMap<_, _>, ExtrapolationError>>()
                      })
                      .transpose()?;
                    Ok(PaneSchema {
                      name: p
                        .name
                        .as_ref()
                        .map(|name| {
                          process(name.clone(), args.clone())
                            .map(|processed| sanitize_name(&processed))
                        })
                        .transpose()?,
                      command,
                      is_vertical_split: p.is_vertical_split,
                      starting_dir,
                      env,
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
    backend: config.backend.clone(),
    if_exists: config.if_exists.clone(),
    zmux: config
      .zmux
      .as_ref()
      .map(|zmux| {
        Ok::<_, ExtrapolationError>(ZmuxConfigSchema {
          workspaces: zmux
            .workspaces
            .iter()
            .map(|w| {
              Ok::<_, ExtrapolationError>(ZmuxWorkspaceSchema {
                name: sanitize_name(&process(w.name.clone(), args.clone())?),
                starting_dir: w
                  .starting_dir
                  .as_ref()
                  .map(|s| process(s.clone(), args.clone()).map(|p| super::utils::resolve_path(&p)))
                  .transpose()?,
                set_active: w.set_active,
              })
            })
            .collect::<Result<Vec<_>, _>>()?,
        })
      })
      .transpose()?,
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
      let captures: Vec<Capture> = re
        .captures_iter(&s)
        .filter_map(|matches| matches.get(1))
        .map(|capture| Capture {
          cap: capture.as_str().to_string(),
          start: capture.start(),
          end: capture.end(),
        })
        .collect();
      (!captures.is_empty()).then_some(captures)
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

fn project_root(args: &crate::Args) -> Result<String, ExtrapolationError> {
  let selected = args.path.as_deref().unwrap_or(".");
  let root = if args.no_git {
    std::path::PathBuf::from(selected)
  } else {
    match super::utils::git_path(selected) {
      Ok(path) => std::path::PathBuf::from(path),
      Err(_) => std::path::PathBuf::from(selected),
    }
  };
  let canonical = std::fs::canonicalize(&root).unwrap_or(root);
  Ok(canonical.to_string_lossy().into_owned())
}

fn project_hash(args: &crate::Args) -> Result<String, ExtrapolationError> {
  let root = project_root(args)?;
  let digest = Sha256::digest(root.as_bytes());
  Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn get_replacement(s: String, args: crate::Args) -> Result<String, ExtrapolationError> {
  match s.as_str() {
    "%current_directory%" => match std::env::current_dir() {
      Ok(d) => Ok(d.to_string_lossy().into_owned()),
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
    "%project_hash%" => project_hash(&args),
    "%project_hash_short%" => Ok(project_hash(&args)?.chars().take(12).collect()),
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

#[cfg(test)]
mod tests {
  use std::collections::BTreeMap;

  use super::*;

  fn args(path: &str) -> crate::Args {
    crate::Args {
      config: None,
      no_git: true,
      debug: false,
      no_fallback: true,
      no_attach: true,
      verify: false,
      populate: false,
      backend: None,
      if_exists: None,
      completions: None,
      print_schema: false,
      path: Some(path.to_string()),
      socket: None,
    }
  }

  #[test]
  fn project_hash_is_stable_and_short_hash_is_a_prefix() {
    let first = project_hash(&args("/tmp")).unwrap();
    let second = project_hash(&args("/tmp")).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.len(), 64);
    assert_eq!(
      get_replacement("%project_hash_short%".to_string(), args("/tmp")).unwrap(),
      first[..12]
    );
  }

  #[test]
  fn multiple_variables_are_extrapolated() {
    let config = ConfigSchema {
      before_script: None,
      if_exists: None,
      session: SessionSchema {
        name: "%selected_directory_short%-%project_hash_short%".to_string(),
        starting_dir: Some("%selected_directory%".to_string()),
        command_before: None,
        environment: None,
      },
      windows: Vec::new(),
      backend: None,
      zmux: None,
    };
    let processed = extrapolate(config, args("/tmp")).unwrap();
    assert_eq!(processed.session.starting_dir.as_deref(), Some("/tmp"));
    assert!(!processed.session.name.contains('%'));
    assert!(processed.session.name.starts_with("tmp-"));
  }

  #[test]
  fn pane_fields_are_extrapolated() {
    let mut env = BTreeMap::new();
    env.insert("PROJECT_DIR".to_string(), "%selected_directory%".to_string());
    let config = ConfigSchema {
      before_script: None,
      if_exists: None,
      session: SessionSchema {
        name: "project".to_string(),
        starting_dir: Some("/tmp".to_string()),
        command_before: None,
        environment: None,
      },
      windows: vec![WindowSchema {
        name: "tests".to_string(),
        starting_dir: None,
        workspace: None,
        focus: None,
        index: None,
        layout: None,
        command_before: None,
        environment: None,
        panes: Some(vec![PaneSchema {
          name: None,
          command: Some(vec!["cd %selected_directory%".to_string()]),
          is_vertical_split: None,
          starting_dir: Some("%selected_directory%/tests".to_string()),
          env: Some(env),
          focus: None,
          environment: None,
        }]),
      }],
      backend: None,
      zmux: None,
    };

    let processed = extrapolate(config, args("/tmp/project")).unwrap();
    let pane = &processed.windows[0].panes.as_ref().unwrap()[0];
    assert_eq!(pane.command.as_deref(), Some(&["cd /tmp/project".to_string()][..]));
    assert_eq!(pane.starting_dir.as_deref(), Some("/tmp/project/tests"));
    assert_eq!(pane.env.as_ref().unwrap()["PROJECT_DIR"], "/tmp/project");
  }

  #[test]
  fn zmux_fields_are_extrapolated_and_sanitized() {
    let config = ConfigSchema {
      before_script: None,
      if_exists: None,
      session: SessionSchema {
        name: "project".to_string(),
        starting_dir: Some("/tmp".to_string()),
        command_before: None,
        environment: None,
      },
      windows: vec![WindowSchema {
        name: "tests".to_string(),
        starting_dir: None,
        workspace: Some("my.ws".to_string()),
        focus: None,
        index: None,
        layout: None,
        command_before: None,
        environment: None,
        panes: None,
      }],
      backend: Some("zmux".to_string()),
      zmux: Some(ZmuxConfigSchema {
        workspaces: vec![ZmuxWorkspaceSchema {
          name: "my.ws".to_string(),
          starting_dir: Some("%selected_directory%/work".to_string()),
          set_active: Some(true),
        }],
      }),
    };
    let processed = extrapolate(config, args("/tmp/project")).unwrap();
    let workspace = &processed.zmux.as_ref().unwrap().workspaces[0];
    assert_eq!(workspace.name, "my_ws");
    assert_eq!(workspace.starting_dir.as_deref(), Some("/tmp/project/work"));
    assert_eq!(workspace.set_active, Some(true));
    assert_eq!(processed.windows[0].workspace.as_deref(), Some("my_ws"));
  }
}
