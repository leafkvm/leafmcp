/// Errors shared by the leafmcp crates. Messages are written for whoever
/// reads them last: a person at the CLI or a model calling a tool.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The device answered a request with `Response.error`.
    #[error("{message}{}", if detail.is_empty() { String::new() } else { format!(": {detail}") })]
    Device {
        /// `ErrorCode` name, e.g. ERROR_CODE_PERMISSION_DENIED.
        code: String,
        message: String,
        detail: String,
    },

    /// The device could not be reached or the connection dropped.
    #[error("device unavailable: {0}")]
    Unavailable(String),

    /// A request got no answer in time.
    #[error("timed out: {0}")]
    Timeout(String),

    /// The caller asked for something malformed or unknown.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Authentication or authorization problems on our side (missing
    /// token, certificate mismatch, rejected token).
    #[error("access: {0}")]
    Access(String),

    /// The device runs firmware that lacks a needed feature.
    #[error("unsupported by this device firmware: {0}")]
    Unsupported(String),

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
