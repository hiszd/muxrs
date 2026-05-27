//! # muxrs - Main Entry Point
//!
//! This is the main entry point for muxrs, a tmux session manager written in Rust.
//! It handles command-line argument parsing, configuration loading, and tmux session creation.
//!
//! ## Usage Flow
//!
//! 1. Parse command-line arguments via `Args` struct
//! 2. Load configuration from muxrs.json (from git root, specified path, or XDG config)
//! 3. Create tmux session with configured windows and panes
//! 4. Execute startup commands in each pane
//! 5. Optionally attach to the created session

use clap::{
  CommandFactory,
  Parser,
};
pub mod config;
pub mod tmux;

use config::utils::resolve_path;

pub const ABOUT: &str = r#"
muxrs quickly launches and configures complex, reproducible tmux development environments.
It reads muxrs.json from the git root or XDG_CONFIG_HOME directory and creates a new tmux session
with custom windows, panes, directories, and startup commands, much like tmuxinator.
"#;

// NOTE: The proper usage of arguments is the following:
// If "git "is specified it will either look within the path specified for a git repo, or look within
// the current working directory for a git repo.
// If "git" or "path" is specified and "config" is ALSO specified it will determine the working path from
// the "path" arg, maybe finding the base git directory if "git" is also specified but use the config from the "config" arg
/// Command-line arguments for muxrs.
///
/// These arguments control how muxrs finds and uses the configuration file,
/// whether to use git mode, and what actions to perform.
#[derive(Parser, Clone)]
#[command(next_line_help = true)]
#[command(version, about, long_about = ABOUT)]
pub struct Args {
  /// Path to a specific configuration file (muxrs.json).
  ///
  /// If specified, this file will be used directly instead of searching
  /// for one in the git root or current directory.
  #[arg(short, long)]
  pub config: Option<String>,

  /// Disable git mode (default: git mode is enabled).
  ///
  /// When git mode is enabled (default), muxrs will look for the git
  /// repository root to find the muxrs.json config file.
  /// Use this flag to disable git integration.
  // TODO: change this flag so that git is assumed by default
  #[arg(short = 'g', long)]
  pub no_git: bool,

  /// Enable debug logging (shows INFO-level messages).
  #[arg(short, long)]
  pub debug: bool,

  /// Disable fallback to the default config in XDG_CONFIG_HOME.
  ///
  /// By default, if no config file is found, muxrs will fall back
  /// to `~/.config/muxrs/muxrs.json`. Use this flag to disable that behavior.
  #[arg(short = 'f', long)]
  pub no_fallback: bool,

  /// Don't attach to the tmux session after creation.
  #[arg(short = 'a', long)]
  pub no_attach: bool,

  /// Verify config file validity without creating a session.
  ///
  /// Parses and validates the configuration file, then exits.
  /// Useful for testing config files before using them.
  #[arg(short, long)]
  pub verify: bool,

  /// Populate a config file with default values.
  ///
  /// Creates a new muxrs.json at the specified path with default values.
  /// Must be used with `--config` to specify the output path.
  #[arg(short, long)]
  pub populate: bool,

  /// Generate shell completions and exit.
  ///
  /// Supported shells: bash, zsh, fish.
  /// Prints the completion script to stdout for easy sourcing:
  /// `source <(muxrs --completions bash)`
  #[arg(long)]
  pub completions: Option<String>,

  /// Print the JSON Schema for muxrs.json and exit.
  ///
  /// Useful for IDE autocompletion and validation.
  /// Save the output to use with `$schema` in your config:
  /// `muxrs --print-schema > muxrs-schema.json`
  #[arg(long)]
  pub print_schema: bool,

  /// Working directory path.
  ///
  /// Specifies the directory to use for config file resolution.
  /// Can be relative or absolute. If git mode is enabled,
  /// muxrs will look for the git root starting from this path.
  #[arg(value_name = "PATH")]
  pub path: Option<String>,
}

fn main() {
  let args = {
    let mut a = Args::parse();
    if a.path.is_some() {
      a.path = resolve_path(a.path.as_ref().unwrap().as_str()).into();
    }
    a
  };

  if let Some(shell) = &args.completions {
    let mut cmd = Args::command();
    let shell_var = match shell.as_str() {
      "bash" => clap_complete::Shell::Bash,
      "zsh" => clap_complete::Shell::Zsh,
      "fish" => clap_complete::Shell::Fish,
      _ => {
        eprintln!("Unknown shell: {}. Supported: bash, zsh, fish", shell);
        return;
      }
    };
    clap_complete::generate(shell_var, &mut cmd, "muxrs", &mut std::io::stdout());
    return;
  }

  if args.print_schema {
    let schema = schemars::schema_for!(config::schema::ConfigSchema);
    let json = serde_json::to_string_pretty(&schema).unwrap();
    println!("{}", json);
    return;
  }

  if args.debug {
    tracing_subscriber::fmt()
      .with_env_filter(tracing_subscriber::EnvFilter::new("INFO"))
      .init();
  } else {
    tracing_subscriber::fmt()
      .with_env_filter(tracing_subscriber::EnvFilter::new("ERROR"))
      .init();
  }

  if args.verify {
    match config::get_config(args.clone()) {
      Ok(_) => {
        println!("Config is valid");
        return;
      }
      Err(e) => {
        println!("Invalid config: {:?}", e.to_string());
        return;
      }
    };
  }

  // NOTE: This populates a new config file at the specified config location with the default values
  if args.populate {
    if args.config.is_none() {
      println!("Please specify a config file");
      return;
    }
    let config = config::schema::ConfigSchema::default();
    let json = serde_json::to_string_pretty(&config).unwrap();
    match config::utils::write_file(&args.config.unwrap(), json) {
      Ok(_) => {
        println!("Config file populated");
        return;
      }
      Err(e) => {
        tracing::error!("Failed to create config file: {}", e.to_string());
        return;
      }
    }
  }

  // NOTE: Step 1: Get the config
  let mut config = match config::get_config(args.clone()) {
    Ok(c) => c,
    Err(e) => {
      tracing::error!("{:?}", e.to_string());
      return;
    }
  };

  let windows = tmux::query::get_windows(&config.session);
  tracing::info!("{:?}", windows);

  // NOTE: Step 2: Ensure a session does not exist already with the name specified in the config
  // NOTE: Step 3: Create the session
  let session = match tmux::Session::new(config.session.clone()) {
    Ok(s) => {
      if let Some(script) = &config.before_script {
        match std::process::Command::new("sh")
          .arg("-c")
          .arg(script)
          .status()
        {
          Ok(status) if status.success() => {
            tracing::info!("Executed before_script");
          }
          Ok(status) => {
            tracing::error!("before_script failed with exit code: {:?}", status.code());
            return;
          }
          Err(e) => {
            tracing::error!("Failed to execute before_script: {}", e);
            return;
          }
        }
      }
      s
    }
    Err(e) => match e {
      tmux::TmuxError::CouldNotCreateSession(_) => {
        if !args.no_attach {
          println!(
            "A session with the name {} already exists. Attaching now.",
            config.session.name
          );
          tmux::command::attach(&config.session);
          return;
        }
        println!("A session with the name {} already exists.", config.session.name);
        return;
      }
      _ => {
        tracing::error!("{:?}", e.to_string());
        return;
      }
    },
  };

  // Set session-level environment variables
  if let Some(env_vars) = &config.session.environment {
    for (key, value) in env_vars {
      match session.set_environment(key, value) {
        Ok(_) => {
          tracing::info!("Set session environment variable: {}={}", key, value);
        }
        Err(e) => {
          tracing::error!("Failed to set environment variable: {:?}", e);
        }
      }
    }
  }

  // Resolve all window indices (assign concrete indices where None, avoid collisions)
  if let Err(e) = config::resolve_window_indices(&mut config.windows, session.base_index) {
    tracing::error!("{:?}", e.to_string());
    return;
  }

  let mut active_windows = Vec::new();

  // NOTE: Step 4: Configure each window and pane
  for (i, window) in config.windows.iter().enumerate() {
    let starting_dir = match window.starting_dir.clone() {
      Some(d) => d,
      None => config
        .session
        .starting_dir
        .clone()
        .unwrap_or(".".to_string()),
    };

    // First window uses the initial session window at base_index; others use resolved index
    let window_idx = if i == 0 {
      session.base_index
    } else {
      window
        .index
        .expect("index should have been resolved by resolve_window_indices")
    };

    if i == 0 {
      match session.respawn_window(&window_idx.to_string(), &starting_dir) {
        Ok(_) => {
          tracing::info!("Respawned window for index {}", window_idx);
        }
        Err(e) => {
          tracing::error!("{:#?}", e.to_string());
          return;
        }
      }
      match session.rename_window(window_idx, &window.name) {
        Ok(_) => {
          tracing::info!("Created new window for index {}", window_idx);
        }
        Err(e) => {
          tracing::error!("{:#?}", e.to_string());
          return;
        }
      }
    } else {
      // NOTE: New window starts at the "starting_dir" provided in the window config.
      // If no "starting_dir" is provided, the session's "starting_dir" is used
      // Pass the window_idx to new_window
      match session.new_window_with_index(window, window_idx) {
        Ok(_) => {
          tracing::info!("Created new window for index {}", window_idx);
        }
        Err(e) => {
          tracing::error!("{:#?}", e.to_string());
          return;
        }
      }
    }
    // Set window-level environment variables (override session vars)
    if let Some(env_vars) = &window.environment {
      for (key, value) in env_vars {
        match session.set_environment(key, value) {
          Ok(_) => {
            tracing::info!(
              "Set window environment variable: {}={} for window '{}'",
              key,
              value,
              window.name
            );
          }
          Err(e) => {
            tracing::error!("Failed to set environment variable: {:?}", e);
          }
        }
      }
    }

    let mut focused_pane: Option<usize> = None;
    if window.panes.is_some() {
      for (j, pane) in window.panes.clone().unwrap().iter().enumerate() {
        // NOTE: Handle the default pane and execute the command in that pane first
        if j != 0 {
          // NOTE: Handle the other panes
          match session.split_window(
            &window.name,
            window.starting_dir.clone(),
            pane.is_vertical_split.unwrap_or(false),
          ) {
            Ok(_) => {
              tracing::info!("Split window");
            }
            Err(e) => {
              tracing::error!("{:?}", e.to_string());
              return;
            }
          }
        }
        // Track pane focus
        if pane.focus == Some(true) {
          if focused_pane.is_none() {
            focused_pane = Some(j);
          } else if let Some(first) = focused_pane {
            tracing::warn!(
              "Multiple panes set to focused in window '{}'; using pane {}",
              window.name,
              first
            );
          }
        }
        // Set pane-level environment variables (override session and window vars)
        if let Some(env_vars) = &pane.environment {
          for (key, value) in env_vars {
            match session.set_environment(key, value) {
              Ok(_) => {
                tracing::info!("Set pane environment variable: {}={} for pane {}", key, value, j);
              }
              Err(e) => {
                tracing::error!("Failed to set environment variable: {:?}", e);
              }
            }
          }
        }

        // NOTE: Execute command_before cascade: session → window → pane commands
        if let Some(pre) = &config.session.command_before {
          match session.send_keys(window, pre, None) {
            Ok(_) => {
              tracing::info!("Executed session command_before");
            }
            Err(e) => {
              tracing::error!("{:?}", e.to_string());
              return;
            }
          }
        }
        if let Some(pre) = &window.command_before {
          match session.send_keys(window, pre, None) {
            Ok(_) => {
              tracing::info!("Executed window command_before");
            }
            Err(e) => {
              tracing::error!("{:?}", e.to_string());
              return;
            }
          }
        }
        // NOTE: Execute the command in the pane
        if let Some(commands) = &pane.command {
          for cmd in commands {
            match session.send_keys(window, cmd, None) {
              Ok(_) => {
                tracing::info!("Executed command");
              }
              Err(e) => {
                tracing::error!("{:?}", e.to_string());
                return;
              }
            }
          }
        }
      }
    }
    // Apply window layout if specified
    if let Some(layout) = &window.layout {
      match session.select_layout(window_idx, layout) {
        Ok(_) => {
          tracing::info!("Applied layout '{}' to window '{}'", layout, window.name);
        }
        Err(e) => {
          tracing::error!("Failed to apply layout: {:?}", e);
        }
      }
    }
    // Select focused pane if specified
    if let Some(pane_idx) = focused_pane {
      match session.select_pane(window, pane_idx) {
        Ok(_) => {
          tracing::info!("Focused pane {} in window '{}'", pane_idx, window.name);
        }
        Err(e) => {
          tracing::error!("Failed to focus pane: {:?}", e);
        }
      }
    }
    if let Some(true) = window.focus {
      active_windows.push(window.clone());
    }
  }
  match active_windows.len() {
    x if x > 0 => {
      match session.select_window(&active_windows[0]) {
        Ok(_) => {
          tracing::info!("Focused window: {}", active_windows[0].name.clone());
        }
        Err(e) => {
          tracing::error!("{:?}", e.to_string());
          return;
        }
      }
      if x > 1 {
        println!("Warning: More than one window is set to be active");
        println!("setting focus for the first one: {}", active_windows[0].name.clone());
      }
    }
    _ => {}
  }
  if !args.no_attach {
    println!("Attaching to session: {}", &config.session.name);
    tmux::command::attach(&config.session);
  }
}

#[cfg(test)]
mod tests {
  use crate::config::schema::{
    ConfigSchema,
    PaneSchema,
    WindowSchema,
  };

  #[test]
  fn print_config() {
    let t = ConfigSchema::new(
      crate::config::schema::SessionSchema {
        name: "nvim".to_string(),
        starting_dir: Some("/etc/nothing".to_string()),
        command_before: None,
        environment: None,
      },
      vec![WindowSchema {
        name: "nvim".to_string(),
        starting_dir: Some("/etc/nothing".to_string()),
        focus: None,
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
      }],
    );

    let c = serde_json::to_string_pretty(&t).unwrap();
    println!("{}", c);
  }
}
