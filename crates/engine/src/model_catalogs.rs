use crate::hosted_models::{HostedModels, Source};
use crate::model_source::ModelSource;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use wavex_harness::{
    CatalogFailure, CatalogFailureCode, Harness, HarnessError, ModelCatalog, ModelContext,
};
use wavex_proto::{HarnessId, Model};

pub(crate) trait PickerSource: ModelSource + Send + Sync {
    fn is_current(&self) -> bool;
    fn rows(&self) -> &[Model];
}

async fn provider_rows(sources: &mut [Box<dyn PickerSource>], force: bool) -> Vec<Model> {
    if sources.is_empty() {
        return Vec::new();
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build();
    if let Ok(client) = client {
        let ttl = if force { 60_000 } else { 3 * 3600_000 };
        let now = crate::now_ms();
        let mut pending = Vec::new();
        for source in sources.iter_mut() {
            let age = now.saturating_sub(source.cached().fetched_at);
            if !(0..ttl).contains(&age) {
                pending.push(source.refresh(&client));
            }
        }
        futures::future::join_all(pending).await;
    }
    sources
        .iter()
        .flat_map(|source| source.rows().iter().cloned())
        .collect()
}

fn merge(models: &mut Vec<Model>, extra: Vec<Model>, allow_new: bool) {
    for row in extra {
        if let Some(existing) = models.iter_mut().find(|m| m.id == row.id) {
            if existing.label.is_empty()
                || existing.label == existing.id
                || existing.provider.as_ref().is_some_and(|p| {
                    existing
                        .id
                        .strip_prefix(&p.id)
                        .and_then(|s| s.strip_prefix('/'))
                        == Some(existing.label.as_str())
                })
            {
                existing.label = row.label;
            }
        } else if allow_new {
            models.push(row);
        }
    }
}

const SCHEMA: u32 = 3;

#[derive(Serialize, Deserialize)]
struct Saved {
    schema_version: u32,
    fetched_at: u64,
    binary_version: Option<String>,
    catalog: Vec<Model>,
}

pub(crate) fn known(root: &Path, harness: &dyn Harness) -> Option<Vec<Model>> {
    let context = harness.model_context().ok()??;
    read(&location(root, harness, &context), &context)
}

// Hubs only borrow picker metadata. A live CLI session and a matching
// account fingerprint are unnecessary because the hub supplies the IDs.
pub(crate) fn last_live(root: &Path, harness: HarnessId) -> Vec<Model> {
    let dir = root.join("model-catalogs").join(harness.as_str());
    let Ok(files) = std::fs::read_dir(dir) else { return vec![] };
    files.flatten().filter_map(|file| {
        let path = file.path();
        if path.extension()?.to_str()? != "json" || !file.file_type().ok()?.is_file() {
            return None;
        }
        let saved: Saved = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        let modified = file.metadata().ok()?.modified().ok()?;
        (saved.schema_version == SCHEMA && !saved.catalog.is_empty())
            .then(|| ((saved.fetched_at, modified, path), saved.catalog))
    }).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, rows)| rows).unwrap_or_default()
}

fn location(root: &Path, harness: &dyn Harness, context: &ModelContext) -> PathBuf {
    let id = serde_json::to_value(harness.id()).unwrap();
    root.join("model-catalogs")
        .join(id.as_str().unwrap())
        .join(format!("{}.json", context.hash))
}
fn read(path: &Path, context: &ModelContext) -> Option<Vec<Model>> {
    let saved: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (saved.schema_version == SCHEMA
        && saved.binary_version == context.binary_version
        && !saved.catalog.is_empty())
    .then_some(saved.catalog)
}
fn save(path: &Path, context: &ModelContext, models: &[Model]) -> std::io::Result<()> {
    if models.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap())?;
    let bytes = serde_json::to_vec(&Saved {
        schema_version: SCHEMA,
        fetched_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        binary_version: context.binary_version.clone(),
        catalog: models.to_vec(),
    })?;
    let staging = path.with_extension(format!("{}.partial", uuid::Uuid::new_v4()));
    let result = (|| {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&staging)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&staging, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(staging);
    }
    result
}
fn unchanged(harness: &dyn Harness, context: &ModelContext) -> bool {
    harness
        .model_context()
        .ok()
        .flatten()
        .is_some_and(|now| now.hash == context.hash)
}

pub(crate) async fn list_with_lease(
    root: &Path,
    harness: Arc<dyn Harness>,
    force: bool,
    lease: Option<Arc<tokio::sync::OwnedRwLockReadGuard<()>>>,
) -> Result<Vec<Model>, HarnessError> {
    list_with_sources(root, Vec::new(), harness, force, false, lease).await
}

pub(crate) async fn list_with_sources(
    root: &Path,
    mut sources: Vec<Box<dyn PickerSource>>,
    harness: Arc<dyn Harness>,
    force: bool,
    wait_for_discovery: bool,
    lease: Option<Arc<tokio::sync::OwnedRwLockReadGuard<()>>>,
) -> Result<Vec<Model>, HarnessError> {
    let root = root.to_path_buf();
    tokio::spawn(async move {
        let _lease = lease.clone();
        let hosted = HostedModels::shared(&root);
        let id = harness.id();
        let context = harness.model_context().map_err(|error| {
            let failure = CatalogFailure::from(error);
            tracing::warn!(code = %failure.code, error = %failure, "Model discovery context unavailable");
            HarnessError::from(failure)
        })?;
        let refresh = async {
            if force || hosted.for_harness(id).is_none() {
                hosted.refresh(force).await;
            } else {
                let hosted = hosted.clone();
                tokio::spawn(async move { hosted.refresh(false).await });
            }
        };
        let providers = provider_rows(&mut sources, force);
        let (result, _, api) = tokio::join!(
            list_inner(&root, harness.clone(), context.as_ref(), force, wait_for_discovery, lease),
            refresh,
            providers,
        );
        let mut catalog = result?;
        if context
            .as_ref()
            .is_some_and(|c| !unchanged(harness.as_ref(), c))
            || sources.iter().any(|source| !source.is_current())
        {
            return Err(HarnessError::Protocol(
                "model discovery context changed; retry".into(),
            ));
        }
        let mut source = if catalog.source == "static" {
            Source::BuiltIn
        } else {
            Source::Cli
        };
        // Pi's set_model requires membership in get_available_models.
        // Its REST results are useful for missing display names only.
        if id != HarnessId::Pi && !api.is_empty() && source == Source::BuiltIn {
            catalog.models.clear();
            source = Source::Cli;
        }
        merge(&mut catalog.models, api, id != HarnessId::Pi);
        let version = context.as_ref().and_then(|c| c.binary_version.as_deref());
        let mut models = hosted.apply(id, catalog.models, version, source);
        // A harness without a context keeps no catalog: an empty list from it
        // says that it picks the model itself, and is no failure.
        if models.is_empty() && context.is_some() {
            return Err(HarnessError::Protocol(
                "model catalog unavailable; retry".into(),
            ));
        }
        for model in &mut models {
            if model.label.trim().is_empty() {
                model.label = model.id.clone();
            }
        }
        Ok(models)
    })
    .await
    .map_err(|error| HarnessError::Protocol(format!("model discovery task failed: {error}")))?
}

#[cfg(test)]
async fn list(
    root: &Path,
    harness: Arc<dyn Harness>,
    force: bool,
) -> Result<Vec<Model>, HarnessError> {
    list_with_lease(root, harness, force, None).await
}

async fn list_inner(
    root: &Path,
    harness: Arc<dyn Harness>,
    context: Option<&ModelContext>,
    force: bool,
    wait_for_discovery: bool,
    lease: Option<Arc<tokio::sync::OwnedRwLockReadGuard<()>>>,
) -> Result<ModelCatalog, HarnessError> {
    let Some(context) = context else {
        return harness.model_catalog(force).await;
    };
    let path = location(root, harness.as_ref(), context);
    let disk = read(&path, context);
    let mut refresh = tokio::spawn({
        let harness = harness.clone();
        let context = context.clone();
        let path = path.clone();
        async move {
            let _lease = lease;
            let result = harness.model_catalog(force).await;
            if !unchanged(harness.as_ref(), &context) {
                return Err(HarnessError::Protocol(
                    "model discovery context changed; retry".into(),
                ));
            }
            if let Err(error) = &result {
                let code = CatalogFailure::classify(error);
                tracing::warn!(%code, %error, "Model discovery failed");
                if !code.allows_stale() {
                    if let Err(error) = std::fs::remove_file(&path)
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        tracing::warn!(%error, "Could not retire model catalog");
                    }
                }
            }
            if let Ok(catalog) = &result
                && (catalog.source == "live"
                    || (catalog.source == "cache" && read(&path, &context).is_none()))
                && let Err(error) = save(&path, &context, &catalog.models)
            {
                tracing::warn!(%error, "Could not persist model catalog");
            }
            result
        }
    });
    let result = if disk.is_some() && !force && !wait_for_discovery {
        tokio::time::timeout(Duration::from_millis(100), &mut refresh)
            .await
            .ok()
    } else {
        Some(refresh.await)
    };
    let catalog = match result {
        Some(Ok(Ok(catalog))) if !catalog.models.is_empty() => catalog,
        Some(Ok(Err(error))) if !CatalogFailure::classify(&error).allows_stale() => {
            if harness.id() == wavex_proto::HarnessId::ClaudeCode
                && CatalogFailure::classify(&error) == CatalogFailureCode::AuthRequired
            {
                ModelCatalog {
                    models: harness.fallback_models(),
                    source: "static",
                }
            } else {
                return Err(CatalogFailure::from(error).into());
            }
        }
        None => ModelCatalog {
            models: disk.expect("only cached lookups have a deadline"),
            source: "cache",
        },
        result => {
            tracing::warn!(error = ?result, binary_path = %context.binary_path.display(), binary_version = ?context.binary_version, "Model discovery unavailable");
            match disk {
                Some(models) => ModelCatalog {
                    models,
                    source: "cache",
                },
                None => {
                    let models = harness.fallback_models();
                    ModelCatalog {
                        models,
                        source: "static",
                    }
                }
            }
        }
    };
    tracing::info!(harness = ?harness.id(), source = catalog.source, binary_path = %context.binary_path.display(), binary_version = ?context.binary_version, model_count = catalog.models.len(), "Model discovery");
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context(hash: &str) -> ModelContext {
        ModelContext {
            hash: hash.into(),
            binary_path: "fixture".into(),
            binary_version: Some("1.0.0".into()),
        }
    }
    fn models() -> Vec<Model> {
        vec![Model {
            default: false,
            id: "live".into(),
            label: "Live".into(),
            provider: None,
            description: None,
            reasoning_levels: vec![],
            options: vec![],
        }]
    }
    struct Probe {
        account: std::sync::atomic::AtomicUsize,
        fail: std::sync::atomic::AtomicBool,
        delay: std::sync::atomic::AtomicBool,
        forced: std::sync::atomic::AtomicBool,
        cached: std::sync::atomic::AtomicBool,
        empty: std::sync::atomic::AtomicBool,
        contextless: std::sync::atomic::AtomicBool,
        failure: std::sync::Mutex<String>,
        harness: wavex_proto::HarnessId,
    }
    impl Probe {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                account: 1.into(),
                fail: false.into(),
                delay: false.into(),
                forced: false.into(),
                cached: false.into(),
                empty: false.into(),
                contextless: false.into(),
                failure: std::sync::Mutex::new("offline".into()),
                harness: wavex_proto::HarnessId::Codex,
            })
        }
    }
    use std::sync::atomic::Ordering::SeqCst;
    #[async_trait::async_trait]
    impl Harness for Probe {
        fn id(&self) -> wavex_proto::HarnessId {
            self.harness
        }
        fn display_name(&self) -> &str {
            "Fixture"
        }
        fn supports_steering(&self) -> bool {
            false
        }
        fn steering_mode(&self) -> wavex_proto::SteeringMode {
            wavex_proto::SteeringMode::TurnBoundary
        }
        fn reasoning_levels(&self) -> &[wavex_proto::ReasoningLevel] {
            &[]
        }
        fn model_context(&self) -> Result<Option<ModelContext>, HarnessError> {
            Ok((!self.contextless.load(SeqCst)).then(|| context(&self.account.load(SeqCst).to_string())))
        }
        fn fallback_models(&self) -> Vec<Model> {
            if self.empty.load(SeqCst) {
                return Vec::new();
            }
            let mut rows = models();
            rows[0].id = "static".into();
            rows
        }
        async fn models(&self) -> Result<Vec<Model>, HarnessError> {
            Ok(models())
        }
        async fn model_catalog(&self, force: bool) -> Result<ModelCatalog, HarnessError> {
            self.forced.store(force, SeqCst);
            if self.delay.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            if self.fail.load(SeqCst) {
                return Err(HarnessError::Protocol(self.failure.lock().unwrap().clone()));
            }
            Ok(ModelCatalog {
                models: if self.empty.load(SeqCst) { Vec::new() } else { models() },
                source: if self.cached.load(SeqCst) {
                    "cache"
                } else {
                    "live"
                },
            })
        }
        async fn run(
            &self,
            _: wavex_proto::RunRequest,
            _: wavex_harness::RunControls,
        ) -> Result<
            futures::stream::BoxStream<'static, Result<wavex_proto::AgentEvent, HarnessError>>,
            HarnessError,
        > {
            unreachable!()
        }
    }
    struct Offline(crate::model_source::ModelList, Vec<Model>);

    #[async_trait::async_trait]
    impl ModelSource for Offline {
        fn cached(&self) -> &crate::model_source::ModelList {
            &self.0
        }

        async fn refresh(&mut self, _: &reqwest::Client) -> Result<(), &'static str> {
            Err("offline")
        }
    }

    impl PickerSource for Offline {
        fn is_current(&self) -> bool {
            true
        }

        fn rows(&self) -> &[Model] {
            &self.1
        }
    }

    #[tokio::test]
    async fn picker_retains_provider_cache_preserves_cli_precedence_and_accepts_unknown_ids() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        let mut rows = models();
        rows[0].label = "Provider".into();
        let mut new = rows[0].clone();
        new.id = "future-id".into();
        new.label.clear();
        rows.push(new);
        let source = Offline(crate::model_source::ModelList::default(), rows);
        let actual = list_with_sources(dir.path(), vec![Box::new(source)], probe, true, false, None)
            .await
            .unwrap();
        assert_eq!(actual.len(), 2);
        assert_eq!(actual[0].label, "Live");
        assert_eq!(actual[1].label, "future-id");
    }

    #[tokio::test]
    async fn an_empty_list_is_a_failure_only_where_a_catalog_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        probe.empty.store(true, SeqCst);
        let error = list(dir.path(), probe.clone(), false).await.unwrap_err();
        assert!(error.to_string().contains("model catalog unavailable"), "{error}");
        probe.contextless.store(true, SeqCst);
        assert_eq!(list(dir.path(), probe, false).await.unwrap(), vec![]);
    }

    #[tokio::test]
    async fn background_refresh_holds_lease_after_cached_reply() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        list(dir.path(), probe.clone(), false).await.unwrap();
        probe.delay.store(true, SeqCst);
        let gate = Arc::new(tokio::sync::RwLock::new(()));
        let lease = Arc::new(gate.clone().read_owned().await);
        list_with_lease(dir.path(), probe, false, Some(lease))
            .await
            .unwrap();
        assert!(
            gate.try_write().is_err(),
            "background probe must block updates"
        );
        let _writer = tokio::time::timeout(Duration::from_secs(2), gate.write())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cancelled_catalog_request_holds_lease_until_probe_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let probe = Probe::new();
        probe.delay.store(true, SeqCst);
        let gate = Arc::new(tokio::sync::RwLock::new(()));
        let lease = Arc::new(gate.clone().read_owned().await);
        let task = tokio::spawn({
            let probe = probe.clone();
            async move { list_with_lease(&root, probe, true, Some(lease)).await }
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while !probe.forced.load(SeqCst) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        task.abort();
        let _ = task.await;
        assert!(
            gate.try_write().is_err(),
            "cancelled RPC must not unlock a running probe"
        );
        let _writer = tokio::time::timeout(Duration::from_secs(2), gate.write())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn auth_and_missing_binary_failures_retire_disk_instead_of_serving_it() {
        for message in ["not logged in", "spawn ENOENT"] {
            let dir = tempfile::tempdir().unwrap();
            let probe = Probe::new();
            list(dir.path(), probe.clone(), false).await.unwrap();
            probe.fail.store(true, SeqCst);
            *probe.failure.lock().unwrap() = message.into();
            let error = list(dir.path(), probe.clone(), true).await.unwrap_err();
            assert!(!CatalogFailure::classify(&error).allows_stale());
            let context = probe.model_context().unwrap().unwrap();
            assert!(!location(dir.path(), probe.as_ref(), &context).exists());
        }
    }
    #[tokio::test]
    async fn logged_out_claude_uses_curated_rows_instead_of_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut probe = Probe::new();
        Arc::get_mut(&mut probe).unwrap().harness = wavex_proto::HarnessId::ClaudeCode;
        list(dir.path(), probe.clone(), false).await.unwrap();
        probe.fail.store(true, SeqCst);
        *probe.failure.lock().unwrap() = "authentication required".into();
        assert_eq!(list(dir.path(), probe, true).await.unwrap()[0].id, "static");
    }

    #[tokio::test]
    async fn successful_memory_catalog_is_saved_if_disk_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        probe.cached.store(true, SeqCst);
        assert_eq!(
            list(dir.path(), probe.clone(), false).await.unwrap(),
            models()
        );
        let context = probe.model_context().unwrap().unwrap();
        assert_eq!(
            read(&location(dir.path(), probe.as_ref(), &context), &context),
            Some(models())
        );
    }

    #[tokio::test]
    async fn live_catalog_persists_and_same_context_failure_uses_disk_before_static() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        assert_eq!(
            list(dir.path(), probe.clone(), true).await.unwrap(),
            models()
        );
        assert!(probe.forced.load(SeqCst));
        let restarted = Probe::new();
        restarted.fail.store(true, SeqCst);
        assert_eq!(
            list(dir.path(), restarted.clone(), false).await.unwrap(),
            models()
        );
        restarted.account.store(2, SeqCst);
        assert_eq!(
            list(dir.path(), restarted, false).await.unwrap()[0].id,
            "static"
        );
        assert!(!dir.path().join("model-catalogs/codex/2.json").exists());
    }
    #[tokio::test]
    async fn slow_live_probe_returns_disk_and_finishes_in_background() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        let context = probe.model_context().unwrap().unwrap();
        let path = location(dir.path(), probe.as_ref(), &context);
        let mut old = models();
        old[0].id = "old-live".into();
        save(&path, &context, &old).unwrap();
        probe.delay.store(true, SeqCst);
        assert_eq!(list(dir.path(), probe, false).await.unwrap(), old);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(read(&path, &context), Some(models()));
    }
    #[tokio::test]
    async fn picker_waits_for_late_discovery_without_forcing_a_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        let context = probe.model_context().unwrap().unwrap();
        let path = location(dir.path(), probe.as_ref(), &context);
        let mut old = models();
        old[0].id = "previous".into();
        save(&path, &context, &old).unwrap();
        probe.delay.store(true, SeqCst);
        let fresh = list_with_sources(dir.path(), vec![], probe.clone(), false, true, None).await.unwrap();
        assert_eq!(fresh, models());
        assert!(!probe.forced.load(SeqCst));
    }

    #[tokio::test]
    async fn a_forced_list_waits_for_the_probe_over_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        let context = probe.model_context().unwrap().unwrap();
        let path = location(dir.path(), probe.as_ref(), &context);
        let mut old = models();
        old[0].id = "old-live".into();
        save(&path, &context, &old).unwrap();
        probe.delay.store(true, SeqCst);
        assert_eq!(list(dir.path(), probe, true).await.unwrap(), models());
    }
    #[tokio::test]
    async fn account_swap_during_probe_never_publishes_or_persists_old_account() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new();
        probe.delay.store(true, SeqCst);
        let swap = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            probe.account.store(2, SeqCst);
        };
        let (result, _) = tokio::join!(list(dir.path(), probe.clone(), false), swap);
        assert!(result.is_err());
        assert!(!dir.path().join("model-catalogs").exists());
    }

    #[test]
    fn saved_catalog_roundtrip_rejects_corrupt_empty_and_future_schemas() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let context = context("first");
        assert!(read(&path, &context).is_none());
        save(&path, &context, &models()).unwrap();
        assert_eq!(read(&path, &context), Some(models()));
        let mut wrong = context.clone();
        wrong.binary_version = Some("2.0.0".into());
        assert!(read(&path, &wrong).is_none());
        for value in ["broken".to_owned(), serde_json::json!({"schema_version":SCHEMA + 1,"fetched_at":0,"binary_version":"1.0.0","catalog":models()}).to_string(), serde_json::json!({"schema_version":1,"fetched_at":0,"binary_version":"1.0.0","catalog":models()}).to_string(), serde_json::json!({"schema_version":SCHEMA,"fetched_at":0,"binary_version":"1.0.0","catalog":[]}).to_string()] {
            std::fs::write(&path, value).unwrap(); assert!(read(&path, &context).is_none());
        }
    }
}
