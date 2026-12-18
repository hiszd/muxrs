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
pub mod backend;
pub mod config;
pub mod herdr;
pub mod tmux;
pub mod zmux;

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

  /// Backend to use: "tmux" (default), "herdr", or "zmux".
  ///
  /// Selection priority: this flag > `MUXRS_BACKEND` env var > config `backend`
  /// field > default (tmux).
  #[arg(long)]
  pub backend: Option<String>,

  /// zmux Server instance to use.
  ///
  /// Overrides `MUXRS_ZMUX_SOCKET`. This value is passed to every zmux command.
  #[arg(long)]
  pub socket: Option<String>,

  /// What to do when a workspace with the configured name already exists.
  ///
  /// An explicit value overrides `MUXRS_IF_EXISTS`, local config, and global
  /// config. Without a value, muxrs resolves that chain and finally defaults
  /// to prompting before replacing an existing workspace. An empty prompt
  /// response reuses it. This option is independent from `--no-attach`, which
  /// only controls whether the client is attached.
  #[arg(long, value_enum)]
  pub if_exists: Option<backend::ExistingWorkspacePolicy>,

  /// Generate shell completions and exit.
  ///
  /// Supported shells: bash, zsh, fish.
  /// Prints the completion script to stdout for easy sourcing:
  /// `source <(muxrs --completions bash)`
  #[arg(long)]
  pub completions: Option<String>,

  /// Print the JSON Schema for muxrs.json and exit. (hidden — use `muxrs --print-schema > muxrs-schema.json`)
  #[arg(long, hide = true)]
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
      .with_env_filter(tracing_subscriber::EnvFilter::new("WARN"))
      .init();
  }

  if args.verify {
    match config::get_config(args.clone()) {
      Ok(config) => {
        backend::warn_invalid_backend_selectors(&args, &config);
        let policy = backend::resolve_existing_workspace_policy(&args, &config);
        if let Ok(kind) = backend::resolve_backend(&args, &config) {
          backend::warn_if_existing_workspace_policy_unsupported(kind, policy);
        }
        println!("Config is valid");
        return;
      }
      Err(e) => {
        println!("Invalid config: {e}");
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
    let json = config::utils::inject_schema(serde_json::to_value(&config).unwrap());
    let json_str = serde_json::to_string_pretty(&json).unwrap();
    match config::utils::write_file(&args.config.unwrap(), json_str) {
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
  let config = match config::get_config(args.clone()) {
    Ok(c) => c,
    Err(e) => {
      tracing::error!("{e}");
      return;
    }
  };

  let plan = backend::WorkspacePlan::from_config(&config);

  let kind = match backend::resolve_backend(&args, &config) {
    Ok(k) => k,
    Err(e) => {
      tracing::error!("{e}");
      std::process::exit(1);
    }
  };

  let policy = backend::resolve_existing_workspace_policy(&args, &config);
  backend::warn_if_existing_workspace_policy_unsupported(kind, policy);

  let socket = crate::zmux::socket(&args);
  let mut b = backend::create_backend(kind, socket.as_deref());
  let capabilities = b.capabilities();
  if kind == backend::BackendKind::Zmux {
    backend::warn_unsupported(&plan, &capabilities, "zmux");
  } else if let Err(e) = plan.validate_against(&capabilities) {
    let message = format!(
      "unsupported configuration for backend '{}': {e}",
      format!("{kind:?}").to_lowercase()
    );
    tracing::error!("{message}");
    std::process::exit(1);
  }

  let outcome = match b.ensure_workspace(&plan, policy) {
    Ok(o) => o,
    Err(e) => {
      tracing::error!("{e}");
      std::process::exit(1);
    }
  };

  let handle = outcome.handle().clone();
  if !args.no_attach {
    println!("Attaching to workspace: {}", plan.name);
    if let Err(e) = b.attach(&handle) {
      tracing::error!("{e}");
      std::process::exit(1);
    }
  } else if matches!(outcome, backend::ApplyOutcome::Reused(_)) {
    println!("A workspace named {} already exists; reusing it.", plan.name);
  }
}

#[cfg(test)]
mod tests {
  use clap::Parser;

  use crate::config::schema::{
    ConfigSchema,
    PaneSchema,
    WindowSchema,
  };

  #[test]
  fn default_if_exists_is_unset() {
    let args = crate::Args::parse_from(["muxrs"]);
    assert_eq!(args.if_exists, None);
  }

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
        workspace: None,
        focus: None,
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
      }],
    );

    let c = serde_json::to_string_pretty(&t).unwrap();
    println!("{}", c);
  }
}
