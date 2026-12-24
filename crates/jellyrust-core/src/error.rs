use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Invalid server URL: {0}")]
    InvalidUrl(String),
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}
