#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("host unavailable: {0}")]
    HostUnavailable(String),
    #[error("not supported by the host: {0}")]
    Unsupported(String),
    #[error("host error: {0}")]
    HostError(String),
    #[error("network: {0}")]
    Network(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("storage: {0}")]
    Storage(String),
    #[error("not implemented yet: {0}")]
    NotImplemented(String),
    #[error("client is shut down")]
    Closed,
    /// A team's chat that is read and not written into from here: nothing
    /// was written or sent. `why` names the reason, `reason` says it.
    #[error("{reason}")]
    ReadOnly { why: crate::team::TeamChatReadOnly, reason: String },
    #[error("{0}")]
    Internal(String),
}

impl From<wavex_doc::DocError> for ClientError {
    fn from(err: wavex_doc::DocError) -> Self {
        ClientError::Internal(err.to_string())
    }
}

pub type Result<T, E = ClientError> = std::result::Result<T, E>;
