# Contributing to rusdu

Thank you for your interest in contributing to `rusdu`!

## Development Setup

`rusdu` targets stable Rust (`rust-version = "1.85"` in `Cargo.toml`) and ships a `rust-toolchain.toml` so `rustfmt` and `clippy` are installed automatically.

Default builds use **pure Rust** dependencies (plus standard OS FFI bindings on Unix/Windows). Optional allocator support is gated behind `--features mimalloc`.

## Common Commands

```bash
# Format code
cargo fmt --all

# Check formatting (enforced in CI)
cargo fmt --all -- --check

# Run Clippy lints (enforced in CI)
cargo clippy --all-targets -- -D warnings

# Run all unit, CLI, TUI, and regression tests
cargo test

# Run Criterion benchmarks
cargo bench
```

## Architecture Overview

- `src/cli.rs`: `lexopt`-based CLI parser and `CliError`.
- `src/config.rs`: `config.toml` and `ncdu` config file loading.
- `src/tree/`: Arena-allocated `TreeArena`, `TreeNode`, and recursive stats aggregation.
- `src/scan/`: Single-threaded and parallel (`jwalk`) directory traversal, exclusions, and platform metadata.
- `src/export/`: Streaming `ncdu`-compatible JSON and `ncdu 2.x` CBOR binary import/export with Zstandard compression.
- `src/ui/`: `ratatui` TUI state, input handling, modals, file preview, fuzzy search, and extension analytics.
