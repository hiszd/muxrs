# Future Features

This document outlines features that would improve muxrs, inspired by feature gaps identified when comparing with tmuxinator and tmuxp.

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

## 2. Multi-Command Panes — ✅ Implemented

Now updated to use `"command": ["cmd1", "cmd2"]` syntax. See `PaneSchema.command: Option<Vec<String>>`.

## 3. Local Project Config (`.muxrs.json`) — ✅ Implemented

Now checks for `./muxrs.json` (or `[PATH]/muxrs.json`) before falling through to git root config. Takes priority when both exist.

---

## 4. Pre-Window Command (`command_before`) — ✅ Implemented

**Implementation**: `session.command_before` and `window.command_before` fields on the respective schema structs. See README for config docs.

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

---

## 6. Per-Window Pre-Command (`command_before`) — ✅ Implemented

**Implementation**: Both `session.command_before` and `window.command_before` are implemented. Execution order per pane: `session.command_before` → `window.command_before` → `pane.command[0]` ... `pane.command[N]`. Both are independently optional.

---

## 7. Before-Script Hook (`before_script`)

### Problem

Some projects require setup before the tmux session can be built: cloning repos, installing dependencies, creating virtualenvs, running database migrations. Currently users must do this manually before running `muxrs`, or hack it into pane commands (which runs inside tmux, not before session creation).

### Proposed Config Change

Add an optional `before_script` field to `ConfigSchema` (session-level):

```json
{
  "session": {
    "name": "my-project",
    "starting_dir": "%selected_directory%"
  },
  "windows": [...],
  "before_script": "./scripts/setup.sh"
}
```

### Spec

- **Type**: `Option<String>` on `ConfigSchema` (not `SessionSchema` — it runs before any tmux interaction).
- **Behavior**: Before creating or attaching to any tmux session, run the specified command via `std::process::Command`. If the command exits with a non-zero status code, abort session creation and print the error. If it exits 0, proceed normally.
- **Working directory**: The resolved session `starting_dir` (or current directory if None).
- **Variable substitution**: The `before_script` value goes through `process()` in `extrapolate()`, so `%selected_directory%` works.
- **Default**: `None` — no script is run.

### Implementation Notes

- Add `before_script: Option<String>` to `ConfigSchema` in `src/config/schema.rs` with `#[serde(default)]`.
- Process in `extrapolate()` (output goes to processed config, not a struct field — or keep it on `ConfigSchema` and process separately).
- In `main.rs`, after config loading/validation but before session creation/attach, execute:

  ```rust
  if let Some(script) = &config.before_script {
      let status = std::process::Command::new("sh")
          .arg("-c")
          .arg(script)
          .status()
          .map_err(|e| format!("Failed to execute before_script: {}", e))?;
      if !status.success() {
          eprintln!("before_script failed with exit code: {:?}", status.code());
          return;
      }
  }
  ```

- Note: The `before_script` runs every time `muxrs` is invoked, including when attaching to an existing session. Users should make their scripts idempotent.

---

## 8. Tmux Options Support (`options` / `options_after`)

### Problem

Users have no way to set tmux window or session options from the config. Features like `synchronize-panes` (typing in all panes simultaneously), `automatic-rename`, `remain-on-exit`, and `main-pane-height` require manual `tmux set-option` commands after session creation. This breaks the "reproducible environment" promise.

### Proposed Config Change

Add optional `options` and `options_after` fields at the window level (and optionally session/server level):

```json
{
  "session": {
    "name": "dev-session",
    "options": {
      "default-shell": "/bin/bash"
    }
  },
  "windows": [
    {
      "name": "logs",
      "panes": [
        { "command": ["tail -f /var/log/syslog"] },
        { "command": ["htop"] }
      ],
      "options": {
        "automatic-rename": false
      },
      "options_after": {
        "synchronize-panes": true
      }
    }
  ]
}
```

### Spec

- **Types**:
  - `options`: `Option<HashMap<String, StringOrBool>>` on `SessionSchema` and `WindowSchema`. Applied before pane creation.
  - `options_after`: `Option<HashMap<String, StringOrBool>>` on `WindowSchema`. Applied after all pane commands are sent.
  - `global_options`: `Option<HashMap<String, StringOrBool>>` on `SessionSchema`. Server-wide options, applied once.
- **Behavior**:
  - `session.global_options`: Run `tmux set-option -g <key> <value>` before anything else.
  - `session.options`: Run `tmux set-option -t <session> <key> <value>` after session creation.
  - `window.options`: Run `tmux set-window-option -t <session>:<window> <key> <value>` after window creation (before pane splits).
  - `window.options_after`: Run `tmux set-window-option -t <session>:<window> <key> <value>` after all pane commands and layout are applied.
- **Value types**: Strings (e.g., `"main-pane-height": "67%"`) and booleans (e.g., `"synchronize-panes": true`) both need to serialize correctly. Use `serde_json::Value` or a custom enum.
- **Default**: `None` — no options are set.

### Implementation Notes

- Add `global_options`, `options`, `options_after` fields to the relevant schema structs. Use `serde_json::Value` for values to accept both strings and booleans, or define a custom enum.
- Tmux CLI mapping:
  ```rust
  fn set_option(session: &str, key: &str, value: &serde_json::Value) { ... }
  fn set_window_option(session: &str, window: usize, key: &str, value: &serde_json::Value) { ... }
  ```
- For boolean values, tmux expects `on`/`off` (not `true`/`false`). Convert in the tmux command layer.
- Order of operations per window:
  1. `set-window-option` for `window.options`
  2. Create panes
  3. Send commands (`session.command_before`, `window.command_before`, `pane.command`)
  4. Apply layout
  5. `set-window-option` for `window.options_after`

---

## 9. Per-Pane Focus

### Problem

Currently, `set_active` on a window selects that window after session creation, but there's no way to focus a specific pane within a window. If a user has a multi-pane layout (e.g., editor + terminal + tests), they must manually navigate to the desired pane after session creation.

### Proposed Config Change

Add an optional `focus` field to `PaneSchema`:

```json
{
  "windows": [
    {
      "name": "dev",
      "layout": "main-vertical",
      "panes": [
        { "command": ["nvim"], "focus": true },
        { "command": ["npm run dev"] },
        { "command": ["tail -f logs/app.log"] }
      ]
    }
  ]
}
```

### Spec

- **Type**: `Option<bool>` on `PaneSchema`.
- **Behavior**: If `focus: true` on a pane, after all pane commands and layout for that window are applied, select that pane via `tmux select-pane -t session:window.pane_index`.
- **Precedence**: Only one pane per window can be focused. If multiple panes have `focus: true`, the last one wins (or first — document whichever).
- **Default**: `None` / `false` — pane is not explicitly selected; tmux defaults to the first pane.

### Implementation Notes

- Add `focus: Option<bool>` to `PaneSchema` in `src/config/schema.rs` with `#[serde(default)]`.
- In `main.rs`, after the pane loop and layout application for each window, iterate panes and call `tmux select-pane` for the one with `focus: true`.
- Pane indices in tmux are 0-based by default (affected by `pane-base-index`). Query at session creation time or use relative indexing.
- Alternative: track the pane index during creation (first pane = 0, each split increments).

---

## 10. Environment Variables

### Problem

Users often need to set environment variables for their development environment (e.g., `DJANGO_SETTINGS_MODULE`, `NODE_ENV`, `DATABASE_URL`). Currently there's no way to define them in the config — users must set them manually or in shell rc files, which breaks reproducibility.

### Proposed Config Change

Add an optional `environment` field at session, window, and pane levels:

```json
{
  "session": {
    "name": "my-app",
    "starting_dir": "%selected_directory%",
    "environment": {
      "DJANGO_SETTINGS_MODULE": "my_app.settings.local",
      "NODE_ENV": "development",
      "DATABASE_URL": "postgres://localhost:5432/my_app"
    }
  },
  "windows": [
    {
      "name": "server",
      "environment": {
        "DJANGO_SETTINGS_MODULE": "my_app.settings.staging"
      },
      "panes": [
        { "command": ["uv run ./manage.py runserver"] },
        {
          "command": ["psql $DATABASE_URL"],
          "environment": {
            "PGPASSWORD": "dev-password"
          }
        }
      ]
    }
  ]
}
```

### Spec

- **Type**: `Option<HashMap<String, String>>` on `SessionSchema`, `WindowSchema`, and `PaneSchema`.
- **Behavior**: Before executing commands in a pane, set the specified environment variables in that pane's shell via the tmux environment (`tmux set-environment -t session:window.pane <key> <value>`). Variables cascade: session env vars are set for all panes, window env vars override session for that window's panes, pane env vars override both for that specific pane.
- **Variable substitution**: Both keys and values go through `process()` in `extrapolate()`, so values like `%selected_directory%/data` work.
- **Default**: `None` — no additional environment variables are set.

### Implementation Notes

- Add `environment: Option<HashMap<String, String>>` to `SessionSchema`, `WindowSchema`, and `PaneSchema` with `#[serde(default)]`.
- Process through `extrapolate()` in `postprocess.rs`.
- In `main.rs`, before sending commands to a pane, set the environment:

  ```rust
  // Set session env vars
  for (key, value) in &config.session.environment.unwrap_or_default() {
      tmux::command::set_environment(&config.session.name, None, key, value)?;
  }
  // Override with window env vars
  for (key, value) in &window.environment.unwrap_or_default() {
      tmux::command::set_environment(&config.session.name, Some(window_idx), key, value)?;
  }
  // Override with pane env vars
  for (key, value) in &pane.environment.unwrap_or_default() {
      tmux::command::set_environment(&config.session.name, Some(window_idx), key, value)?;
  }
  ```

- New tmux commands needed: `tmux set-environment -t session_name [-w] key value` (for session-level, uses `-t session_name` without window; for window/pane-level, uses `-t session_name:window_idx`).
- Tmux `set-environment` supports `-r` to mark as ready for removal.
- Note: Environment variables set via `set-environment` are available to processes started in the session/window/pane, but **not** to already-running processes. Set env vars **before** sending commands to the pane.
