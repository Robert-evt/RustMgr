# Contributing to RustMgr

Thank you for your interest in contributing to **RustMgr**!

## Development Setup

1. Ensure you are on Windows 10/11 with the [Rust toolchain](https://rustup.rs/) installed.
2. Clone the repository and verify the build:
   ```powershell
   cargo check
   cargo test
   ```

## Guidelines

- Keep external dependencies minimal — RustMgr intentionally uses `windows-sys` directly without heavy UI frameworks.
- Preserve both **Russian** and **English** strings in `src/i18n.rs` / `Lang::pick(...)` when adding UI text.
- Avoid leaving compiler warnings (`cargo check` should stay clean).
- Test DPI scaling and both **Dark** and **Light** themes for any UI changes.

## Pull Requests

1. Fork the repository and create a feature branch from `main`.
2. Make focused, well-tested changes.
3. Open a Pull Request describing what changed and why.
