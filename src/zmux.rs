//! # zmux backend
//!
//! Implements [`Backend`](crate::backend::Backend) for zmux through its CLI.
//!
//! zmux's model maps onto muxrs as session -> Session, window -> Tab, and
//! each additional pane in a window -> a new Tab. A zmux Tab owns the PTY
//! that a tmux pane would own, so pane commands are delivered with
//! `cmd.tab.send` on the Tab identifier. The window's Tab hosts its first
//! pane; further panes get their own Tabs because zmux has no splits.
//!
//! Windows are grouped into zmux Workspaces: a window belongs to the
//! Workspace named by its `workspace` reference, or to the first declared
//! Workspace when it has none. Creating a Session spawns an automatic
//! initial Workspace and shell Tab; the automatic Workspace is repurposed
//! in place (rename + working directory) as the first declared Workspace,
//! and the automatic Tab is removed once configured Tabs exist in that
//! Workspace. Every other Workspace is created with its own working
//! directory, which is the baseline for new Tabs in it; a window or pane
//! `starting_dir` is applied with a `cd` inside its Tab on top of that
//! baseline. Tab environment is injected at Tab creation with precedence
//! session < window < pane.
//!
//! The backend never links against zmux internals. Every operation is a
//! `zmux run --string` script with explicit ids printed on stdout using a
//! `MUXRS:` prefix, which keeps warning lines from being mistaken for ids.

use std::{
  collections::{
    BTreeMap,
    HashMap,
  },
  os::unix::process::CommandExt,
  process::{
    Command,
    Output,
  },
  thread,
  time::Duration,
};

use crate::backend::{
  ApplyOutcome,
  Backend,
  BackendCapabilities,
  BackendError,
  CommandSpec,
  ExistingWorkspacePolicy,
  PanePlan,
  WindowPlan,
  WorkspaceHandle,
  WorkspacePlan,
  ZmuxWorkspacePlan,
  prompt_for_replacement,
  run_before_script,
};

const SESSION_ID_PREFIX: &str = "MUXRS:SESSION_ID:";
const SESSION_PREFIX: &str = "MUXRS:SESSION:";
const WORKSPACE_PREFIX: &str = "MUXRS:WORKSPACE:";
const TAB_PREFIX: &str = "MUXRS:TAB:";
const MAX_SEND_CHARS: usize = 180;
const SEND_DELAY: Duration = Duration::from_millis(100);

/// Resolve the zmux socket from the CLI flag or `MUXRS_ZMUX_SOCKET`.
pub fn socket(args: &crate::Args) -> Option<String> {
  args.socket.clone().or_else(|| {
    std::env::var("MUXRS_ZMUX_SOCKET")
      .ok()
      .filter(|value| !value.is_empty())
  })
}

/// zmux implementation of the `Backend` trait.
pub struct ZmuxBackend {
  socket: Option<String>,
}

impl Default for ZmuxBackend {
  fn default() -> Self { Self::new(None) }
}

impl ZmuxBackend {
  pub fn new(socket: Option<&str>) -> ZmuxBackend {
    ZmuxBackend {
      socket: socket.map(str::to_owned),
    }
  }

  /// Run a headless Lua script and return the process output.
  fn run_script(
    &self,
    source: &str,
    working_directory: Option<&str>,
    environment: &[(String, String)],
  ) -> Result<Output, BackendError> {
    let mut command = Command::new("zmux");
    command.arg("run");
    if let Some(socket) = &self.socket {
      command.arg("--socket").arg(socket);
    }
    if let Some(directory) = working_directory {
      command.arg("--path").arg(directory);
    }
    command.arg("--string").arg(source);
    for (key, value) in environment {
      command.env(key, value);
    }
    let output = command
      .output()
      .map_err(|error| BackendError::CommandFailed(format!("failed to run zmux: {error}")))?;
    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      let stdout = String::from_utf8_lossy(&output.stdout);
      return Err(BackendError::CommandFailed(format!(
        "zmux run failed: {}",
        if stderr.trim().is_empty() {
          stdout.trim()
        } else {
          stderr.trim()
        }
      )));
    }
    Ok(output)
  }

  /// List the ids of all Sessions matching a name.
  fn find_session(&self, name: &str) -> Result<Option<String>, BackendError> {
    let source = format!(
      "for _, session in ipairs(cmd.session.list()) do\n  if session.name == {} then\n    print(\"{SESSION_ID_PREFIX}\" .. session.id)\n  end\nend",
      lua_string(name)
    );
    let output = self.run_script(&source, None, &[])?;
    match parse_values(&output, SESSION_ID_PREFIX).as_slice() {
      [] => Ok(None),
      [id] => Ok(Some(id.clone())),
      _ => Err(BackendError::AmbiguousWorkspace(name.to_owned())),
    }
  }

  /// Create a Session and its initial Workspace.
  fn create_session(
    &self,
    plan: &WorkspacePlan,
    working_directory: &str,
  ) -> Result<String, BackendError> {
    let source = format!(
      "local id\ncmd.session.create({{ name = {}, workspace_name = \"main\", callback = function(value) id = value end }})\nif id == nil then error(\"session was not created\") end\nprint(\"{SESSION_PREFIX}\" .. id)",
      lua_string(&plan.name)
    );
    let output = self.run_script(&source, Some(working_directory), &plan.environment)?;
    require_one(&output, SESSION_PREFIX, "Session")
  }

  /// Create a Workspace in a Session and return its id.
  fn create_workspace(
    &self,
    session_id: &str,
    name: &str,
    working_directory: &str,
  ) -> Result<String, BackendError> {
    let source = format!(
      "local id\ncmd.workspace.create({{ session = {}, name = {}, working_directory = {}, callback = function(value) id = value end }})\nif id == nil then error(\"workspace was not created\") end\nprint(\"{WORKSPACE_PREFIX}\" .. id)",
      lua_string(session_id),
      lua_string(name),
      lua_string(working_directory)
    );
    let output = self.run_script(&source, None, &[])?;
    require_one(&output, WORKSPACE_PREFIX, "Workspace")
  }

  /// Rename a Workspace and change its working directory in place.
  fn update_workspace(
    &self,
    workspace_id: &str,
    name: &str,
    working_directory: &str,
  ) -> Result<(), BackendError> {
    let source = format!(
      "cmd.workspace.update({{ id = {}, name = {}, working_directory = {} }})",
      lua_string(workspace_id),
      lua_string(name),
      lua_string(working_directory)
    );
    self.run_script(&source, None, &[]).map(|_| ())
  }

  /// List the ids of the Workspaces in a Session.
  fn workspace_ids(&self, session_id: &str) -> Result<Vec<String>, BackendError> {
    let source = format!(
      "for _, workspace in ipairs(cmd.workspace.list({{ session = {} }})) do\n  print(\"{WORKSPACE_PREFIX}\" .. workspace.id)\nend",
      lua_string(session_id)
    );
    let output = self.run_script(&source, None, &[])?;
    Ok(parse_values(&output, WORKSPACE_PREFIX))
  }

  /// List the ids of the Tabs in a Workspace.
  fn tab_ids(&self, workspace_id: &str) -> Result<Vec<String>, BackendError> {
    let source = format!(
      "for _, tab in ipairs(cmd.tab.list({{ workspace = {} }})) do\n  print(\"{TAB_PREFIX}\" .. tab.id)\nend",
      lua_string(workspace_id)
    );
    let output = self.run_script(&source, None, &[])?;
    Ok(parse_values(&output, TAB_PREFIX))
  }

  /// Remove a Tab by id.
  fn remove_tab(&self, tab_id: &str) -> Result<(), BackendError> {
    let source = format!("cmd.tab.remove({{ id = {} }})", lua_string(tab_id));
    self.run_script(&source, None, &[]).map(|_| ())
  }

  /// Set a Tab's one-based index.
  fn update_tab_index(&self, tab_id: &str, index: usize) -> Result<(), BackendError> {
    let source = format!("cmd.tab.update({{ id = {}, index = {} }})", lua_string(tab_id), index);
    self.run_script(&source, None, &[]).map(|_| ())
  }

  /// Reassign Tab indexes in a Workspace to start at 1, preserving order.
  ///
  /// A Tab's index stays with it when other Tabs close, so removing the
  /// automatic Tab leaves the configured Tabs starting at index 2. The
  /// headless Tab list carries no stored index, but it is ordered by it,
  /// so each Tab in list order is assigned its one-based position.
  /// Assigning in ascending order never swaps: every target index is
  /// either free or was just vacated by the previous assignment.
  fn reindex_tabs(&self, workspace_id: &str) -> Result<(), BackendError> {
    for (position, tab_id) in self.tab_ids(workspace_id)?.into_iter().enumerate() {
      self.update_tab_index(&tab_id, position + 1)?;
    }
    Ok(())
  }

  /// Create a Tab in a Workspace, injecting `env` at creation, and return its id.
  fn create_tab(
    &self,
    workspace_id: &str,
    name: Option<&str>,
    env: &[(String, String)],
  ) -> Result<String, BackendError> {
    let name_option = name
      .map(|name| format!("name = {},", lua_string(name)))
      .unwrap_or_default();
    let source = format!(
      "local id\ncmd.tab.create({{ workspace = {}, {name_option}{} callback = function(value) id = value end }})\nif id == nil then error(\"tab was not created\") end\nprint(\"{TAB_PREFIX}\" .. id)",
      lua_string(workspace_id),
      lua_env_option(env)
    );
    let output = self.run_script(&source, None, &[])?;
    require_one(&output, TAB_PREFIX, "Tab")
  }

  /// Queue text for a Tab's PTY in bounded chunks.
  ///
  /// zmux reserves pending text from a 255-character Server-wide budget. Each
  /// chunk stays below that limit and a short delay lets the PTY writer drain
  /// before the next chunk is queued.
  fn send_text(&self, tab_id: &str, text: &str) -> Result<(), BackendError> {
    for chunk in text_chunks(text, MAX_SEND_CHARS) {
      let source =
        format!("cmd.tab.send({{ id = {}, text = {} }})", lua_string(tab_id), lua_string(&chunk));
      self.run_script(&source, None, &[])?;
      thread::sleep(SEND_DELAY);
    }
    Ok(())
  }

  /// Focus the selected Tab. Focusing a Tab also selects its Workspace.
  fn focus(&self, tab_id: Option<&str>) -> Result<(), BackendError> {
    let Some(tab_id) = tab_id else {
      return Ok(());
    };
    let source = format!("cmd.tab.focus({{ id = {} }})", lua_string(tab_id));
    self.run_script(&source, None, &[]).map(|_| ())
  }

  /// Remove a Session by id.
  fn remove_session(&self, session_id: &str) -> Result<(), BackendError> {
    let source = format!("cmd.session.remove({{ id = {} }})", lua_string(session_id));
    self.run_script(&source, None, &[]).map(|_| ())
  }

  /// Resolve an existing Session according to the configured policy.
  fn handle_existing(
    &self,
    id: &str,
    name: &str,
    policy: ExistingWorkspacePolicy,
    replacing: bool,
  ) -> Result<Option<WorkspaceHandle>, BackendError> {
    let effective_policy = if policy == ExistingWorkspacePolicy::Prompt {
      prompt_for_replacement(name)?
    } else {
      policy
    };
    match effective_policy {
      ExistingWorkspacePolicy::Reuse => Ok(Some(WorkspaceHandle {
        id: name.to_owned(),
      })),
      ExistingWorkspacePolicy::Fail => Err(BackendError::AlreadyExists(name.to_owned())),
      ExistingWorkspacePolicy::Replace if replacing => {
        self.remove_session(id)?;
        Ok(None)
      }
      ExistingWorkspacePolicy::Replace => {
        Err(BackendError::CommandFailed(format!("session '{name}' appeared during replacement")))
      }
      ExistingWorkspacePolicy::Prompt | ExistingWorkspacePolicy::Reconcile => {
        unreachable!("prompt is resolved before applying the policy")
      }
    }
  }
}

impl Backend for ZmuxBackend {
  fn capabilities(&self) -> BackendCapabilities {
    BackendCapabilities {
      explicit_window_indices: false,
      window_working_directories: true,
      pane_working_directories: true,
      pane_environment_variables: true,
      session_environment_variables: true,
      scoped_environment_variables: true,
      pane_splits: false,
      pane_names: true,
      layouts: false,
      pane_focus: true,
      direct_process_execution: false,
      output_capture: false,
      wait_for_output: false,
      attach: true,
      reconciliation: false,
      worktrees: false,
      notifications: false,
    }
  }

  fn ensure_workspace(
    &mut self,
    plan: &WorkspacePlan,
    policy: ExistingWorkspacePolicy,
  ) -> Result<ApplyOutcome, BackendError> {
    if policy == ExistingWorkspacePolicy::Reconcile {
      return Err(BackendError::Unsupported(
        "reconciliation for the zmux backend; use `--if-exists reuse` or replace manually".into(),
      ));
    }

    if let Some(id) = self.find_session(&plan.name)?
      && let Some(handle) = self.handle_existing(&id, &plan.name, policy, true)?
    {
      return Ok(ApplyOutcome::Reused(handle));
    }

    run_before_script(plan)?;

    let starting_dir = plan.starting_dir.clone().unwrap_or_else(|| ".".to_owned());
    let session_id = match self.create_session(plan, &starting_dir) {
      Ok(id) => id,
      Err(create_error) => match self.find_session(&plan.name)? {
        Some(id) => {
          let handle = self.handle_existing(&id, &plan.name, policy, false)?;
          return match handle {
            Some(handle) => Ok(ApplyOutcome::Reused(handle)),
            None => Err(create_error),
          };
        }
        None => return Err(create_error),
      },
    };

    let configuration = (|| -> Result<Option<String>, BackendError> {
      let workspaces = resolve_workspaces(plan)?;
      let default_workspace = workspaces
        .first()
        .map(|workspace| workspace.name.clone())
        .unwrap_or_else(|| "main".to_owned());
      // Creating a Session spawns an automatic initial Workspace and shell
      // Tab. Snapshot the automatic Tab before creating any configured
      // Tabs so it can be removed once they exist in that Workspace.
      let initial_workspace_id = self
        .workspace_ids(&session_id)?
        .into_iter()
        .next()
        .ok_or_else(|| BackendError::ParseError("Session has no initial Workspace".to_owned()))?;
      let initial_automatic_tabs = self.tab_ids(&initial_workspace_id)?;

      // The first Workspace in the list becomes the default: repurpose
      // the automatic Workspace in place rather than creating another.
      let first = &workspaces[0];
      self.update_workspace(
        &initial_workspace_id,
        &first.name,
        first.starting_dir.as_deref().unwrap_or(&starting_dir),
      )?;

      let mut workspace_ids: HashMap<String, String> = HashMap::new();
      workspace_ids.insert(first.name.clone(), initial_workspace_id);
      let mut automatic_tabs: HashMap<String, Vec<String>> = HashMap::new();
      automatic_tabs.insert(first.name.clone(), initial_automatic_tabs);
      for workspace in workspaces.iter().skip(1) {
        let id = self.create_workspace(
          &session_id,
          &workspace.name,
          workspace.starting_dir.as_deref().unwrap_or(&starting_dir),
        )?;
        automatic_tabs.insert(workspace.name.clone(), self.tab_ids(&id)?);
        workspace_ids.insert(workspace.name.clone(), id);
      }

      // Focus: the last explicit focus wins. Without any explicit focus,
      // the first Tab (lowest index) of the first Workspace is focused.
      let mut explicit_focus: Option<String> = None;
      let mut landing_tab: Option<String> = None;

      for workspace in &workspaces {
        let workspace_id = workspace_ids
          .get(&workspace.name)
          .expect("resolved workspace");
        let mut first_tab: Option<String> = None;
        let mut created_tabs = 0;

        for window in plan.windows.iter().filter(|window| {
          window.workspace.as_deref().unwrap_or(&default_workspace) == workspace.name
        }) {
          // Every window gets its own Tab, even when it declares no panes;
          // the window Tab hosts the first pane.
          let window_tab_id = self.create_tab(
            workspace_id,
            Some(&window.name),
            &tab_env(window, window.panes.first()),
          )?;
          created_tabs += 1;
          if first_tab.is_none() {
            first_tab = Some(window_tab_id.clone());
          }
          for pane_index in 0..window.panes.len().max(1) {
            let pane = window.panes.get(pane_index);
            let tab_id = if pane_index == 0 {
              window_tab_id.clone()
            } else {
              let name = tab_name(window, pane, pane_index);
              created_tabs += 1;
              self.create_tab(workspace_id, Some(&name), &tab_env(window, pane))?
            };
            // The Workspace directory is the baseline; an explicit Tab
            // directory is applied with a `cd` on top of it.
            if let Some(directory) = pane
              .and_then(|pane| pane.starting_dir.clone())
              .or_else(|| window.starting_dir.clone())
            {
              self.send_text(&tab_id, &format!("cd {}\n", shell_quote(&directory)))?;
            }
            for pre in [&plan.command_before, &window.command_before]
              .into_iter()
              .flatten()
            {
              self.send_text(&tab_id, &format!("{pre}\n"))?;
            }
            if let Some(pane) = pane {
              for command in &pane.commands {
                let CommandSpec::Shell(command) = command;
                self.send_text(&tab_id, &format!("{command}\n"))?;
              }
            }
            if pane.is_some_and(|pane| pane.focus) || (window.active && pane_index == 0) {
              explicit_focus = Some(tab_id);
            }
          }
        }

        // Remove the automatic Tab(s) now that configured Tabs exist; a
        // Workspace cannot be empty, so only do this when at least one
        // configured Tab was created.
        if created_tabs > 0 {
          if let Some(automatic) = automatic_tabs.get(&workspace.name) {
            for tab_id in automatic {
              self.remove_tab(tab_id)?;
            }
          }
          // Indexes stay with their Tab when a Tab closes, so the
          // configured Tabs would otherwise start at index 2.
          self.reindex_tabs(workspace_id)?;
        }

        if workspace.set_active
          && let Some(tab_id) = &first_tab
        {
          explicit_focus = Some(tab_id.clone());
        }
        if landing_tab.is_none() {
          landing_tab = first_tab;
        }
      }

      Ok(explicit_focus.or(landing_tab))
    })();

    let tab_id = match configuration {
      Ok(selection) => selection,
      Err(error) => {
        let cleanup = self.remove_session(&session_id);
        return Err(match cleanup {
          Ok(()) => error,
          Err(cleanup_error) => {
            BackendError::CommandFailed(format!("{error}; cleanup failed: {cleanup_error}"))
          }
        });
      }
    };

    self.focus(tab_id.as_deref())?;
    Ok(ApplyOutcome::Created(WorkspaceHandle {
      id: plan.name.clone(),
    }))
  }

  fn attach(&mut self, handle: &WorkspaceHandle) -> Result<(), BackendError> {
    let mut command = Command::new("zmux");
    command.arg("attach").arg(&handle.id);
    if let Some(socket) = &self.socket {
      command.arg("--socket").arg(socket);
    }
    let error = command.exec();
    Err(BackendError::CommandFailed(format!("failed to attach to zmux: {error}")))
  }
}

/// Resolve the effective Workspace list for a plan.
///
/// Declared Workspaces keep their order; the first one is the default.
/// With no declared Workspaces the automatic `main` Workspace is used.
/// A window referencing an undeclared Workspace auto-creates it with
/// default settings (session directory) and logs the issue to the terminal.
fn resolve_workspaces(plan: &WorkspacePlan) -> Result<Vec<ZmuxWorkspacePlan>, BackendError> {
  let mut workspaces = plan.zmux_workspaces.clone();
  if workspaces.is_empty() {
    workspaces.push(ZmuxWorkspacePlan {
      name: "main".to_owned(),
      starting_dir: None,
      set_active: false,
    });
  }
  let mut seen = Vec::new();
  for workspace in &workspaces {
    if seen.contains(&workspace.name) {
      return Err(BackendError::ParseError(format!(
        "duplicate zmux workspace name {:?}",
        workspace.name
      )));
    }
    seen.push(workspace.name.clone());
  }
  for window in &plan.windows {
    if let Some(name) = &window.workspace
      && !workspaces.iter().any(|workspace| &workspace.name == name)
    {
      eprintln!(
        "warning: zmux workspace '{name}' is not declared in zmux.workspaces; auto-creating it with default settings"
      );
      workspaces.push(ZmuxWorkspacePlan {
        name: name.clone(),
        starting_dir: None,
        set_active: false,
      });
    }
  }
  Ok(workspaces)
}

/// Environment injected when creating the Tab hosting a pane.
///
/// Window-level variables are applied first, then the pane's scoped
/// environment, then the pane's process environment, each overriding the
/// previous per key.
fn tab_env(window: &WindowPlan, pane: Option<&PanePlan>) -> Vec<(String, String)> {
  let mut merged: BTreeMap<&str, &str> = BTreeMap::new();
  for (key, value) in &window.environment {
    merged.insert(key.as_str(), value.as_str());
  }
  if let Some(pane) = pane {
    for (key, value) in &pane.environment {
      merged.insert(key.as_str(), value.as_str());
    }
    for (key, value) in &pane.env {
      merged.insert(key.as_str(), value.as_str());
    }
  }
  merged
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

/// Render an `env = {...},` Lua option, or nothing when `env` is empty.
fn lua_env_option(env: &[(String, String)]) -> String {
  if env.is_empty() {
    return String::new();
  }
  let entries: Vec<String> = env
    .iter()
    .map(|(key, value)| format!("[{}] = {}", lua_string(key), lua_string(value)))
    .collect();
  format!("env = {{ {} }},", entries.join(", "))
}

/// Escape a string for use as a Lua literal.
fn lua_string(value: &str) -> String {
  let mut escaped = String::from("\"");
  for character in value.chars() {
    match character {
      '\\' => escaped.push_str("\\\\"),
      '"' => escaped.push_str("\\\""),
      '\n' => escaped.push_str("\\n"),
      '\r' => escaped.push_str("\\r"),
      '\t' => escaped.push_str("\\t"),
      character if character.is_control() => {
        escaped.push_str(&format!("\\{:03}", character as u32));
      }
      character => escaped.push(character),
    }
  }
  escaped.push('"');
  escaped
}

/// Name the Tab hosting a pane.
///
/// The first pane lives in the window's own Tab, so that Tab takes the
/// window name. Every further pane gets a new Tab under its pane name, or
/// `<window>-<n>` when the pane is unnamed.
fn tab_name(window: &WindowPlan, pane: Option<&PanePlan>, pane_index: usize) -> String {
  if pane_index == 0 {
    window.name.clone()
  } else if let Some(name) = pane.and_then(|pane| pane.name.clone()) {
    name
  } else {
    format!("{}-{}", window.name, pane_index + 1)
  }
}

/// Quote a path for use in a shell `cd` command sent to a Tab.
fn shell_quote(value: &str) -> String { format!("'{}'", value.replace('\'', "'\\''")) }

/// Extract values printed with a known prefix from command output.
fn parse_values(output: &Output, prefix: &str) -> Vec<String> {
  let stdout = String::from_utf8_lossy(&output.stdout);
  stdout
    .lines()
    .filter_map(|line| line.strip_prefix(prefix))
    .map(str::trim)
    .map(str::to_owned)
    .collect()
}

/// Require exactly one prefixed value in command output.
fn require_one(output: &Output, prefix: &str, label: &str) -> Result<String, BackendError> {
  match parse_values(output, prefix).as_slice() {
    [value] => Ok(value.clone()),
    values => {
      Err(BackendError::ParseError(format!("expected one {label} id, found {}", values.len())))
    }
  }
}

/// Split text into chunks of at most `max` characters.
fn text_chunks(text: &str, max: usize) -> Vec<String> {
  let mut chunks = Vec::new();
  let mut current = String::new();
  let mut length = 0;
  for character in text.chars() {
    if length == max {
      chunks.push(std::mem::take(&mut current));
      length = 0;
    }
    current.push(character);
    length += 1;
  }
  if !current.is_empty() {
    chunks.push(current);
  }
  chunks
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn lua_string_escapes_command_text() {
    assert_eq!(lua_string("say \"hi\"\nnext\\line"), "\"say \\\"hi\\\"\\nnext\\\\line\"");
  }

  #[test]
  fn text_chunks_respect_character_limit() {
    assert_eq!(text_chunks("abcdef", 2), vec!["ab", "cd", "ef"]);
    assert!(text_chunks("", 2).is_empty());
  }

  #[test]
  fn parse_values_ignores_unprefixed_output() {
    let output = Output {
      status: std::process::ExitStatus::default(),
      stdout: b"warning\nMUXRS:SESSION:7\nother\n".to_vec(),
      stderr: Vec::new(),
    };
    assert_eq!(parse_values(&output, SESSION_PREFIX), vec!["7"]);
  }

  fn pane(name: Option<&str>) -> PanePlan {
    PanePlan {
      name: name.map(str::to_owned),
      commands: Vec::new(),
      split: None,
      starting_dir: None,
      env: Vec::new(),
      focus: false,
      environment: Vec::new(),
    }
  }

  fn window(name: &str) -> WindowPlan {
    WindowPlan {
      name: name.to_owned(),
      workspace: None,
      index: None,
      starting_dir: None,
      panes: Vec::new(),
      active: false,
      layout: None,
      command_before: None,
      environment: Vec::new(),
    }
  }

  #[test]
  fn tab_name_is_window_for_first_pane_and_pane_for_later_panes() {
    let window = window("editor");
    assert_eq!(tab_name(&window, Some(&pane(Some("root"))), 0), "editor");
    assert_eq!(tab_name(&window, Some(&pane(Some("split"))), 1), "split");
    assert_eq!(tab_name(&window, Some(&pane(None)), 2), "editor-3");
    assert_eq!(tab_name(&window, None, 0), "editor");
  }

  #[test]
  fn shell_quote_wraps_and_escapes_paths() {
    assert_eq!(shell_quote("/tmp/my dir"), "'/tmp/my dir'");
    assert_eq!(shell_quote("/tmp/it's"), "'/tmp/it'\\''s'");
  }

  #[test]
  fn declares_only_supported_capabilities() {
    let caps = ZmuxBackend::new(Some("test")).capabilities();
    assert!(caps.pane_names);
    assert!(caps.pane_focus);
    assert!(caps.window_working_directories);
    assert!(caps.pane_working_directories);
    assert!(caps.pane_environment_variables);
    assert!(caps.scoped_environment_variables);
    assert!(!caps.layouts);
    assert!(!caps.pane_splits);
  }

  fn plan_with(windows: Vec<WindowPlan>, workspaces: Vec<ZmuxWorkspacePlan>) -> WorkspacePlan {
    WorkspacePlan {
      name: "proj".to_owned(),
      starting_dir: None,
      windows,
      backend: None,
      before_script: None,
      command_before: None,
      environment: Vec::new(),
      zmux_workspaces: workspaces,
    }
  }

  fn workspace(name: &str) -> ZmuxWorkspacePlan {
    ZmuxWorkspacePlan {
      name: name.to_owned(),
      starting_dir: None,
      set_active: false,
    }
  }

  #[test]
  fn resolve_workspaces_defaults_to_main_without_declarations() {
    let plan = plan_with(vec![window("editor")], Vec::new());
    let resolved = resolve_workspaces(&plan).unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].name, "main");
  }

  #[test]
  fn resolve_workspaces_appends_undeclared_references() {
    let mut window = window("editor");
    window.workspace = Some("extra".to_owned());
    let plan = plan_with(vec![window], vec![workspace("work")]);
    let resolved = resolve_workspaces(&plan).unwrap();
    assert_eq!(resolved.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), vec!["work", "extra"]);
  }

  #[test]
  fn resolve_workspaces_rejects_duplicate_names() {
    let plan = plan_with(Vec::new(), vec![workspace("work"), workspace("work")]);
    assert!(resolve_workspaces(&plan).is_err());
  }

  #[test]
  fn tab_env_applies_window_then_pane_overrides() {
    let mut window = window("editor");
    window.environment = vec![("A".into(), "window".into()), ("B".into(), "window".into())];
    let mut pane = pane(None);
    pane.environment = vec![("B".into(), "scoped".into())];
    pane.env = vec![("B".into(), "pane".into()), ("C".into(), "pane".into())];
    assert_eq!(tab_env(&window, Some(&pane)), vec![
      ("A".to_owned(), "window".to_owned()),
      ("B".to_owned(), "pane".to_owned()),
      ("C".to_owned(), "pane".to_owned()),
    ]);
  }

  #[test]
  fn lua_env_option_renders_table_and_omits_empty() {
    assert_eq!(lua_env_option(&[]), "");
    assert_eq!(
      lua_env_option(&[("A B".into(), "x\"y".into())]),
      "env = { [\"A B\"] = \"x\\\"y\" },"
    );
  }
}
