//! Live validation tool for the zmux backend.
//!
//! This binary exercises muxrs against a dedicated named zmux Server instance.
//! It never uses or stops the default zmux Server.

use std::{
  fs,
  io,
  path::{
    Path,
    PathBuf,
  },
  process::{
    Command,
    ExitStatus,
  },
  thread,
  time::{
    Duration,
    Instant,
    SystemTime,
    UNIX_EPOCH,
  },
};

use clap::Parser;
use serde_json::json;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Parser)]
#[command(about = "Validate the muxrs zmux backend against a live zmux server")]
struct Args {
  /// Path to the muxrs executable. Defaults to a sibling of this executable.
  #[arg(long)]
  muxrs: Option<PathBuf>,

  /// Dedicated zmux socket instance. A generated name is used by default.
  #[arg(long)]
  socket: Option<String>,

  /// Keep the dedicated zmux Server and temporary project after validation.
  #[arg(long)]
  keep: bool,

  /// Maximum time to wait for marker files, in seconds.
  #[arg(long, default_value_t = 30)]
  timeout_secs: u64,
}

struct CommandResult {
  status: ExitStatus,
  stdout: String,
  stderr: String,
}

struct Validator {
  muxrs: PathBuf,
  socket: String,
  workspace: String,
  project: PathBuf,
  config: PathBuf,
  keep: bool,
  timeout: Duration,
}

impl Validator {
  fn new(args: Args) -> Result<Self, BoxError> {
    let muxrs = args.muxrs.unwrap_or_else(|| {
      std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .map(|directory| directory.join("muxrs"))
        .unwrap_or_else(|| PathBuf::from("muxrs"))
    });
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let socket = args
      .socket
      .unwrap_or_else(|| format!("muxrs-zmux-validate-{}-{nonce}", std::process::id()));
    let workspace = format!("muxrs-zmux-{nonce}");
    let project = std::env::temp_dir().join(&workspace);
    let config = project.join("muxrs.json");
    Ok(Self {
      muxrs,
      socket,
      workspace,
      project,
      config,
      keep: args.keep,
      timeout: Duration::from_secs(args.timeout_secs),
    })
  }

  fn run(&mut self) -> Result<(), BoxError> {
    self.installed()?;
    self.create_project()?;
    self.write_config()?;

    self.run_muxrs("reuse")?;
    self.validate_layout()?;
    self.validate_environment()?;
    println!("✓ Session, multiple Workspaces, window/pane Tabs, and commands");

    self.run_muxrs("reuse")?;
    self.validate_reuse()?;
    println!("✓ reuse without rerunning commands");

    let failed = self.run_muxrs_result("fail")?;
    if failed.status.success() {
      return Err(failure("--if-exists fail unexpectedly succeeded"));
    }
    println!("✓ fail policy");

    for marker in ["root", "split", "runner"] {
      let _ = fs::remove_file(self.project.join(format!("{marker}.marker")));
    }
    self.run_muxrs("replace")?;
    self.validate_layout()?;
    println!("✓ replace policy");

    self.validate_single_session()?;
    println!("zmux validation passed on socket '{}'.", self.socket);
    Ok(())
  }

  fn installed(&self) -> Result<(), BoxError> {
    let result = self.run_zmux(&["--help"], false)?;
    require_success("zmux --help", &result)?;
    println!("zmux is available in PATH");
    Ok(())
  }

  fn create_project(&mut self) -> Result<(), BoxError> {
    if self.project.exists() {
      return Err(failure(format!(
        "refusing to reuse existing validation project {:?}",
        self.project
      )));
    }
    fs::create_dir_all(&self.project)?;
    Ok(())
  }

  fn write_config(&self) -> Result<(), BoxError> {
    let root = self.project.join("root.marker");
    let split = self.project.join("split.marker");
    let runner = self.project.join("runner.marker");
    let config = json!({
      "backend": "zmux",
      "session": {
        "name": self.workspace,
        "starting_dir": self.project,
        "environment": { "MUXRS_ZMUX_VALIDATION_ENV": "present" }
      },
      "zmux": {
        "workspaces": [
          { "name": "work", "starting_dir": self.project },
          { "name": "extra", "starting_dir": self.project }
        ]
      },
      "windows": [
        {
          "name": "editor",
          "workspace": "work",
          "panes": [
            {
              "name": "root",
              "command": [format!("printf 'root\\n' >> {}", root.display())]
            },
            {
              "name": "split",
              "command": [format!("printf 'split\\n' >> {}", split.display())]
            }
          ]
        },
        {
          "name": "runner",
          "workspace": "extra",
          "set_active": true,
          "environment": { "MUXRS_ZMUX_TAB_ENV": "window" },
          "panes": [{
            "name": "runner",
            "env": { "MUXRS_ZMUX_TAB_ENV": "tab" },
            "command": [format!(
              "echo \"runner:$MUXRS_ZMUX_VALIDATION_ENV:$MUXRS_ZMUX_TAB_ENV\" >> {}",
              runner.display()
            )]
          }]
        },
        // A window without panes must still get its own Tab.
        { "name": "shell" }
      ]
    });
    fs::write(&self.config, serde_json::to_vec_pretty(&config)?)?;
    Ok(())
  }

  fn run_muxrs(&self, policy: &str) -> Result<(), BoxError> {
    let result = self.run_muxrs_result(policy)?;
    require_success(&format!("muxrs --if-exists {policy}"), &result)
  }

  fn run_muxrs_result(&self, policy: &str) -> Result<CommandResult, BoxError> {
    let args = vec![
      "--backend".to_owned(),
      "zmux".to_owned(),
      "--socket".to_owned(),
      self.socket.clone(),
      "--no-attach".to_owned(),
      "--no-git".to_owned(),
      "--no-fallback".to_owned(),
      "--if-exists".to_owned(),
      policy.to_owned(),
      "--config".to_owned(),
      self.config.to_string_lossy().into_owned(),
    ];
    self.run_program(&self.muxrs, &args)
  }

  fn validate_layout(&self) -> Result<(), BoxError> {
    let sessions = self.run_zmux(&["list"], true)?;
    require_success("zmux list", &sessions)?;
    if !sessions.stdout.contains(&self.workspace) {
      return Err(failure("created Session was not returned by zmux list"));
    }

    // Windows become Tabs in their referenced Workspace; panes beyond the
    // first in a window become additional Tabs, and the automatic initial
    // shell Tab is removed per Workspace. So this config must produce two
    // Workspaces: "work" with Tabs editor/split/shell (shell is
    // unreferenced and lands in the first Workspace) and "extra" with the
    // runner Tab.
    let script = format!(
      "for _, session in ipairs(cmd.session.list()) do\n  if session.name == '{}' then\n    local workspaces = cmd.workspace.list({{ session = session.id }})\n    print('WORKSPACES:' .. #workspaces)\n    for _, workspace in ipairs(workspaces) do\n      print('WORKSPACE:' .. workspace.name)\n      local tabs = cmd.tab.list({{ workspace = workspace.id }})\n      print('TABS:' .. #tabs)\n      for position, tab in ipairs(tabs) do\n        if tab.name ~= nil and tab.name ~= '' then print('TAB:' .. tab.name .. ':' .. position) else print('TAB:<unnamed>:' .. position) end\n      end\n    end\n  end\nend",
      self.workspace
    );
    let layout = self.run_zmux_script(&script)?;
    if !layout.stdout.lines().any(|line| line == "WORKSPACES:2") {
      return Err(failure(format!(
        "expected exactly two zmux Workspaces, got: {:?}",
        layout.stdout
      )));
    }
    if layout.stdout.lines().any(|line| line == "TAB:<unnamed>") {
      return Err(failure(format!(
        "expected no automatic Tabs to remain, got: {:?}",
        layout.stdout
      )));
    }
    let workspaces: Vec<&str> = layout
      .stdout
      .lines()
      .filter_map(|line| line.strip_prefix("WORKSPACE:"))
      .collect();
    if workspaces != ["work", "extra"] {
      return Err(failure(format!(
        "expected Workspaces [work, extra] in order, got: {workspaces:?}"
      )));
    }
    let expected_tabs = ["editor:1", "split:2", "shell:3", "runner:1"];
    let tabs: Vec<&str> = layout
      .stdout
      .lines()
      .filter_map(|line| line.strip_prefix("TAB:"))
      .collect();
    if tabs != expected_tabs {
      return Err(failure(format!("expected Tabs {expected_tabs:?}, got: {tabs:?}")));
    }

    self.wait_for_marker("root", "root")?;
    self.wait_for_marker("split", "split")?;
    self.wait_for_marker("runner", "runner:present:tab")?;
    Ok(())
  }

  fn validate_environment(&self) -> Result<(), BoxError> {
    let content = fs::read_to_string(self.project.join("runner.marker"))?;
    if content.lines().any(|line| line != "runner:present:tab") {
      return Err(failure(format!(
        "unexpected marker content from session environment: {content:?}"
      )));
    }
    Ok(())
  }

  fn validate_reuse(&self) -> Result<(), BoxError> {
    for marker in ["root", "split", "runner"] {
      let content = fs::read_to_string(self.project.join(format!("{marker}.marker")))?;
      if content.lines().count() != 1 {
        return Err(failure(format!("reuse reran commands in {marker} pane")));
      }
    }
    Ok(())
  }

  fn validate_single_session(&self) -> Result<(), BoxError> {
    let sessions = self.run_zmux(&["list"], true)?;
    let matches = sessions
      .stdout
      .lines()
      .filter(|line| line.contains(&self.workspace))
      .count();
    if matches != 1 {
      return Err(failure(format!("found {matches} Sessions with the configured name")));
    }
    Ok(())
  }

  fn wait_for_marker(&self, name: &str, expected: &str) -> Result<(), BoxError> {
    let path = self.project.join(format!("{name}.marker"));
    let deadline = Instant::now() + self.timeout;
    loop {
      if let Ok(content) = fs::read_to_string(&path)
        && content.lines().any(|line| line == expected)
      {
        return Ok(());
      }
      if Instant::now() >= deadline {
        return Err(failure(format!("timed out waiting for marker '{expected}' in {:?}", path)));
      }
      thread::sleep(Duration::from_millis(100));
    }
  }

  fn run_zmux_script(&self, source: &str) -> Result<CommandResult, BoxError> {
    let arguments = vec![
      "run".to_owned(),
      "--socket".to_owned(),
      self.socket.clone(),
      "--string".to_owned(),
      source.to_owned(),
    ];
    let result = self.run_program(Path::new("zmux"), &arguments)?;
    require_success("zmux run", &result)?;
    Ok(result)
  }

  fn run_zmux(&self, args: &[&str], use_socket: bool) -> Result<CommandResult, BoxError> {
    let mut arguments: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    if use_socket {
      arguments.push("--socket".to_owned());
      arguments.push(self.socket.clone());
    }
    self.run_program(Path::new("zmux"), &arguments)
  }

  fn run_program(&self, program: &Path, args: &[String]) -> Result<CommandResult, BoxError> {
    let output = Command::new(program).args(args).output()?;
    Ok(CommandResult {
      status: output.status,
      stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
  }

  fn cleanup(&self) -> Result<(), BoxError> {
    if self.keep {
      println!("Keeping zmux socket '{}' and project {:?}.", self.socket, self.project);
      return Ok(());
    }
    let status = self.run_zmux(&["server", "status"], true)?;
    if status.status.success() && !status.stdout.contains("stopped") {
      let result = self.run_zmux(&["server", "stop"], true)?;
      require_success("zmux server stop", &result)?;
    }
    if self.project.exists() {
      fs::remove_dir_all(&self.project)?;
    }
    Ok(())
  }
}

fn main() {
  let args = Args::parse();
  let mut validator = match Validator::new(args) {
    Ok(validator) => validator,
    Err(error) => {
      eprintln!("validation setup failed: {error}");
      std::process::exit(1);
    }
  };

  let validation = validator.run();
  let cleanup = validator.cleanup();
  match (validation, cleanup) {
    (Ok(()), Ok(())) => {}
    (Err(error), Ok(())) => {
      eprintln!("zmux validation failed: {error}");
      std::process::exit(1);
    }
    (Ok(()), Err(error)) => {
      eprintln!("zmux validation cleanup failed: {error}");
      std::process::exit(1);
    }
    (Err(validation_error), Err(cleanup_error)) => {
      eprintln!("zmux validation failed: {validation_error}; cleanup failed: {cleanup_error}");
      std::process::exit(1);
    }
  }
}

fn require_success(command: &str, result: &CommandResult) -> Result<(), BoxError> {
  if result.status.success() {
    return Ok(());
  }
  Err(failure(format!(
    "{command} failed with {}: {}",
    result.status,
    if result.stderr.trim().is_empty() {
      result.stdout.trim()
    } else {
      result.stderr.trim()
    }
  )))
}

fn failure(message: impl Into<String>) -> BoxError { Box::new(io::Error::other(message.into())) }
