# Contributing to muxrs

Thank you for your interest in contributing to muxrs! This document provides guidelines and instructions for contributing.

## Table of Contents

- [Development Setup](#development-setup)
- [Running Tests](#running-tests)
- [Code Style Guidelines](#code-style-guidelines)
- [Submitting Changes](#submitting-changes)
- [Reporting Issues](#reporting-issues)

---

## Development Setup

### Prerequisites

- Rust (latest stable recommended)
- tmux (required for the default backend)
- Herdr (required for the live Herdr validator)
- Git (optional, only if using git mode)

### Building from Source

```bash
git clone https://github.com/[username]/muxrs.git
cd muxrs
cargo build
```

### Using just

A [`justfile`](justfile) is provided with common tasks:

```bash
just build    # compile and regenerate muxrs-schema.json
just test     # build + fmt + clippy
just push     # test + git push
```

### Running the Project

```bash
# After building
cargo run -- --help

# Or directly
./target/debug/muxrs --help
```

---

## Running Tests

### Run All Tests

```bash
cargo test
```

### Run Specific Tests

```bash
# Run a specific test
cargo test test_name

# Run tests in a specific module
cargo test config::tests
```

### Check Code Quality

```bash
# Run clippy for linting
cargo clippy

# Check formatting
cargo fmt --check

# Format code
cargo fmt
```

### Live Herdr validation

When Herdr is installed, build and run the isolated live validator:

```bash
cargo build --bins
cargo run --bin herdr_validate
```

The validator creates a unique named Herdr session and temporary project. It
checks lifecycle, layout, reuse/fail policies, pane cwd/environment behavior,
cleanup, and concurrent creation, then removes only the session and project it
created. Use `--keep` to inspect a failed run. Never provide a session name
belonging to another user or an existing Herdr session.

---

## Code Style Guidelines

### Rust Conventions

- Follow standard Rust conventions (use `cargo fmt` before committing)
- Run `cargo clippy` and address any warnings
- Use meaningful variable and function names
- Add documentation comments (`///` for items, `//!` for modules)

### Function Size

Breaking up large functions is only acceptable when:
- The function is too large because of code duplication
- A shared function could be created to take its place

Do NOT break up functions simply to reduce line count if:
- The function has a single, clear responsibility
- Breaking it up would reduce readability
- The flow would become harder to follow

**Example:** The `main()` function in `src/main.rs` is long but has a single responsibility (orchestrating the tmux session creation). It should only be refactored if code duplication is identified that could be extracted into shared helper functions.

### Documentation

- Add `///` doc comments to all public functions, structs, and enums
- Add `//!` module-level documentation
- Explain the "why" not just the "what" in complex code sections
- Document error types and their meanings

### Error Handling

- Use `Result<T, E>` for operations that can fail
- Avoid `.unwrap()` - use `?` or proper error handling instead
- Use `tracing` for internal logging (not `println!`)
- Keep `println!` only for user-facing messages

---

## Submitting Changes

### Pull Request Process

1. Fork the repository
2. Create a feature branch (`git checkout -b feature/amazing-feature`)
3. Make your changes
4. Run tests: `cargo test`
5. Run lints: `cargo clippy` and `cargo fmt`
6. Commit your changes with a clear commit message
7. Push to your fork (`git push origin feature/amazing-feature`)
8. Open a Pull Request

### Commit Message Conventions

Use clear, descriptive commit messages:

```
feat: add support for custom tmux options

- Added ability to specify custom tmux options in config
- Updated documentation with examples
- Added tests for new functionality
```

**Commit Types:**
- `feat`: New feature
- `fix`: Bug fix
- `docs`: Documentation changes
- `style`: Code style/formatting changes
- `refactor`: Code refactoring without feature changes
- `test`: Adding or updating tests
- `chore`: Maintenance tasks

---

## Reporting Issues

### Bug Reports

When reporting a bug, please include:
- Rust version (`rustc --version`)
- tmux version (`tmux -V`)
- Operating system
- Steps to reproduce
- Expected vs actual behavior
- Any relevant error messages

### Feature Requests

For feature requests, please describe:
- What problem the feature would solve
- How you envision it working
- Any alternatives you've considered

---

## License

By contributing to muxrs, you agree that your contributions will be licensed under the GNU General Public License v3.0, the same license as the project itself.

---

## Questions?

If you have questions about contributing, feel free to open an issue with the "question" label.

Thank you for contributing to muxrs! 
