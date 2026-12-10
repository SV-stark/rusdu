//! `rusdu` — a fast, cross-platform Rust rewrite of `ncdu` (NCurses Disk Usage).
//!
//! ## Modules
//! - [`cli`]: Command-line argument parsing and validation.
//! - [`config`]: Configuration file loading (`config.toml` and `ncdu` config files).
//! - [`error`]: Typed library error definitions ([`RusduError`]).
//! - [`export`]: Streaming `ncdu`-compatible JSON and `ncdu 2.x` CBOR binary import/export with Zstandard compression.
//! - [`format`]: Human-readable size formatting (binary and SI units).
//! - [`scan`]: Single-threaded and parallel directory traversal, filtering, and platform metadata.
//! - [`tree`]: Arena-allocated directory tree ([`tree::TreeArena`]) and recursive stats aggregation.
//! - [`ui`]: `ratatui`-based interactive terminal user interface.

pub mod cli;
pub mod config;
pub(crate) mod delete;
pub mod error;
pub mod export;
pub mod format;
pub mod natsort;
pub mod scan;
pub(crate) mod shell;
pub mod tree;
pub mod ui;

pub use error::RusduError;
