# muxrs

A fast terminal workspace manager written in Rust, inspired by tmuxinator.

muxrs quickly launches and configures complex, reproducible development environments.
It reads `muxrs.json` from the git root or XDG config directory and creates a
workspace through tmux or Herdr with custom windows/tabs, panes, directories,
and startup commands.

---

## Key Features

- **Git-aware**: Automatically detects git repository root to locate config files
- **Flexible configuration**: Reads global defaults plus local config from a specified path, git root, or XDG config directory
- **Multiple windows & panes**: Configure complex layouts with startup commands
- **Variable extrapolation**: Use dynamic variables like `%current_directory%` in configs
- **Automatic fallback**: Falls back to `~/.config/muxrs/muxrs.json` when no config found
- **Multiple backends**: Supports tmux and Herdr with a shared workspace configuration
- **Safe workspace prompts**: Prompts before replacing an existing workspace and avoids rerunning startup commands by default
- **Self-configuring**: Creates default config automatically if none exists
- **Verify mode**: Validate config without creating a session
- **Populate mode**: Generate default config file from command line
- **Shell completions**: Tab-completion for bash, zsh, and fish

---

## Installation

### Using Cargo

```bash
cargo install --git https://github.com/hiszd/muxrs
```

---

## Usage

### Command Line Flags

Based on the available command-line arguments:

 | Flag | Short | Description |
 | ------ | ------- | ------------- |
 | `--config <PATH>` | `-c` | Path to the configuration file (muxrs.json) |
 | `--no-git` | `-g` | Disable git mode (default: git mode is enabled) |
 | `--debug` | `-d` | Enable debug logging (shows INFO-level messages) |
 | `--no-fallback` | `-f` | Disable falling back to the default config in XDG_CONFIG_HOME |
 | `--no-attach` | `-a` | Don't attach to the workspace after it is created |
 | `--if-exists <POLICY>` | | What to do when the configured workspace exists: `prompt` (default), `reuse`, `fail`, or Herdr-only `replace`; `reconcile` is reserved for future support |
 | `--backend <BACKEND>` | | Select the backend: `tmux` (default) or `herdr` |
 | `--verify` | `-v` | Check the config file for validity instead of creating the session |
 | `--populate` | `-p` | Populate the config file with default values |
 | `--completions <SHELL>` | (long only) | Generate shell completions and exit (bash, zsh, fish) |
 | `PATH` | (positional) | The path to the working directory |

**Note on `--no-git`:** By default, muxrs looks for the git repository root to locate the config file. Use `--no-git` to disable this behavior and use the specified path or current directory directly.

### Basic Usage

```bash
# Create session from config in git root
muxrs

# Create session with specific path
muxrs /path/to/project

# Use a specific config file
muxrs --config /path/to/muxrs.json

# Verify config without creating session
muxrs --verify

# Generate a default config file
muxrs --populate --config ./muxrs.json

# Fail instead of reusing an existing workspace
muxrs --if-exists fail

# Use Herdr without launching its client
muxrs --backend herdr --no-attach

# Generate shell completions
muxrs --completions bash  # bash
muxrs --completions zsh   # zsh
muxrs --completions fish  # fish
```

By default muxrs prompts when a workspace with the configured name already
exists. Press Enter or answer no to reuse it; answer yes to replace it when the
selected backend supports replacement. Use `--no-attach` to leave the workspace
detached; this does not change the existence policy.

### Backends

muxrs uses tmux by default. Select Herdr explicitly with `--backend herdr`, set
`MUXRS_BACKEND=herdr`, or set `"backend": "herdr"` in either the global or local
configuration. The local configuration overrides the global configuration. The
precedence is:

```text
--backend > MUXRS_BACKEND > merged config.backend (local over global) > tmux
```

Backend names are case-insensitive. Herdr must be installed and available in
`PATH` when the Herdr backend is selected. muxrs maps a session to a Herdr
workspace, a window to a Herdr tab, and a pane to a Herdr pane.

`--no-attach` is independent of `--if-exists`: it creates or reuses the
workspace without launching the backend client. The supported policies are `prompt` (default), `reuse`, and `fail` for all
backends, plus Herdr-only `replace`. `prompt` asks whether to replace an
existing workspace, with reuse as the default answer. `reconcile` remains
reserved for future support. Herdr replacement closes the existing workspace and recreates it, so it
can terminate running pane processes.

Herdr workspace labels are not guaranteed to be unique. If multiple workspaces
match the configured name, muxrs reports an ambiguity instead of selecting one
arbitrarily. For projects with intentionally colliding visible names, use a
collision-resistant name such as `%selected_directory_short%-%project_hash_short%`.

---

## Configuration File

### Config Location Priority

muxrs always loads `~/.config/muxrs/global.jsonc` when it exists and uses it as a
base configuration. The local `muxrs.json` is then merged on top, so local
values override global values.

The local file is resolved in this order:

1. Path specified by `--config` flag
2. `[git_root]/muxrs.json` (if git mode is enabled)
3. `[specified_path]/muxrs.json` (if path is provided)
4. `~/.config/muxrs/muxrs.json` (fallback, unless `--no-fallback` is set)

### Global Configuration

The optional global defaults file is:

```text
~/.config/muxrs/global.jsonc
```

It uses JSONC, so `//` and `/* ... */` comments are supported. The matching
JSON Schema is available at `config/global.schema.json`.

To populate the global config and its schema from the repository examples:

```bash
mkdir -p ~/.config/muxrs
cp config/global.jsonc config/global.schema.json ~/.config/muxrs/
```

The config contains a relative `"$schema": "./global.schema.json"` reference,
so JSON language servers can find the schema beside the config file. Then edit
`~/.config/muxrs/global.jsonc` and choose either `"tmux"` or `"herdr"` for
`backend`. The file is intentionally small and currently contains only
cascading user-level settings.
Currently, that is the default `backend`. Session names, starting directories,
windows, panes, commands, layouts, and environment variables remain local to a
project. The standard fallback workspace at
`~/.config/muxrs/muxrs.json` remains unchanged and is still used when no local
project config is found.

For example, to make Herdr the global default, edit the populated file to:

```jsonc
{
  "backend": "herdr"
}
```

A project can opt back into tmux with its local `muxrs.json`; the local value
always wins over the global default:

```json
{
  "backend": "tmux"
}
```

### Configuration Schema

```json
{
  "session": {
    "name": "session_name",
    "starting_dir": "/optional/starting/directory"
  },
  "windows": [
    {
      "name": "window_name",
      "starting_dir": "/optional/window/directory",
      "focus": true,
      "panes": [
        {
          "command": ["nvim"],
          "is_vertical_split": false
        }
      ]
    }
  ]
}
```

### Schema Fields

**SessionSchema:**

- `name` (required): Name of the workspace/session
- `starting_dir` (optional): Default starting directory for windows
- `command_before` (optional): Command to run in every pane before its specific commands (e.g., `"nvm use 20"`). Windows can override/append with their own `command_before` field
- `environment` (optional): Object of environment variables to set for all panes (e.g., `{ "NODE_ENV": "production" }`). Windows and panes can override these.

**ConfigSchema:**

- `backend` (optional): Backend selector (`tmux` or `herdr`). Backend selection precedence is `--backend` > `MUXRS_BACKEND` > config > `tmux`. Selector names are case-insensitive. Invalid CLI selectors fail; invalid environment selectors are ignored; invalid config selectors warn and fall back to `tmux`. In `--verify` mode, every invalid selector produces a warning but verification still succeeds.

**WindowSchema:**

- `name` (required): Name of the window
- `starting_dir` (optional): Starting directory for this window (overrides session default)
- `focus` (optional): If true, selects this window after session creation (also accepts legacy key `set_active`)
- `command_before` (optional): Per-window command to run before each pane's commands (runs after session-level `command_before`)
- `environment` (optional): Object of environment variables for this window's panes (overrides session-level vars with the same key)
- `panes` (optional): Array of pane configurations

**PaneSchema:**

- `command` (optional): Array of commands to execute sequentially in the pane (e.g., `["nvim"]` or `["npm install", "npm run dev"]`)
- `is_vertical_split` (optional): If true, split vertically; otherwise horizontal
- `starting_dir` (optional): Working directory for this pane
- `env` (optional): Environment variables for the pane's launched process. Herdr
  supports this directly; tmux rejects pane environment configuration as
  unsupported.
- `focus` (optional): If true, focuses this pane after all panes are created
- `environment` (optional): Object of environment variables for this specific pane (overrides both session and window vars with the same key)

---

## Configuration Examples

### Basic Example

```json
{
  "session": {
    "name": "my-project",
    "starting_dir": "/home/user/projects/my-project"
  },
  "windows": [
    {
      "name": "editor",
      "panes": [
        { "command": "nvim" }
      ]
    },
    {
      "name": "terminal"
    }
  ]
}
```

### Multi-Pane Example

```json
{
  "session": {
    "name": "dev",
    "starting_dir": "/home/user/project"
  },
  "windows": [
    {
      "name": "server",
      "starting_dir": "/home/user/project/server",
      "panes": [
        { "command": ["npm run dev"] },
        { "command": ["git status"], "is_vertical_split": true }
      ]
    },
    {
      "name": "client",
      "starting_dir": "/home/user/project/client",
      "panes": [
        { "command": "npm run dev" }
      ]
    }
  ]
}
```

### Multiple Windows with Active Selection

```json
{
  "session": {
    "name": "work",
    "starting_dir": "/home/user/work"
  },
  "windows": [
    {
      "name": "editor",
      "focus": true,
      "panes": [{ "command": "nvim" }]
    },
    {
      "name": "tests",
      "panes": [{ "command": ["npm test -- --watch"] }]
    },
    {
      "name": "terminal"
    }
  ]
}
```

### Environment Variables

```json
{
  "session": {
    "name": "my-app",
    "starting_dir": "%selected_directory%",
    "environment": {
      "NODE_ENV": "development",
      "DATABASE_URL": "postgres://localhost:5432/my_app"
    }
  },
  "windows": [
    {
      "name": "server",
      "environment": {
        "NODE_ENV": "staging"
      },
      "panes": [
        { "command": ["uv run ./manage.py runserver"] },
        {
          "command": ["psql $DATABASE_URL"],
          "environment": {
            "PGPASSWORD": "dev-pass"
          }
        }
      ]
    }
  ]
}
```

Environment variables cascade: session-level vars are set for all panes, window-level vars override session for that window's panes, and pane-level vars override both for that specific pane.

### JSON Schema (IDE Autocompletion)

A `muxrs-schema.json` file is included in the repository for IDE autocompletion and validation. When you generate a config via `--populate`, the `$schema` field is automatically included.

**Manual — local reference:**
```json
{
  "$schema": "./muxrs-schema.json",
  "session": { ... }
}
```

**Manual — remote URL (no local file needed):**
```json
{
  "$schema": "https://raw.githubusercontent.com/hiszd/muxrs/main/muxrs-schema.json",
  "session": { ... }
}
```

Configs generated with `--populate` include the remote URL automatically.

> **Note:** `serde` ignores unknown fields by default, so `$schema` is silently discarded during deserialization. Adding it won't cause errors.

---

## Default Configuration

When no config file is found and fallback is enabled, muxrs automatically creates and uses this default configuration:

```json
{
  "session": {
    "name": "%selected_directory_short%",
    "starting_dir": "%selected_directory%"
  },
  "windows": [
    {
      "name": "nvim",
      "starting_dir": null,
      "focus": true,
      "panes": [
        {
          "command": ["nvim"],
          "is_vertical_split": null,
          "focus": null
        }
      ]
    },
    {
      "name": "terminal",
      "starting_dir": null,
      "focus": null,
      "panes": null
    }
  ]
}
```

This creates a session named after your current directory with two windows: an nvim editor (focused) and a terminal.

---

## Variable Extrapolation

muxrs supports dynamic variables in config values that are processed at runtime:

 | Variable | Description |
 | ---------- | ------------- |
 | `%current_directory%` | Current working directory |
 | `%current_directory_short%` | Basename of current directory |
 | `%selected_directory%` | Path from CLI argument or current directory |
 | `%selected_directory_short%` | Basename of selected directory |
 | `%project_hash%` | Stable SHA-256 hash of the canonical project root |
 | `%project_hash_short%` | First 12 characters of the project hash |

### Example with Variables

```json
{
  "session": {
    "name": "%selected_directory_short%",
    "starting_dir": "%selected_directory%"
  },
  "windows": [
    {
      "name": "editor",
      "starting_dir": "%selected_directory%",
      "panes": [{ "command": "nvim" }]
    },
    {
      "name": "terminal"
    }
  ]
}
```

When run from `/home/user/projects/my-app`:

- Session name becomes: `my-app`
- Starting directory becomes: `/home/user/projects/my-app`

To opt into a collision-resistant name while keeping the regular project name visible:

```json
{
  "session": {
    "name": "%selected_directory_short%-%project_hash_short%",
    "starting_dir": "%selected_directory%"
  }
}
```

The project hash is based on the canonical Git root when Git mode is enabled,
or the canonical selected directory otherwise. Existing names are never changed
automatically.

---

## Herdr-specific pane configuration

Herdr supports pane-level working directories and environment variables:

```json
{
  "backend": "herdr",
  "session": {
    "name": "my-project",
    "starting_dir": "/home/user/projects/my-project"
  },
  "windows": [{
    "name": "tests",
    "panes": [{
      "command": "cargo test",
      "starting_dir": "/home/user/projects/my-project/tests",
      "env": {
        "RUST_LOG": "debug"
      }
    }]
  }]
}
```

The same schema is shared across backends. tmux supports pane working
directories, but pane environment variables are rejected as unsupported rather
than silently ignored.

---

## Comparison with tmuxinator

muxrs is similar to tmuxinator but with several advantages:

- **Written in Rust**: Faster startup and execution
- **Git integration**: Automatic git root detection
- **Variable extrapolation**: Dynamic config values based on current/selected directory
- **XDG compliance**: Follows XDG Base Directory specification for config storage
- **No Ruby dependency**: Pure Rust binary, easier to distribute

---

## Shell Completions

muxrs provides tab-completion for bash, zsh, and fish.

### Dynamic generation (recommended)

Add to your shell's config file to generate completions on the fly:

```bash
# bash (~/.bashrc)
source <(muxrs --completions bash)

# zsh (~/.zshrc)
source <(muxrs --completions zsh)

# fish (~/.config/fish/config.fish)
muxrs --completions fish | source
```

### Pre-generated scripts

Pre-generated completion scripts are also available in the `completions/` directory:

```bash
# bash
source completions/muxrs.bash

# zsh
source completions/muxrs.zsh

# fish
source completions/muxrs.fish
```

---

## Requirements

- Rust (for building)
- tmux (required only when using the tmux backend; default)
- Herdr (required only when using the Herdr backend, and must be accessible in `PATH`)
- Git (optional, only if using git mode)

For Herdr installation and CLI details, see the [Herdr installation
and CLI documentation](https://herdr.dev/docs/).

---

## License

This project is licensed under the GNU General Public License v3.0 - see the [LICENSE](LICENSE) file for details.

### GPL v3 Summary

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.
