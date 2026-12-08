//! Shared error vocabulary for validation, native operations and transport failures.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum RipuhError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("I/O error: {0}")]
    PlainIo(#[from] std::io::Error),

    #[error("failed to parse TOML: {0}")]
    TomlDeserialize(#[from] toml::de::Error),

    #[error("failed to serialize TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("invalid application configuration:\n{0}")]
    Validation(String),

    #[error("application '{0}' is not registered")]
    AppNotFound(String),

    #[error("application '{0}' is already registered")]
    AppAlreadyExists(String),

    #[error("command failed: {program} exited with {code:?}: {stderr}")]
    CommandFailed {
        program: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error("{message}")]
    RemoteAdministration { code: i32, message: String },

    #[error("unsupported host platform: {0}")]
    UnsupportedPlatform(String),

    #[error("privileged helper refused operation: {0}")]
    Privilege(String),

    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, RipuhError>;

pub fn io_error(path: impl Into<PathBuf>, source: std::io::Error) -> RipuhError {
    RipuhError::Io {
        path: path.into(),
        source,
    }
}
