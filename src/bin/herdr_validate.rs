//! Live validation tool for the Herdr backend.
//!
//! This binary exercises muxrs against a dedicated named Herdr session. It
//! never uses or stops the user's default Herdr session.

use std::{
  collections::{
    HashMap,
    HashSet,
  },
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
use serde_json::{
  Value,
  json,
};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Parser)]
#[command(about = "Validate the muxrs Herdr backend against a live Herdr server")]
struct Args {
  /// Path to the muxrs executable. Defaults to a sibling of this executable.
  #[arg(long)]
  muxrs: Option<PathBuf>,

  /// Dedicated Herdr session name. A generated name is used by default.
  #[arg(long)]
  session: Option<String>,

  /// Keep the dedicated Herdr session and temporary project after validation.
  #[arg(long)]
  keep: bool,

  /// Maximum time to wait for pane output, in seconds.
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
  session: String,
  workspace: String,
  project: PathBuf,
  config: PathBuf,
  keep: bool,
  timeout: Duration,
  session_owned: bool,
  project_created: bool,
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
    let session = args
      .session
      .unwrap_or_else(|| format!("muxrs-validation-{}-{nonce}", std::process::id()));
    let workspace = format!("{session}-workspace");
    let project = std::env::temp_dir().join(&session);
    let config = project.join("muxrs.json");

    Ok(Self {
      muxrs,
      session,
      workspace,
      project,
      config,
      keep: args.keep,
      timeout: Duration::from_secs(args.timeout_secs),
      session_owned: false,
      project_created: false,
    })
  }

  fn run(&mut self) -> Result<(), BoxError> {
    self.inspect_installed_api()?;
    self.ensure_session_is_unused()?;
    self.create_test_project()?;
    self.session_owned = true;
    self.write_config(
      &self.workspace,
      "muxrs-herdr-root",
      "muxrs-herdr-down",
      "muxrs-herdr-tab",
    )?;

    self.run_muxrs("reuse")?;
    let (workspace_id, root_pane) = self.validate_layout_and_output()?;
    self.validate_running_pane(&root_pane)?;

    self.run_muxrs("reuse")?;
    self.validate_reuse(&workspace_id, &root_pane)?;

    let failed = self.run_muxrs_result("fail")?;
    if failed.status.success() {
      return Err(failure("--if-exists fail unexpectedly succeeded"));
    }
    println!("✓ reuse and fail policies");

    self.run_muxrs("replace")?;
    let (replacement_id, replacement_root) = self.validate_layout_and_output()?;
    if replacement_id == workspace_id || replacement_root == root_pane {
      return Err(failure("replace did not create a fresh Herdr workspace"));
    }
    println!("✓ explicit workspace replacement");

    self.validate_first_tab_directory()?;
    self.validate_pane_options()?;
    self.validate_cleanup()?;
    self.validate_race()?;
    println!("✓ concurrent creation");
    println!("Herdr validation passed for session '{}'.", self.session);
    Ok(())
  }

  fn inspect_installed_api(&self) -> Result<(), BoxError> {
    let version = self.run_herdr(vec!["--version".into()], false)?;
    require_success("herdr --version", &version)?;
    println!("Herdr: {}", version.stdout.trim());

    let help = self.run_herdr(vec!["--help".into()], false)?;
    require_success("herdr --help", &help)?;

    let schema = self.herdr_json(vec!["api".into(), "schema".into(), "--json".into()], false)?;
    if !schema.is_object() {
      return Err(failure("Herdr API schema response was not a JSON object"));
    }
    println!("✓ Herdr CLI and API schema");
    Ok(())
  }

  fn ensure_session_is_unused(&self) -> Result<(), BoxError> {
    let sessions =
      self.herdr_json(vec!["session".into(), "list".into(), "--json".into()], false)?;
    if value_contains_string(&sessions, &self.session) {
      return Err(failure(format!(
        "refusing to use existing Herdr session '{}'; choose another --session name",
        self.session
      )));
    }
    Ok(())
  }

  fn create_test_project(&mut self) -> Result<(), BoxError> {
    if self.project.exists() {
      return Err(failure(format!(
        "refusing to reuse existing validation project {:?}",
        self.project
      )));
    }
    fs::create_dir_all(&self.project)?;
    self.project_created = true;
    Ok(())
  }

  fn write_config(
    &self,
    workspace: &str,
    root_marker: &str,
    split_marker: &str,
    tab_marker: &str,
  ) -> Result<(), BoxError> {
    let config = json!({
      "backend": "herdr",
      "session": {
        "name": workspace,
        "starting_dir": self.project,
      },
      "windows": [
        {
          "name": "editor",
          "set_active": false,
          "panes": [
            { "command": format!("printf '{}\\n'; sleep 30", root_marker) },
            { "command": format!("printf '{}\\n'", split_marker), "is_vertical_split": true }
          ]
        },
        {
          "name": "runner",
          "set_active": true,
          "panes": [
            { "command": format!("printf '{}\\n'", tab_marker) }
          ]
        }
      ]
    });
    fs::write(&self.config, serde_json::to_vec_pretty(&config)?)?;
    Ok(())
  }

  fn write_first_tab_config(&self, workspace: &str, first_tab_dir: &Path) -> Result<(), BoxError> {
    let config = json!({
      "backend": "herdr",
      "session": {
        "name": workspace,
        "starting_dir": self.project,
      },
      "windows": [{
        "name": "first-tab-override",
        "starting_dir": first_tab_dir,
        "panes": [{ "command": "printf 'muxrs-herdr-first-tab\\n'; sleep 30" }]
      }]
    });
    fs::write(&self.config, serde_json::to_vec_pretty(&config)?)?;
    Ok(())
  }

  fn run_muxrs(&self, policy: &str) -> Result<(), BoxError> {
    let result = self.run_muxrs_result(policy)?;
    require_success(&format!("muxrs --if-exists {policy}"), &result)?;
    Ok(())
  }

  fn run_muxrs_result(&self, policy: &str) -> Result<CommandResult, BoxError> {
    let args = vec![
      "--backend".into(),
      "herdr".into(),
      "--no-attach".into(),
      "--no-git".into(),
      "--no-fallback".into(),
      "--if-exists".into(),
      policy.into(),
      "--config".into(),
      self.config.to_string_lossy().into_owned(),
    ];
    self.run_program(&self.muxrs, &args, true)
  }

  fn validate_layout_and_output(&self) -> Result<(String, String), BoxError> {
    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    let workspace_id = find_labeled_id(&workspace_list, "workspace_id", &self.workspace)
      .ok_or_else(|| failure("created workspace was not returned by workspace list"))?;

    let tabs = self.herdr_json(
      vec!["tab".into(), "list".into(), "--workspace".into(), workspace_id.clone()],
      true,
    )?;
    for label in ["editor", "runner"] {
      if !value_has_label(&tabs, label) {
        return Err(failure(format!("expected Herdr tab '{label}' was not found")));
      }
    }
    if !value_has_label_with_true_flag(&tabs, "runner") {
      return Err(failure("active tab selection was not reported for the runner tab"));
    }

    let panes = self.herdr_json(
      vec!["pane".into(), "list".into(), "--workspace".into(), workspace_id.clone()],
      true,
    )?;
    let pane_ids = collect_ids(&panes, "pane_id");
    if pane_ids.len() < 3 {
      return Err(failure(format!(
        "expected at least three Herdr panes, found {}",
        pane_ids.len()
      )));
    }

    let markers = self.wait_for_markers(&pane_ids, &[
      "muxrs-herdr-root",
      "muxrs-herdr-down",
      "muxrs-herdr-tab",
    ])?;
    let root_pane = markers
      .get("muxrs-herdr-root")
      .cloned()
      .ok_or_else(|| failure("root pane marker was not found"))?;
    let split_pane = markers
      .get("muxrs-herdr-down")
      .cloned()
      .ok_or_else(|| failure("split pane marker was not found"))?;
    if root_pane == split_pane {
      return Err(failure("root and split markers appeared in the same pane"));
    }

    let layout = self
      .herdr_json(vec!["pane".into(), "layout".into(), "--pane".into(), root_pane.clone()], true)?;
    if !value_contains_string(&layout, "down") {
      return Err(failure("vertical muxrs split was not reported as a Herdr 'down' split"));
    }

    println!("✓ workspace, tabs, panes, commands, and split direction");
    Ok((workspace_id, root_pane))
  }

  fn wait_for_markers(
    &self,
    pane_ids: &HashSet<String>,
    markers: &[&str],
  ) -> Result<HashMap<String, String>, BoxError> {
    let deadline = Instant::now() + self.timeout;
    loop {
      let mut found = HashMap::new();
      for pane_id in pane_ids {
        let result = self.run_herdr(
          vec![
            "pane".into(),
            "read".into(),
            pane_id.clone(),
            "--source".into(),
            "recent-unwrapped".into(),
            "--lines".into(),
            "120".into(),
          ],
          true,
        )?;
        if !result.status.success() {
          continue;
        }
        for marker in markers {
          if result.stdout.contains(marker) {
            found.insert((*marker).to_string(), pane_id.clone());
          }
        }
      }
      if found.len() == markers.len() {
        return Ok(found);
      }
      if Instant::now() >= deadline {
        return Err(failure(format!("timed out waiting for pane markers; found {found:?}")));
      }
      thread::sleep(Duration::from_millis(200));
    }
  }

  fn validate_first_tab_directory(&self) -> Result<(), BoxError> {
    let workspace = format!("{}-first-tab", self.workspace);
    let first_tab_dir = self.project.join("first-window");
    fs::create_dir_all(&first_tab_dir)?;
    self.write_first_tab_config(&workspace, &first_tab_dir)?;
    self.run_muxrs("reuse")?;

    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    let workspace_id = find_labeled_id(&workspace_list, "workspace_id", &workspace)
      .ok_or_else(|| failure("first-tab workspace was not returned by workspace list"))?;
    let tabs = self.herdr_json(
      vec!["tab".into(), "list".into(), "--workspace".into(), workspace_id.clone()],
      true,
    )?;
    if collect_ids(&tabs, "tab_id").len() != 1 || !value_has_label(&tabs, "first-tab-override") {
      return Err(failure("first-tab override did not leave the expected single tab"));
    }
    let panes = self
      .herdr_json(vec!["pane".into(), "list".into(), "--workspace".into(), workspace_id], true)?;
    if !value_contains_string(&panes, &first_tab_dir.to_string_lossy()) {
      return Err(failure("first tab did not use its configured starting directory"));
    }
    println!("✓ first-tab working-directory override");
    Ok(())
  }

  fn validate_pane_options(&self) -> Result<(), BoxError> {
    let workspace = format!("{}-pane-options", self.workspace);
    let root_dir = self.project.join("pane-root");
    let split_dir = self.project.join("pane-split");
    fs::create_dir_all(&root_dir)?;
    fs::create_dir_all(&split_dir)?;
    let config = json!({
      "backend": "herdr",
      "session": {
        "name": workspace,
        "starting_dir": self.project,
      },
      "windows": [{
        "name": "pane-options",
        "panes": [
          {
            "command": "printf 'muxrs-herdr-pane-root\\n'",
            "starting_dir": root_dir,
            "env": { "MUXRS_VALIDATION_ROOT": "present" }
          },
          {
            "command": "printf 'muxrs-herdr-pane-env=%s\\n' \"$MUXRS_VALIDATION_ENV\"",
            "is_vertical_split": true,
            "starting_dir": split_dir,
            "env": { "MUXRS_VALIDATION_ENV": "present" }
          }
        ]
      }]
    });
    fs::write(&self.config, serde_json::to_vec_pretty(&config)?)?;
    self.run_muxrs("reuse")?;

    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    let workspace_id = find_labeled_id(&workspace_list, "workspace_id", &workspace)
      .ok_or_else(|| failure("pane-options workspace was not returned by workspace list"))?;
    let panes = self
      .herdr_json(vec!["pane".into(), "list".into(), "--workspace".into(), workspace_id], true)?;
    let pane_ids = collect_ids(&panes, "pane_id");
    let markers = self
      .wait_for_markers(&pane_ids, &["muxrs-herdr-pane-root", "muxrs-herdr-pane-env=present"])?;
    if markers.get("muxrs-herdr-pane-root") == markers.get("muxrs-herdr-pane-env=present") {
      return Err(failure("pane-level markers appeared in the same pane"));
    }
    if !value_contains_string(&panes, &split_dir.to_string_lossy()) {
      return Err(failure("pane-level starting_dir was not applied"));
    }
    println!("✓ pane working-directory and environment configuration");
    Ok(())
  }

  fn validate_cleanup(&self) -> Result<(), BoxError> {
    let workspace = format!("{}-cleanup", self.workspace);
    let pid_file = self.project.join("cleanup-pid");
    let config = json!({
      "backend": "herdr",
      "session": {
        "name": workspace,
        "starting_dir": self.project,
      },
      "windows": [
        {
          "name": "running",
          "panes": [{
            "command": format!("printf '%s' $$ > {}; sleep 30", pid_file.display())
          }]
        },
        {
          "name": "invalid",
          "panes": [{
            "command": "printf 'should-not-run\\n'",
            "env": { "": "invalid" }
          }]
        }
      ]
    });
    fs::write(&self.config, serde_json::to_vec_pretty(&config)?)?;
    let result = self.run_muxrs_result("reuse")?;
    if result.status.success() {
      return Err(failure("cleanup test unexpectedly created a workspace successfully"));
    }

    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    if value_has_label(&workspace_list, &workspace) {
      return Err(failure("failed workspace remained after configuration cleanup"));
    }
    if pid_file.exists() {
      let pid: u32 = fs::read_to_string(&pid_file)?.trim().parse()?;
      let deadline = Instant::now() + Duration::from_secs(2);
      while Path::new(&format!("/proc/{pid}")).exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
      }
      if Path::new(&format!("/proc/{pid}")).exists() {
        return Err(failure(format!("workspace cleanup left process {pid} running")));
      }
    }
    println!("✓ partial-creation cleanup");
    Ok(())
  }

  fn validate_running_pane(&self, root_pane: &str) -> Result<(), BoxError> {
    let process = self.herdr_json(
      vec!["pane".into(), "process-info".into(), "--pane".into(), root_pane.into()],
      true,
    )?;
    if !process.is_object() {
      return Err(failure("pane process-info did not return an object"));
    }
    println!("✓ detached pane process remains inspectable");
    Ok(())
  }

  fn validate_reuse(&self, workspace_id: &str, root_pane: &str) -> Result<(), BoxError> {
    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    let matching = count_labeled_ids(&workspace_list, "workspace_id", &self.workspace);
    if matching != 1 {
      return Err(failure(format!("reuse created {matching} matching workspaces")));
    }
    let output = self.run_herdr(
      vec![
        "pane".into(),
        "read".into(),
        root_pane.into(),
        "--source".into(),
        "recent-unwrapped".into(),
        "--lines".into(),
        "120".into(),
      ],
      true,
    )?;
    require_success("herdr pane read after reuse", &output)?;
    if count_exact_lines(&output.stdout, "muxrs-herdr-root") != 1 {
      return Err(failure("reuse appears to have rerun the root startup command"));
    }
    if workspace_id.is_empty() {
      return Err(failure("workspace ID unexpectedly empty"));
    }
    println!("✓ workspace reuse without rerunning startup commands");
    Ok(())
  }

  fn validate_race(&self) -> Result<(), BoxError> {
    let race_workspace = format!("{}-race", self.workspace);
    let race_config = self.project.join("muxrs-race.json");
    let race_config_data = json!({
      "backend": "herdr",
      "session": {
        "name": race_workspace,
        "starting_dir": self.project,
      },
      "windows": [{
        "name": "race",
        "panes": [{ "command": "printf 'muxrs-herdr-race\\n'; sleep 30" }]
      }]
    });
    fs::write(&race_config, serde_json::to_vec_pretty(&race_config_data)?)?;

    let args = vec![
      "--backend".into(),
      "herdr".into(),
      "--no-attach".into(),
      "--no-git".into(),
      "--no-fallback".into(),
      "--if-exists".into(),
      "reuse".into(),
      "--config".into(),
      race_config.to_string_lossy().into_owned(),
    ];
    let first = self.spawn_muxrs(&args)?;
    let second = self.spawn_muxrs(&args)?;
    let first_output = first.wait_with_output()?;
    let second_output = second.wait_with_output()?;
    if !first_output.status.success() || !second_output.status.success() {
      return Err(failure(format!(
        "concurrent muxrs invocations failed: first={:?}, second={:?}",
        first_output.status, second_output.status
      )));
    }

    let workspace_list = self.herdr_json(vec!["workspace".into(), "list".into()], true)?;
    let matching = count_labeled_ids(&workspace_list, "workspace_id", &race_workspace);
    if matching != 1 {
      return Err(failure(format!("race test created {matching} matching workspaces")));
    }
    Ok(())
  }

  fn cleanup(&self) -> Result<(), BoxError> {
    if self.keep {
      println!("Keeping Herdr session '{}' and project {:?}.", self.session, self.project);
      return Ok(());
    }
    if self.session_owned {
      let result = self.run_herdr(
        vec!["session".into(), "stop".into(), self.session.clone(), "--json".into()],
        false,
      )?;
      require_success("herdr session stop", &result)?;
      let deleted = self.run_herdr(
        vec!["session".into(), "delete".into(), self.session.clone(), "--json".into()],
        false,
      )?;
      require_success("herdr session delete", &deleted)?;
    }
    if self.project_created {
      fs::remove_dir_all(&self.project)?;
    }
    Ok(())
  }

  fn spawn_muxrs(&self, args: &[String]) -> Result<std::process::Child, BoxError> {
    let mut command = Command::new(&self.muxrs);
    command
      .args(args)
      .env("HERDR_SESSION", &self.session)
      .env_remove("HERDR_SOCKET_PATH");
    Ok(command.spawn()?)
  }

  fn herdr_json(&self, args: Vec<String>, use_session: bool) -> Result<Value, BoxError> {
    let result = self.run_herdr(args, use_session)?;
    require_success("Herdr JSON command", &result)?;
    serde_json::from_str(result.stdout.trim()).map_err(|error| {
      failure(format!("Herdr returned invalid JSON: {error}; output: {}", result.stdout))
    })
  }

  fn run_herdr(&self, args: Vec<String>, use_session: bool) -> Result<CommandResult, BoxError> {
    self.run_program(Path::new("herdr"), &args, use_session)
  }

  fn run_program(
    &self,
    program: &Path,
    args: &[String],
    use_session: bool,
  ) -> Result<CommandResult, BoxError> {
    let mut command = Command::new(program);
    command.args(args).env_remove("HERDR_SOCKET_PATH");
    if use_session {
      command.env("HERDR_SESSION", &self.session);
    } else {
      command.env_remove("HERDR_SESSION");
    }
    let output = command.output()?;
    Ok(CommandResult {
      status: output.status,
      stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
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
      eprintln!("Herdr validation failed: {error}");
      std::process::exit(1);
    }
    (Ok(()), Err(error)) => {
      eprintln!("Herdr validation cleanup failed: {error}");
      std::process::exit(1);
    }
    (Err(validation_error), Err(cleanup_error)) => {
      eprintln!("Herdr validation failed: {validation_error}; cleanup failed: {cleanup_error}");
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

fn collect_ids(value: &Value, field: &str) -> HashSet<String> {
  let mut ids = HashSet::new();
  collect_ids_into(value, field, &mut ids);
  ids
}

fn collect_ids_into(value: &Value, field: &str, ids: &mut HashSet<String>) {
  match value {
    Value::Object(object) => {
      if let Some(id) = object.get(field).and_then(Value::as_str) {
        ids.insert(id.to_string());
      }
      for child in object.values() {
        collect_ids_into(child, field, ids);
      }
    }
    Value::Array(values) => {
      for child in values {
        collect_ids_into(child, field, ids);
      }
    }
    _ => {}
  }
}

fn find_labeled_id(value: &Value, field: &str, label: &str) -> Option<String> {
  match value {
    Value::Object(object) => {
      let label_matches = ["label", "name", "custom_name"]
        .iter()
        .any(|key| object.get(*key).and_then(Value::as_str) == Some(label));
      if label_matches && let Some(id) = object.get(field).and_then(Value::as_str) {
        return Some(id.to_string());
      }
      object
        .values()
        .find_map(|child| find_labeled_id(child, field, label))
    }
    Value::Array(values) => values
      .iter()
      .find_map(|child| find_labeled_id(child, field, label)),
    _ => None,
  }
}

fn count_labeled_ids(value: &Value, field: &str, label: &str) -> usize {
  let mut ids = HashSet::new();
  collect_labeled_ids(value, field, label, &mut ids);
  ids.len()
}

fn collect_labeled_ids(value: &Value, field: &str, label: &str, ids: &mut HashSet<String>) {
  match value {
    Value::Object(object) => {
      let label_matches = ["label", "name", "custom_name"]
        .iter()
        .any(|key| object.get(*key).and_then(Value::as_str) == Some(label));
      if label_matches && let Some(id) = object.get(field).and_then(Value::as_str) {
        ids.insert(id.to_string());
      }
      for child in object.values() {
        collect_labeled_ids(child, field, label, ids);
      }
    }
    Value::Array(values) => {
      for child in values {
        collect_labeled_ids(child, field, label, ids);
      }
    }
    _ => {}
  }
}

fn value_has_label(value: &Value, label: &str) -> bool {
  match value {
    Value::Object(object) => {
      if ["label", "name", "custom_name"]
        .iter()
        .any(|key| object.get(*key).and_then(Value::as_str) == Some(label))
      {
        return true;
      }
      object.values().any(|child| value_has_label(child, label))
    }
    Value::Array(values) => values.iter().any(|child| value_has_label(child, label)),
    _ => false,
  }
}

fn value_has_label_with_true_flag(value: &Value, label: &str) -> bool {
  match value {
    Value::Object(object) => {
      let label_matches = ["label", "name", "custom_name"]
        .iter()
        .any(|key| object.get(*key).and_then(Value::as_str) == Some(label));
      let active = ["focused", "active", "selected"]
        .iter()
        .any(|key| object.get(*key).and_then(Value::as_bool) == Some(true));
      (label_matches && active)
        || object
          .values()
          .any(|child| value_has_label_with_true_flag(child, label))
    }
    Value::Array(values) => values
      .iter()
      .any(|child| value_has_label_with_true_flag(child, label)),
    _ => false,
  }
}

fn value_contains_string(value: &Value, expected: &str) -> bool {
  match value {
    Value::String(value) => value == expected,
    Value::Array(values) => values
      .iter()
      .any(|child| value_contains_string(child, expected)),
    Value::Object(object) => object
      .values()
      .any(|child| value_contains_string(child, expected)),
    _ => false,
  }
}

fn count_exact_lines(text: &str, expected: &str) -> usize {
  text.lines().filter(|line| line.trim() == expected).count()
}
