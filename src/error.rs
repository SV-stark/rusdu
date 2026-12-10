use crate::cli::CliError;
use thiserror::Error;

/// Top-level error type for `rusdu` library operations.
#[derive(Debug, Error)]
pub enum RusduError {
    /// CLI argument parsing or validation error.
    #[error(transparent)]
    Cli(#[from] CliError),

    /// Filesystem or stream I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Configuration file error.
    #[error("configuration error: {0}")]
    Config(String),

    /// Export or import format error.
    #[error("export/import error: {0}")]
    Export(String),

    /// Directory scanning error.
    #[error("scan error: {0}")]
    Scan(String),
}
