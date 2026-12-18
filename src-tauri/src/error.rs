//! Common error types for the FlowForge backend.

use serde::Serialize;

/// Top level error type shared across the workflow engine, node library and
/// persistence layer.
#[derive(Debug, thiserror::Error)]
pub enum FlowForgeError {
    #[error("validation failed: {0}")]
    Validation(String),

    #[error("unknown node type '{0}'")]
    UnknownNodeType(String),

    #[error("unknown node '{0}'")]
    UnknownNode(String),

    #[error("execution cancelled")]
    Cancelled,

    #[error("node '{node}' timed out after {timeout_ms} ms")]
    Timeout { node: String, timeout_ms: u64 },

    #[error("node '{node}' failed: {message}")]
    NodeFailed { node: String, message: String },

    #[error("permission denied for path: {0}")]
    PathNotAllowed(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("database error: {0}")]
    Database(String),

    #[error("{0}")]
    Other(String),
}

impl From<sqlx::Error> for FlowForgeError {
    fn from(value: sqlx::Error) -> Self {
        FlowForgeError::Database(value.to_string())
    }
}

impl Serialize for FlowForgeError {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, FlowForgeError>;
