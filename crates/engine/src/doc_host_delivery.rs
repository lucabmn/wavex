use super::*;
use std::time::Duration;
use tokio::time::Instant;

struct WakeRetry {
    version: i64,
    started: Instant,
    delay: Duration,
    due: Option<Instant>,
}

impl WakeRetry {
    fn new(version: i64) -> Self {
        Self {
            version,
            started: Instant::now(),
            delay: Duration::from_millis(500),
            due: None,
        }
    }

    fn failed(mut self, credits: bool) -> Self {
        const PARK_AFTER: Duration = Duration::from_secs(60 * 60);
        if credits {
            self.delay = self.delay.max(Duration::from_secs(60));
        }
        let next = Instant::now() + self.delay;
        self.due = (next <= self.started + PARK_AFTER).then_some(next);
        self.delay = (self.delay * 2).min(Duration::from_secs(300));
        self
    }
}

enum Delivery {
    Done,
    Retry,
    Credits,
}

type WakeResult = (String, Option<WakeRetry>);

fn finished(
    (chat, retry): WakeResult,
    active: &mut HashSet<String>,
    retries: &mut HashMap<String, WakeRetry>,
) {
    active.remove(&chat);
    if let Some(retry) = retry {
        if retry.due.is_none() {
            tracing::warn!(%chat, "parking remote wake until new work or engine restart");
        }
        retries.insert(chat, retry);
    }
}

impl DocHost {
    pub(super) fn spawn_remote_wake_delivery(&self) {
        if self.inner.config.edge.is_none() {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        let kick = self.inner.remote_wake_kick.clone();
        let mut jobs = self.inner.store.watch_sync_jobs();
        self.spawn_worker(async move {
            let mut tasks = tokio::task::JoinSet::new();
            let mut active = HashSet::new();
            let mut retries = HashMap::new();
            let mut next_retry: Option<Instant> = None;
            let mut after = String::new();
            let mut last_pass: Option<tokio::time::Instant> = None;
            loop {
                if let Some(last) = last_pass {
                    tokio::select! {
                        _ = async {
                            if let Some(due) = next_retry {
                                tokio::time::sleep_until(due).await;
                            } else {
                                std::future::pending::<()>().await;
                            }
                        } => {}
                        _ = kick.notified() => {}
                        Ok(()) = jobs.changed() => {}
                        Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                            if let Ok(result) = result {
                                finished(result, &mut active, &mut retries);
                            }
                        }
                    }
                    tokio::time::sleep_until(last + SYNC_PASS_SPACING).await;
                }
                last_pass = Some(tokio::time::Instant::now());
                jobs.borrow_and_update();
                while let Some(result) = tasks.try_join_next() {
                    if let Ok(result) = result {
                        finished(result, &mut active, &mut retries);
                    }
                }
                let Some(inner) = weak.upgrade() else { return };
                let host = DocHost { inner };
                next_retry = None;
                let mut wrapped = after.is_empty();
                while host.workspace().is_some()
                    && host.inner.config.edge.is_some()
                    && !host.inner.edge_disconnected.load(Ordering::Acquire)
                    && active.len() < 8
                {
                    #[cfg(test)]
                    host.inner.remote_wake_scans.fetch_add(1, Ordering::Relaxed);
                    match host
                        .inner
                        .store
                        .pending_sync_jobs("remote-wake", &after, 32)
                    {
                        Ok(page) => {
                            let full = page.len() == 32;
                            let mut capped = false;
                            for chat in page {
                                if active.len() >= 8 {
                                    capped = true;
                                    break;
                                }
                                after = chat.clone();
                                if active.contains(&chat) {
                                    continue;
                                }
                                let version = match host.inner.store.sync_job_version(&chat, "remote-wake") {
                                    Ok(Some(version)) => version,
                                    Ok(None) => continue,
                                    Err(err) => {
                                        tracing::warn!(%err, %chat, "remote wake version unavailable");
                                        kick.notify_one();
                                        continue;
                                    }
                                };
                                // Sleep outside the eight delivery slots. New work has a new
                                // durable version and can wake even a parked chat immediately.
                                if let Some(retry) = retries.get(&chat)
                                    && retry.version == version
                                {
                                    let Some(due) = retry.due else { continue };
                                    if due > Instant::now() {
                                        next_retry = Some(next_retry.map_or(due, |old| old.min(due)));
                                        continue;
                                    }
                                }
                                let retry = retries.remove(&chat)
                                    .filter(|r| r.version == version)
                                    .unwrap_or_else(|| WakeRetry::new(version));
                                active.insert(chat.clone());
                                let weak = weak.clone();
                                tasks.spawn(async move {
                                    let result = tokio::time::timeout(
                                        Duration::from_secs(12),
                                        deliver(weak, &chat, version),
                                    ).await;
                                    let retry = match result {
                                        Ok(Delivery::Done) => None,
                                        Ok(Delivery::Credits) => Some(retry.failed(true)),
                                        Ok(Delivery::Retry) | Err(_) => Some(retry.failed(false)),
                                    };
                                    (chat, retry)
                                });
                            }
                            if capped {
                                break;
                            }
                            if !full {
                                after.clear();
                                if wrapped {
                                    break;
                                }
                                wrapped = true;
                            }
                        }
                        Err(err) => {
                            tracing::warn!(%err, "remote wake discovery failed");
                            after.clear();
                            kick.notify_one();
                            break;
                        }
                    }
                }
                drop(host);
            }
        });
    }
}

impl DocHost {
    async fn nudge(&self, edge: &EdgeConfig, device: &str, chat: &str) -> Result<reqwest::Response, EngineError> {
        let bearer = edge.bearer().await?;
        let url = format!("{}/device/{device}/nudge", edge.url.trim_end_matches('/'));
        self.inner
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "chatId": chat }))
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|err| EngineError::Other(describe_http_error(err)))
    }
}

async fn deliver(weak: std::sync::Weak<DocHostInner>, chat: &str, version: i64) -> Delivery {
    let Some(inner) = weak.upgrade() else { return Delivery::Done };
    let host = DocHost { inner };
    let Some(edge) = host.inner.config.edge.clone() else {
        return Delivery::Done;
    };
    if host.inner.edge_disconnected.load(Ordering::Acquire) {
        return Delivery::Done;
    }
    let Some(target) = host.remote_host_for(chat) else {
        if host
            .workspace()
            .is_some_and(|w| w.sync_status().is_some_and(|s| s.synced))
        {
            if host.inner.store.complete_sync_job(chat, "remote-wake", version).is_ok() {
                return Delivery::Done;
            }
        }
        return Delivery::Retry;
    };
    // A Box kept here hears nothing until it runs, and this computer
    // is what starts it: no need to ask the edge over and over.
    if host.inner.boxes.get().is_some_and(|boxes| boxes.is_away(&target)) {
        return Delivery::Retry;
    }
    let rows_flushed = host.inner.store.has_pending_chat_updates(chat).ok() == Some(false);
    let sent = async {
        // A stopped Box hears nothing. The computer that keeps it is told
        // too, and starts it; one that is off is told once it is back.
        if let Some(keeper) = host.workspace().and_then(|w| w.box_keeper(&target)) {
            let told = host.nudge(&edge, &keeper, chat).await?;
            if !told.status().is_success() && !matches!(told.status().as_u16(), 400 | 403) {
                return Ok(told);
            }
        }
        host.nudge(&edge, &target, chat).await
    }
    .await;
    let accepted = match sent {
        Ok(response) if response.status().is_success() => {
            true
        }
        Ok(response) if matches!(response.status().as_u16(), 400 | 403) => {
            tracing::warn!(%chat, device = %target, status = response.status().as_u16(), "remote host wake refused; not retrying");
            true
        }
        Ok(response) if response.status().as_u16() == 402 => {
            tracing::debug!(%chat, device = %target, "Cloud wake refused: out of credits");
            return Delivery::Credits;
        }
        Ok(response) => {
            tracing::debug!(%chat, device = %target, status = response.status().as_u16(), "remote host wake retrying");
            false
        }
        Err(err) => {
            tracing::debug!(%chat, device = %target, %err, "remote host wake retrying");
            false
        }
    };
    if rows_flushed
        && accepted
        && host.inner.store.has_pending_chat_updates(chat).ok() == Some(false)
    {
        match host
            .inner
            .store
            .complete_sync_job(chat, "remote-wake", version)
        {
            Ok(()) => return Delivery::Done,
            Err(err) => tracing::warn!(%err, %chat, "remote wake completion failed"),
        }
    }
    Delivery::Retry
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test(start_paused = true)]
    async fn wake_backoff_survives_timeouts_and_parks_without_deleting_the_job() {
        let mut retry = WakeRetry::new(1);
        for millis in [500, 1000, 2000, 4000, 8000, 16000, 32000, 64000, 128000, 256000, 300000] {
            tokio::time::advance(Duration::from_secs(12)).await;
            retry = retry.failed(false);
            let due = retry.due.unwrap();
            assert_eq!(due - Instant::now(), Duration::from_millis(millis));
            tokio::time::sleep_until(due).await;
        }
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert!(retry.failed(false).due.is_none());
        assert_eq!(WakeRetry::new(2).failed(true).due.unwrap() - Instant::now(), Duration::from_secs(60));
    }

    #[tokio::test]
    async fn remote_chat_transports_carry_the_host_on_both_paths() {
        use wavex_sync::chat_client::ChatTransport;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge = EdgeConfig::with_static_token(
            format!("http://{}", listener.local_addr().unwrap()),
            "test",
        )
        .with_device("sender");
        let url = edge
            .room_url_with_host("/chat2/chat/ws", Some("remote-host".into()))
            .url()
            .await
            .unwrap();
        let url = reqwest::Url::parse(&url).unwrap();
        assert!(
            url.query_pairs()
                .any(|(key, value)| key == "hostDevice" && value == "remote-host")
        );
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0; 4096];
            loop {
                let n = stream.read(&mut buf).await.unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|b| b == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&request);
            let line = request.lines().next().unwrap();
            assert!(line.contains("hostDevice=remote-host"), "{line}");
            assert!(line.contains("device=sender"), "{line}");
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await
                .unwrap();
        });
        crate::chat2_host::EdgeChatTransport::new(reqwest::Client::new(), edge, "chat", "sender")
            .with_host_device(Some("remote-host".into()))
            .push("batch".into(), vec![1])
            .await
            .unwrap();
        server.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_host_never_wakes_its_sync_loops() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let workspace = WorkspaceHost::open(
            store.clone(),
            crate::workspace_host::WorkspaceHostConfig {
                device_id: "here".into(),
                device_name: "Here".into(),
                platform: "linux".into(),
                org_id: "org".into(),
                user_id: "user".into(),
                edge: None,
                local_only: false,
            },
        )
        .unwrap();
        workspace
            .create_chat("hosted", None, Some("here"), None, None)
            .unwrap();
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "here".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:9", "test")),
            },
        );
        host.set_workspace(workspace.clone());
        let counts = |host: &DocHost| {
            (
                host.inner.scheduler_passes.load(Ordering::Relaxed),
                host.inner.remote_wake_scans.load(Ordering::Relaxed),
            )
        };
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let settled = counts(&host);
        assert!(settled.0 >= 1 && settled.1 >= 1, "both loops ran at start: {settled:?}");
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
        assert_eq!(counts(&host), settled, "an idle host woke its sync loops");

        host.enqueue_wakeup("*").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let woken = counts(&host);
        assert!(woken.0 > settled.0, "a scheduled job wakes the dispatcher");
        assert!(woken.1 > settled.1, "and remote-wake discovery");
        assert!(store.reconciliation_progress().unwrap().is_some());
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
        assert_eq!(counts(&host), woken, "pending reconciliation is no reason to poll");
        host.shutdown_workers().await;
    }

    #[tokio::test(start_paused = true)]
    async fn eight_dead_hosts_cannot_starve_a_ninth_chat() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge = format!("http://{}", listener.local_addr().unwrap());
        let alive = Arc::new(AtomicUsize::new(0));
        let reached = alive.clone();
        let server = tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 4096];
                while !request.windows(4).any(|s| s == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                }
                if String::from_utf8_lossy(&request).starts_with("POST /device/alive/nudge ") {
                    reached.fetch_add(1, Ordering::SeqCst);
                    let _ = stream
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                } else {
                    held.push(stream);
                }
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let workspace = WorkspaceHost::open(
            store.clone(),
            crate::workspace_host::WorkspaceHostConfig {
                device_id: "sender".into(),
                device_name: "Sender".into(),
                platform: "linux".into(),
                org_id: "org".into(),
                user_id: "user".into(),
                edge: None,
                local_only: false,
            },
        )
        .unwrap();
        for n in 0..8 {
            workspace
                .create_chat(&format!("a{n}"), None, Some("dead"), None, None)
                .unwrap();
        }
        workspace.create_chat("b", None, Some("alive"), None, None).unwrap();
        for chat in (0..8).map(|n| format!("a{n}")).chain(["b".to_string()]) {
            store.schedule_sync_job(&chat, "remote-wake").unwrap();
        }
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "sender".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token(&edge, "test")),
            },
        );
        host.set_workspace(workspace.clone());
        tokio::time::timeout(std::time::Duration::from_secs(120), async {
            while store.sync_job_version("b", "remote-wake").unwrap().is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the ninth chat's wake waited behind eight dead hosts");
        assert!(alive.load(Ordering::SeqCst) >= 1);
        host.shutdown_workers().await;
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_for_a_box_of_another_computer_is_told_to_that_computer_too() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge = format!("http://{}", listener.local_addr().unwrap());
        let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let heard = told.clone();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let heard = heard.clone();
                tokio::spawn(async move {
                    let mut buf = [0; 4096];
                    let n = stream.read(&mut buf).await.unwrap();
                    let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_owned();
                    heard.lock().unwrap().push(line);
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                });
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let workspace = WorkspaceHost::open(
            store.clone(),
            crate::workspace_host::WorkspaceHostConfig {
                device_id: "sender".into(),
                device_name: "Sender".into(),
                platform: "linux".into(),
                org_id: "org".into(),
                user_id: "user".into(),
                edge: None,
                local_only: false,
            },
        )
        .unwrap();
        workspace.create_space("project", "desk", "/work/project", None, true).unwrap();
        workspace.create_chat_hosted("boxed", Some("project"), None, Some("sbx-1"), None, None, None, None).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while workspace.box_keeper("sbx-1").is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the project says which computer keeps the Box");
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "sender".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token(&edge, "test")),
            },
        );
        host.set_workspace(workspace.clone());
        host.nudge_remote_host("boxed");
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while store.sync_job_version("boxed", "remote-wake").unwrap().is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the wake never finished");
        let told = told.lock().unwrap().clone();
        assert_eq!(told, ["POST /device/desk/nudge HTTP/1.1", "POST /device/sbx-1/nudge HTTP/1.1"]);
        host.shutdown_workers().await;
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_remote_wake_survives_row_ack_and_host_restart() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge = format!("http://{}", listener.local_addr().unwrap());
        let attempts = Arc::new(AtomicUsize::new(0));
        let status = Arc::new(AtomicUsize::new(500));
        let count = attempts.clone();
        let code = status.clone();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let count = count.clone();
                let code = code.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buf = [0; 4096];
                    loop {
                        let n = stream.read(&mut buf).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        request.extend_from_slice(&buf[..n]);
                        if request.windows(4).any(|s| s == b"\r\n\r\n") {
                            break;
                        }
                    }
                    assert!(
                        String::from_utf8_lossy(&request).starts_with("POST /device/remote/nudge ")
                    );
                    count.fetch_add(1, Ordering::SeqCst);
                    let response = format!(
                        "HTTP/1.1 {} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        code.load(Ordering::SeqCst)
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let workspace = WorkspaceHost::open(
            store.clone(),
            crate::workspace_host::WorkspaceHostConfig {
                device_id: "sender".into(),
                device_name: "Sender".into(),
                platform: "linux".into(),
                org_id: "org".into(),
                user_id: "user".into(),
                edge: None,
                local_only: false,
            },
        )
        .unwrap();
        workspace
            .create_chat("outgoing", None, Some("remote"), None, None)
            .unwrap();
        let config = DocHostConfig {
            device_id: "sender".into(),
            default_harness: HarnessId::Mock,
            edge: Some(EdgeConfig::with_static_token(&edge, "test")),
        };
        store
            .enqueue_chat_update("outgoing", "acked-row", b"command bytes")
            .unwrap();
        store
            .acknowledge_chat_update("outgoing", "acked-row")
            .unwrap();
        let host = DocHost::new(store.clone(), config.clone());
        host.set_workspace(workspace.clone());
        host.nudge_remote_host("outgoing");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while attempts.load(Ordering::SeqCst) < 2 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("failed wake was not retried");
        assert!(
            store
                .sync_job_version("outgoing", "remote-wake")
                .unwrap()
                .is_some()
        );
        assert!(
            !store.has_pending_chat_updates("outgoing").unwrap(),
            "row delivery and wake delivery are independent"
        );
        host.shutdown_workers().await;
        workspace.flush();
        let attempts_before = attempts.load(Ordering::SeqCst);
        status.store(200, Ordering::SeqCst);
        let reopened = Arc::new(DocsStore::open(dir.path()).unwrap());
        let restarted = DocHost::new(reopened.clone(), config);
        let restored_workspace = WorkspaceHost::open(
            reopened.clone(),
            crate::workspace_host::WorkspaceHostConfig {
                device_id: "sender".into(),
                device_name: "Sender".into(),
                platform: "linux".into(),
                org_id: "org".into(),
                user_id: "user".into(),
                edge: None,
                local_only: false,
            },
        )
        .unwrap();
        restarted.set_workspace(restored_workspace);
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while reopened
                .sync_job_version("outgoing", "remote-wake")
                .unwrap()
                .is_some()
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("wake was not recovered after restart");
        assert!(attempts.load(Ordering::SeqCst) > attempts_before);
        restarted.shutdown_workers().await;
        server.abort();
    }
}
