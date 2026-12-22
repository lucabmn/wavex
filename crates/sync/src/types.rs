use futures::future::BoxFuture;

#[derive(Debug, Clone, thiserror::Error)]
pub enum SyncError {
    #[error("websocket: {0}")]
    WebSocket(String),
    #[error("websocket: {0} (retry after {1:?})")]
    RetryAfter(String, std::time::Duration),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("HTTPS-only chat")]
    Socketless,
    #[error("join refused: {0}")]
    JoinRefused(String),
    #[error("loro: {0}")]
    Loro(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("temporarily unavailable: {0}")]
    TemporarilyUnavailable(String),
    /// The server read the request and refused what it carries (HTTP 400
    /// or 413): sending the same thing again gets the same answer. Holds
    /// the response body.
    #[error("refused: {0}")]
    Refused(String),
    #[error("client is shut down")]
    Closed,
}

pub trait UrlProvider: Send + Sync + 'static {
    fn url(&self) -> BoxFuture<'static, Result<String, SyncError>>;
}

pub struct StaticUrl(pub String);

impl UrlProvider for StaticUrl {
    fn url(&self) -> BoxFuture<'static, Result<String, SyncError>> {
        let url = self.0.clone();
        Box::pin(async move { Ok(url) })
    }
}

#[derive(Debug, Clone, Default)]
pub struct RoomStatsSnapshot {
    pub connected: bool,
    pub synced: bool,
    pub last_pushed_ms: i64,
    pub last_ack_ms: i64,
    pub rejoins: u64,
    pub probes: u64,
    pub full_resyncs: u64,
    pub disconnects: u64,
    pub rejected: u64,
}

impl SyncError {
    pub fn retry_floor(&self) -> std::time::Duration {
        match self {
            Self::JoinRefused(_) => crate::retry::REFUSED,
            Self::RetryAfter(_, wait) => *wait,
            _ => std::time::Duration::ZERO,
        }
    }

    pub fn http(what: &str, response: &reqwest::Response) -> Self {
        let status = response.status();
        let message = format!("{what} http {status}");
        let floor = crate::retry::http_floor(status.as_u16(), response.headers());
        if floor.is_zero() {
            Self::Protocol(message)
        } else {
            Self::RetryAfter(message, floor)
        }
    }

    pub(crate) fn dial(error: tokio_tungstenite::tungstenite::Error) -> Self {
        let wait = crate::retry::minimum(&error);
        if wait.is_zero() {
            Self::WebSocket(error.to_string())
        } else {
            Self::RetryAfter(error.to_string(), wait)
        }
    }
}

// HTTPS can finish after the socket has already entered its wait.
// Keep its own deadline so a later dial cannot bypass Retry-After.
#[derive(Default)]
pub(crate) struct HttpCooldown {
    until: Option<tokio::time::Instant>,
    retry: crate::retry::Backoff,
    healthy: Option<tokio::time::Instant>,
}

impl HttpCooldown {
    pub fn blocked(&self) -> bool {
        self.until.is_some_and(|at| at > tokio::time::Instant::now())
    }

    pub fn failed(&mut self, err: &SyncError, polling: bool) {
        self.healthy = None;
        let floor = err.retry_floor();
        if polling || !floor.is_zero() {
            self.until = Some(tokio::time::Instant::now() + self.retry.next_delay(floor));
        }
    }

    pub fn succeeded(&mut self) {
        if self.healthy.get_or_insert_with(tokio::time::Instant::now).elapsed() >= crate::retry::STABLE_RESET {
            self.retry.reset();
        }
    }
}

#[tokio::test(start_paused = true)]
async fn another_dial_does_not_override_the_http_hold() {
    use std::time::Duration;
    let mut cooldown = HttpCooldown::default();
    cooldown.failed(&SyncError::RetryAfter("unavailable".into(), Duration::from_secs(30)), false);
    tokio::time::advance(Duration::from_secs(29)).await;
    assert!(cooldown.blocked());
    tokio::time::advance(Duration::from_secs(3)).await;
    assert!(!cooldown.blocked());
}
