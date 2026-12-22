//! Device-local, refreshable model ids. Timestamps are Unix milliseconds.
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct ModelList {
    pub ids: Vec<String>,
    pub fetched_at: i64,
}

#[async_trait::async_trait]
pub(crate) trait ModelSource {
    fn cached(&self) -> &ModelList;
    /// Replace the cache only after a successful fetch.
    async fn refresh(&mut self, client: &reqwest::Client) -> Result<(), &'static str>;
}
