# Future Features

This document outlines features that would improve muxrs, inspired by feature gaps identified when comparing with tmuxinator.

---

## 1. Window Layout

### Problem

Currently, all panes within a window are split in the order they appear in the config, with no control over the final arrangement. The user gets whatever layout results from the sequence of `split-window` calls (alternating horizontal/vertical based on `is_vertical_split`). There's no way to say "I want a large pane on the left and small ones stacked on the right" without manually rearranging in tmux after session creation.

### Proposed Config Change

Add an optional `layout` field to `WindowSchema` in `src/config/schema.rs`:

```json
{
  "windows": [
    {
      "name": "editor",
      "layout": "main-vertical",
      "panes": [
        { "command": "nvim", "is_vertical_split": true },
        { "command": "npm run dev" },
        { "command": "git log --oneline --graph" }
      ]
    }
  ]
}
```

### Spec

- **Type**: `Option<String>` on `WindowSchema`
- **Valid values**: Any tmux layout string. Common built-in layouts: `even-horizontal`, `even-vertical`, `main-horizontal`, `main-vertical`, `tiled`. Also accepts custom layout strings copied from `tmux list-windows`.
- **Behavior**: If `layout` is `Some(...)`, call `tmux select-layout -t session:window <layout>` after all panes have been created in that window.
- **Precedence**: Layout is applied after all pane splits and commands are executed for the window. If layout results in fewer visible panes than total panes, tmux side-steps excess panes (normal tmux behavior).
- **Default**: `None` — no layout command is sent; tmux uses its default split-based layout.

### Implementation Notes

- Location: Add the field to `WindowSchema`, `serde(default)` so existing configs don't break.
- Location: In `main.rs`, after the pane loop for each window (after `send_keys` calls, around line 287), add:

  ```rust
  if let Some(layout) = &window.layout {
      match session.select_layout(window_idx, layout) {
          Ok(_) => tracing::info!("Applied layout {} to window {}", layout, window.name),
          Err(e) => tracing::error!("Failed to apply layout: {}", e),
      }
  }
  ```

- New method on `Session`: `select_layout(window_index: usize, layout: &str)` calling `command::select_layout(session_name, window_index, layout)`.
- New command: `tmux select-layout -t session_name:window_index layout_name`.
- The `index` in `WindowSchema` (already implemented) determines the target window index for the layout command.

---

## 2. Multi-Command Panes

### Problem

Each pane currently accepts only a single `command` string. To run multiple commands in a pane, users must chain them with `&&` or `;` in a single string, which is fragile (e.g., quoting issues, conditional logic). tmuxinator supports an array form where multiple commands are sent sequentially via `send-keys`.

### Proposed Config Change

Allow `command` to accept either a single string or an array of strings. In JSON terms:

```json
{
  "panes": [
    { "command": "nvim" },
    { "command": ["cd ~/project", "npm install", "npm run dev"] }
  ]
}
```

### Spec

- **Type change**: `PaneSchema.command` changes from `Option<String>` to a custom enum or use `serde_json::Value` for flexibility. Recommended approach: use serde's `#[serde(untagged)]` enum:

  ```rust
  #[derive(Serialize, Deserialize, Debug, Clone)]
  #[serde(untagged)]
  pub enum CommandSpec {
      Single(String),
      Multiple(Vec<String>),
  }
  ```

  Then `PaneSchema.command` becomes `Option<CommandSpec>`.

- **Behavior**: 
  - `Single(cmd)` — behaves exactly as today: one `send-keys` call.
  - `Multiple(cmds)` — iterates over each command in order, calling `send_keys` for each. Each command gets `C-m` (Enter) appended, so the pane executes them sequentially.
- **Backward compatibility**: `serde(untagged)` handles both `"command": "nvim"` and `"command": ["cmd1", "cmd2"]` transparently. Old configs continue to work unchanged.
- **Default**: `None` — no command is sent, pane opens at shell prompt.

### Implementation Notes

- Define `CommandSpec` in `src/config/schema.rs`.
- In `main.rs`, the pane command loop (around line 277) would become:

  ```rust
  if let Some(cmd_spec) = &pane.command {
      match cmd_spec {
          CommandSpec::Single(cmd) => {
              session.send_keys(window, cmd, Some(j))?;
          }
          CommandSpec::Multiple(cmds) => {
              for cmd in cmds {
                  session.send_keys(window, cmd, Some(j))?;
              }
          }
      }
  }
  ```

- The `extrapolate()` function in `postprocess.rs` needs to handle `CommandSpec` — only variable-substitute string values inside it, not the enum wrapper.

---

## 3. Local Project Config (`.muxrs.json`)

### Problem

Currently, muxrs looks for config files in git root or XDG config directories. There's no way to commit a shared `muxrs.json` directly in a project repository. Teams must each configure their own copy, or rely on git root detection which requires a git repo.

### Proposed Config Resolution Change

Add a new resolution step: if a file named `muxrs.json` exists in the current working directory (or the directory specified by the `PATH` argument), use it. This takes priority over everything except `--config`.

### Spec

- **Resolution order** (updated from current):
  1. Path specified by `--config` flag (highest priority)
  2. `./muxrs.json` in the working directory or specified PATH (NEW)
  3. `[git_root]/muxrs.json` (if git mode is enabled)
  4. `~/.config/muxrs/muxrs.json` (fallback, unless `--no-fallback` is set)

- **Behavior**: When no `--config` is given, before searching git root, check if `<cwd_or_path>/muxrs.json` exists. If it does, use it.
- **Scope**: This is a config resolution change in `get_config_path()` or `get_config()` in `src/config.rs`. No schema changes needed.
- **Priority over git root**: Local config wins over git root config. This allows per-project overrides even within a git repo.
- **Gitignore**: Teams add `muxrs.json` to their repo. It's just a config file.

### Implementation Notes

- In `get_config_path()` (`src/config.rs`), add a new branch or early check after the `ConfigConf::Config(c)` match arm.
- The directory to check: if `args.path` is `Some(p)`, check `<p>/muxrs.json`. Otherwise, check `./muxrs.json` (resolve with `resolve_path`).
- Add a simple `exists_file` check before falling through to the git root / fallback logic.
- Update the `--populate` flag to optionally write to the local `muxrs.json` if no `--config` is given.

---

## 4. Pre-Window Command

### Problem

When using language version managers (rbenv, nvm, pyenv), virtual environments, or setting environment variables, the same command often needs to run in every pane of a window (e.g., `nvm use 20` or `source .venv/bin/activate`). Currently, users must repeat these in every pane's `command` field, which is verbose and error-prone.

### Proposed Config Change

Add optional `pre_window` field at the session level:

```json
{
  "session": {
    "name": "my-project",
    "starting_dir": "~/project",
    "pre_window": "nvm use 20"
  },
  "windows": [
    {
      "name": "editor",
      "panes": [
        { "command": "nvim" },
        { "command": "npm test -- --watch" }
      ]
    }
  ]
}
```

This would send `nvm use 20` to each pane before `nvim` or `npm test` is executed.

### Spec

- **Type**: `Option<String>` on `SessionSchema`.
- **Behavior**: Before sending any pane's `command`, send the `pre_window` command to that pane. It runs for **every** pane in **every** window.
- **Scope**: Session-level only (not per-window). Keeps it simple. User can use `&&` chaining if a per-window variant is needed.
- **Variable substitution**: The `pre_window` value goes through `process()` in `extrapolate()`, so variables like `%selected_directory%` work.
- **Default**: `None` — no pre-command is sent.

### Implementation Notes

- Add `pre_window: Option<String>` to `SessionSchema` in `src/config/schema.rs`.
- In `src/config/postprocess.rs`, process `session.pre_window` through `process()` in `extrapolate()`.
- In `main.rs`, in the pane command loop (around line 277), before sending `pane.command`, check if `config.session.pre_window` is `Some` and send it first:

  ```rust
  // Before pane command
  if let Some(pre) = &config.session.pre_window {
      session.send_keys(window, pre, Some(j))?;
  }
  // Then send pane command
  if let Some(cmd_spec) = &pane.command {
      ...
  }
  ```

- Note: This means for each pane in each window, the `pre_window` command runs before the pane's specific commands.

---

## 5. Shell Completions

### Problem

muxrs currently has no tab-completion support. Users must remember all CLI flags (`--config`, `--no-git`, `--no-attach`, etc.) and any path arguments manually. This is a polish issue that affects day-to-day usability.

### Spec

**Target shells**: bash and zsh initially (covers ~95% of users). fish can follow.

**Generated completions** should include:
- All CLI flags: `--config`, `--no-git`, `--debug`, `--no-fallback`, `--no-attach`, `--verify`, `--populate`
- Short flags: `-c`, `-g`, `-d`, `-f`, `-a`, `-v`, `-p`
- `--config`: file path completion (existing files with `.json` extension)
- `PATH` argument: directory path completion

**Delivery**: Provide a `completions/` directory in the repo with pre-generated completion scripts, plus a CLI flag `muxrs --completions <shell>` that prints the completion script to stdout (for easy sourcing):

```bash
# In .bashrc or .zshrc:
source <(muxrs --completions bash)
```

### Implementation Notes

- Use `clap_complete` crate (already works with clap v4 which is what muxrs uses). Add it as a dependency.
- In `main.rs`, add handling for `--completions` flag:

  ```rust
  // Very early in main(), before other logic:
  if let Ok(shell) = std::env::var("MUXRS_COMPLETIONS") {
      // Alternative: a --completions CLI argument
  }
  ```

  Better approach: add a `--completions <SHELL>` argument to `Args`:

  ```rust
  /// Generate shell completions and exit.
  #[arg(long)]
  pub completions: Option<String>,
  ```

  Then in `main()`:

  ```rust
  if let Some(shell) = &args.completions {
      let app = Args::command();
      let shell_var = match shell.as_str() {
          "bash" => clap_complete::Shell::Bash,
          "zsh" => clap_complete::Shell::Zsh,
          "fish" => clap_complete::Shell::Fish,
          _ => {
              eprintln!("Unknown shell: {}. Supported: bash, zsh, fish", shell);
              return;
          }
      };
      clap_complete::generate(shell_var, &mut app.clone(), "muxrs", &mut std::io::stdout());
      return;
  }
  ```

- Add `clap_complete` dependency to `Cargo.toml` (it's developed alongside clap).
- Pre-generated scripts in `completions/` can be sourced directly by users who don't want to run the binary just for completions.
