//! Retry policy shared by room clients and preview signaling.
use std::time::Duration;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Error;

pub const STABLE_RESET: Duration = Duration::from_secs(60);
pub const REFUSED: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Backoff {
    since: Option<Instant>,
    attempts: u32,
}

impl Backoff {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn ceiling(&mut self, base: Duration) -> Duration {
        let age = self.since.get_or_insert_with(Instant::now).elapsed();
        let cap = if age < Duration::from_secs(300) { 60 } else { 300 };
        let delay = base.saturating_mul(1 << self.attempts.min(20));
        self.attempts = self.attempts.saturating_add(1);
        delay.min(Duration::from_secs(cap))
    }

    pub fn next_delay(&mut self, minimum: Duration) -> Duration {
        self.next_from(Duration::from_secs(1), minimum)
    }

    pub fn next_from(&mut self, base: Duration, minimum: Duration) -> Duration {
        // Keep the jitter even with a common Retry-After to avoid a herd.
        // Once the exponential ceiling exceeds the server's floor, keep
        // samples within that ceiling. Allow a small spread even when the
        // requested hold exceeds it (e.g. a ten-minute refusal).
        let ceiling = self.ceiling(base);
        let spread = ceiling.saturating_sub(minimum).max(ceiling.min(Duration::from_secs(1)));
        let random = uuid::Uuid::new_v4().as_u128() as u64;
        minimum + Duration::from_millis(random % (spread.as_millis() as u64 + 1))
    }
}

pub fn retry_after(headers: &tokio_tungstenite::tungstenite::http::HeaderMap) -> Duration {
    headers.get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u32>().ok())
        .map_or(Duration::ZERO, |seconds| Duration::from_secs(seconds.into()))
}

pub fn minimum(error: &Error) -> Duration {
    let Error::Http(response) = error else { return Duration::ZERO };
    http_floor(response.status().as_u16(), response.headers())
}

pub fn http_floor(status: u16, headers: &tokio_tungstenite::tungstenite::http::HeaderMap) -> Duration {
    // A 401 is mostly a token that ran out moments ago: the next try carries a fresh one.
    let floor = match status {
        403 => REFUSED,
        429 => Duration::from_secs(30),
        _ => Duration::ZERO,
    };
    floor.max(retry_after(headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn grows_through_short_sessions_then_caps_and_resets() {
        let mut retry = Backoff::default();
        for secs in [1, 2, 4, 8, 16, 32, 60, 60, 60, 60] {
            assert_eq!(retry.ceiling(Duration::from_secs(1)), Duration::from_secs(secs));
        }
        retry.since = Some(Instant::now() - Duration::from_secs(301));
        assert_eq!(retry.ceiling(Duration::from_secs(1)), Duration::from_secs(300));
        retry.reset();
        assert_eq!(retry.ceiling(Duration::from_secs(1)), Duration::from_secs(1));
        assert_eq!(STABLE_RESET.as_secs(), 60);
    }

    #[test]
    fn full_jitter_and_server_floors() {
        let error = |status| Error::Http(tokio_tungstenite::tungstenite::http::Response::builder()
            .status(status).header("Retry-After", "30").body(None).unwrap());
        assert_eq!(minimum(&error(503u16)), Duration::from_secs(30));
        assert_eq!(minimum(&error(403)), Duration::from_secs(600));
        let expired = tokio_tungstenite::tungstenite::http::Response::builder().status(401).body(None).unwrap();
        assert_eq!(minimum(&Error::Http(expired)), Duration::ZERO);
        let samples: Vec<_> = (0..100).map(|_| Backoff::default().next_delay(REFUSED) - REFUSED).collect();
        assert!(samples.iter().all(|d| d.as_millis() <= 1000));
        assert!(samples.iter().any(|d| d.as_millis() < 500));
        assert!(samples.iter().any(|d| d.as_millis() > 500));
    }
}
