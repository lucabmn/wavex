use super::*;
use crate::box_link::grants::Source;
use serde_json::{Value, json};
use wavex_proto::VaultProvider as P;

use crate::credentials::Grant;

struct BoxAccounts {
    accounts: AgentAccounts,
    cache: tokio::sync::Mutex<Cache>,
}

impl std::ops::Deref for BoxAccounts {
    type Target = AgentAccounts;
    fn deref(&self) -> &AgentAccounts { &self.accounts }
}

#[cfg(not(test))]
impl AgentAccounts {
    pub(crate) fn box_source(&self) -> Arc<dyn Source> {
        Arc::new(BoxAccounts { accounts: self.clone(), cache: Default::default() })
    }

    pub(crate) fn box_root(&self) -> PathBuf {
        self.inner.config.data_dir.join("boxes")
    }
}

struct Retry {
    fingerprint: ring::digest::Digest,
    next: Instant,
    delay: Duration,
}

#[derive(Default)]
struct Cache {
    latest: Option<(Instant, Vec<Grant>)>,
    failures: HashMap<P, Retry>,
}

impl Cache {
    fn attempt(&mut self, provider: P, login: &Value) -> bool {
        let fingerprint = ring::digest::digest(&ring::digest::SHA256, login.to_string().as_bytes());
        let now = Instant::now();
        let mut delay = Duration::from_secs(60);
        if let Some(last) = self.failures.get(&provider)
            && last.fingerprint.as_ref() == fingerprint.as_ref() {
            if now < last.next { return false; }
            delay = (last.delay * 2).min(Duration::from_secs(1800));
        }
        self.failures.insert(provider, Retry { fingerprint, next: now + delay, delay });
        true
    }
}

#[async_trait::async_trait]
impl Source for BoxAccounts {
    async fn active(&self) -> Vec<Grant> {
        let mut cache = self.cache.lock().await;
        if let Some((at, grants)) = &cache.latest && at.elapsed() < Duration::from_secs(30) {
            return grants.clone();
        }
        let grants: Vec<_> = self.collect(&mut cache).await.into_iter()
            .filter_map(|(p, doc)| crate::box_link::grants::project(p, &doc)).collect();
        cache.latest = Some((Instant::now(), grants.clone()));
        grants
    }
}

impl BoxAccounts {
    async fn box_claude(&self, cache: &mut Cache) -> Option<Value> {
        let doc = self.read_claude_credentials().await.0?;
        let due = |v: &Value| v["claudeAiOauth"]["expiresAt"].as_i64()
            .is_some_and(|t| t < now_ms() + 600_000);
        if !due(&doc) { return Some(doc); }
        let _lock = self.claude_refresh_lock().await.ok()?;
        let (live, warning) = self.read_claude_credentials().await;
        let live = live?;
        if warning.is_none() && due(&live) && cache.attempt(P::Claude, &live["claudeAiOauth"])
            && let Ok(updated) = self.refresh_claude_oauth(&live).await {
            let current = self.read_claude_credentials().await.0?;
            if current != live { return Some(current); }
            let updated = with_claude_ai_oauth(&live, updated);
            if updated != live { self.write_claude_credentials(&updated).await.ok()?; }
            cache.failures.remove(&P::Claude);
            return Some(updated);
        }
        Some(live)
    }

    async fn box_codex(&self, cache: &mut Cache) -> Option<Value> {
        let file = self.inner.config.codex_auth_file();
        let doc = read_json(&file)?;
        let token = &doc["tokens"];
        let due = str_field(token, "access_token")
            .and_then(|s| crate::credentials::jwt_payload(&s))
            .and_then(|v| v["exp"].as_i64())
            .is_some_and(|t| t <= now_ms()/1000 + 3600);
        if due && let Some(refresh) = str_field(token,"refresh_token") && cache.attempt(P::Codex,token) {
            let response = self.inner.http.post(format!("{}/oauth/token",self.inner.endpoints.openai_auth))
                .json(&json!({"client_id":"app_EMoamEEZ73f0CkXaXp7hrann","grant_type":"refresh_token",
                    "refresh_token":refresh,"scope":"openid profile email"}))
                .timeout(HTTP_TIMEOUT).send().await;
            if let Ok(res) = response.and_then(reqwest::Response::error_for_status)
                && let Ok(body) = res.json::<Value>().await
                && str_field(&body,"access_token").is_some() {
                let _ops = self.inner.ops.lock().await;
                let mut live = read_json(&file)?;
                if live == doc {
                    for key in ["access_token","refresh_token","id_token"] {
                        if let Some(value) = str_field(&body,key) { live["tokens"][key] = json!(value); }
                    }
                    if live == doc { return Some(live); }
                    live["last_refresh"] = json!(Utc::now().to_rfc3339());
                    write_file_atomic(&file,live.to_string().as_bytes(),true).ok()?;
                }
                cache.failures.remove(&P::Codex);
                return Some(live);
            }
        }
        Some(doc)
    }

    async fn box_grok(&self, cache: &mut Cache) -> Option<Value> {
        let detected = self.detect_grok()?;
        let mut doc = detected.credentials.clone()?;
        if str_field(&doc, "expires_at").and_then(|v| DateTime::parse_from_rfc3339(&v).ok())
            .is_some_and(|t| t.timestamp_millis() < now_ms() + 600_000)
            && cache.attempt(P::Grok, &doc) {
            let id = slot_id_for(HarnessId::Grok,&detected.account_key);
            if self.read_slot(HarnessId::Grok,&id).is_none_or(|s| s.credentials != doc) {
                self.snapshot_detected(HarnessId::Grok, &detected).ok()?;
            }
            let slot = self.read_slot(HarnessId::Grok,&id)?;
            if let Ok(Some(_)) = self.refresh_grok_slot(&slot).await {
                let _ops = self.inner.ops.lock().await;
                let fresh = self.read_slot(HarnessId::Grok,&id)?;
                if self.detect_grok()?.credentials.as_ref() == Some(&doc) {
                    self.write_grok_entry(detected.store_key.as_deref(),&fresh.credentials).ok()?;
                    cache.failures.remove(&P::Grok);
                    doc = fresh.credentials;
                } else { return None; }
            }
        }
        doc["scope"] = json!(detected.store_key?);
        Some(doc)
    }

    async fn box_hermes(&self, cache: &mut Cache, name: &str, provider: P) -> Option<Value> {
        let home = &self.inner.config.hermes_home;
        let file = home.join("auth.json");
        if !file.is_file() { return None; }
        let dir = home.clone();
        let _lock = tokio::task::spawn_blocking(move || crate::credentials::lock_hermes(&dir)).await.ok()?.ok()?;
        let mut auth = read_json(&file)?;
        let mut record = auth["providers"].get(name)?.clone();
        let nous = provider == P::Nous;
        if crate::box_link::grants::project(provider,&record)
            .is_some_and(|g| g.expires_at > now_ms() + if nous { 600_000 } else { 4_500_000 }) {
            return Some(record);
        }
        let entry = if nous { &record } else { &record["tokens"] };
        let refresh = str_field(entry,"refresh_token")?;
        if !cache.attempt(provider,entry) { return Some(record); }
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
            .timeout(HTTP_TIMEOUT).build().ok()?;
        let request = if nous {
            let portal = stores::trusted_base(record["portal_base_url"].as_str().unwrap_or(usage::NOUS_PORTAL),
                stores::NOUS_PORTALS, false)?;
            http.post(portal.join("/api/oauth/token").ok()?)
                .header("x-nous-refresh-token",refresh)
                .form(&[("grant_type","refresh_token"),("client_id","hermes-cli")])
        } else {
            http.post("https://auth.x.ai/oauth2/token")
                .form(&[("grant_type","refresh_token"),("client_id","b1a00492-073a-47ea-816f-4c329264a828"),
                    ("refresh_token",refresh.as_str())])
        };
        let Ok(res) = request.send().await.and_then(reqwest::Response::error_for_status) else { return Some(record) };
        let body = res.json::<Value>().await.ok()?;
        let access = str_field(&body,"access_token")?;
        let seconds = body["expires_in"].as_i64().unwrap_or(3600).clamp(1,31_536_000);
        let now = Utc::now();
        record["last_refresh"] = json!(now.to_rfc3339());
        let target = if nous { &mut record } else { &mut record["tokens"] };
        target["access_token"] = json!(access);
        target["expires_in"] = json!(seconds);
        target["expires_at"] = json!((now + chrono::TimeDelta::seconds(seconds)).to_rfc3339());
        for key in ["id_token","refresh_token"] {
            if let Some(value) = str_field(&body,key) { target[key] = json!(value); }
        }
        let current = read_json(&file)?;
        if current != auth { return current["providers"].get(name).cloned(); }
        auth["providers"][name] = record.clone();
        write_file_atomic(&file,auth.to_string().as_bytes(),true).ok()?;
        cache.failures.remove(&provider);
        Some(record)
    }

    async fn box_antigravity(&self, cache: &mut Cache) -> Option<Value> {
        let config = &self.inner.config;
        let home = config.antigravity_home.as_ref()?;
        if wavex_harness::acp::antigravity_saved_auth_method(home)
            .is_some_and(|method| method != "oauth-personal") { return None; }
        let token = match read_antigravity_token_file(home) {
            Some(token) => token,
            None if config.antigravity_keychain => read_antigravity_keychain_token().await?,
            None => return None,
        };
        let detected = antigravity_file_login(&token, None)?;
        let id = slot_id_for(HarnessId::Antigravity, &detected.account_key);
        let fingerprint = antigravity_credential_fingerprint(&token);
        if self.read_slot(HarnessId::Antigravity, &id).is_none_or(|s|
            s.credentials != token && s.source_fingerprint.as_ref() != Some(&fingerprint)) {
            self.snapshot_detected(HarnessId::Antigravity, &detected).ok()?;
        }
        let mut slot = self.read_slot(HarnessId::Antigravity, &id)?;
        if antigravity_token_expiry(&slot.credentials)
            .is_none_or(|t| t.timestamp_millis() <= now_ms() + 120_000) && cache.attempt(P::Antigravity, &slot.credentials) {
            let before = slot.credentials.clone();
            let _ = self.antigravity_usage(&slot).await;
            slot = self.read_slot(HarnessId::Antigravity, &id)?;
            if slot.credentials != before { cache.failures.remove(&P::Antigravity); }
        }
        let mut doc = slot.credentials;
        doc["access_token"] = json!(antigravity_access_token(&doc)?);
        doc["expires_at"] = json!(antigravity_token_expiry(&doc)?.timestamp_millis());
        Some(doc)
    }

    async fn collect(&self, cache: &mut Cache) -> HashMap<P, Value> {
        let mut out = HashMap::new();
        if let Some(slot) = self.claude_key() {
            out.insert(P::AnthropicKey,slot.credentials);
        } else if let Some(doc) = self.box_claude(cache).await {
            out.insert(P::Claude,doc);
        }
        if let Some(doc) = self.box_codex(cache).await {
            if let Some(key) = str_field(&doc,"OPENAI_API_KEY") {
                out.insert(P::OpenaiKey,json!({"key":key}));
            } else {
                out.insert(P::Codex, doc);
            }
        }
        if let Some(doc) = self.detect_cursor().and_then(|d| d.credentials) { out.insert(P::CursorKey, doc); }
        if let Some(doc) = self.detect_devin().and_then(|d| d.credentials)
            && let Some(key) = stores::devin_api_key(&doc) {
            let mut doc = doc;
            doc["windsurf_api_key"] = json!(key);
            out.insert(P::Devin, doc);
        }
        if let Some(doc) = self.box_grok(cache).await { out.insert(P::Grok,doc); }
        let keys = [
                ("github-copilot", P::Copilot), ("openai", P::OpenaiKey), ("openai-api", P::OpenaiKey),
                ("anthropic", P::AnthropicKey), ("openrouter", P::OpenrouterKey),
                ("google", P::GeminiKey), ("gemini", P::GeminiKey), ("xai", P::XaiKey),
                ("deepseek", P::DeepseekKey), ("ai-gateway", P::AiGatewayKey), ("meta", P::MetaKey),
                ("vercel", P::AiGatewayKey), ("vercel-ai-gateway", P::AiGatewayKey),
        ];
        for h in [HarnessId::Pi, HarnessId::Opencode] {
            for (name, p) in keys {
                if let Some(doc) = self.live_keyed_entry(h, name)
                    && (p == P::Copilot || api_keys::key_entry_secret(h,&doc).is_some()) {
                    out.entry(p).or_insert(doc);
                }
            }
        }
        let (slots, active) = self.hermes_slots();
        for slot in slots {
            if active.contains(&slot.account_key) && slot.credentials["auth_type"] == "api_key"
                && !slot.credentials["source"].as_str().is_some_and(|s| s.starts_with("env:"))
                && let Some((_, provider)) = keys.iter().find(|(k,_)| slot.store_key.as_deref() == Some(*k))
                && provider.is_api_key()
                && let Some(key) = str_field(&slot.credentials,"access_token") {
                out.entry(*provider).or_insert_with(|| json!({"key":key}));
            }
        }
        let config = &self.inner.config;
        for (name,p) in [("nous",P::Nous), ("xai-oauth",P::XaiOauth)] {
            if let Some(record) = self.box_hermes(cache,name,p).await { out.insert(p,record); }
        }
        if let Some(doc) = read_json(&config.hermes_home.join("auth.json"))
            && let Some(record) = doc["providers"].get("openai-codex") {
            out.entry(P::Codex).or_insert_with(|| record.clone());
        }
        let muse = self.muse_active().and_then(|slot| {
            let root = config.private_root().ok()?;
            read_json(&root.join("muse-homes").join(slot.id).join("config/muse/auth.json"))
        }).or_else(|| read_json(&config.muse_config_root.join("muse/auth.json")));
        if let Some(doc) = muse { out.insert(P::Muse,doc); }
        if let Some(doc) = self.box_antigravity(cache).await { out.insert(P::Antigravity,doc); }
        out
    }
}

#[cfg(test)]
mod box_link_tests {
    use super::*;
    use tokio::{io::{AsyncReadExt,AsyncWriteExt}, net::TcpListener};

    fn document(refresh: &str) -> Value {
        json!({"mode":"fixture","nested":{"keep":true},
            "tokens":{"access_token":"e30.eyJleHAiOjF9.sig","refresh_token":refresh,
                "account_id":"fixture","extra":[1,2]}})
    }

    async fn fixture(root: &Path) -> (BoxAccounts, TcpListener, PathBuf) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}",listener.local_addr().unwrap());
        let config = AgentAccountsConfig::isolated(root);
        let file = config.codex_auth_file();
        std::fs::create_dir_all(&config.codex_home).unwrap();
        std::fs::write(&file,document("first").to_string()).unwrap();
        let accounts = AgentAccounts::with_endpoints(config, ProbeEndpoints {
            openai_auth: base.clone(), claude_token: base, allow_loopback_http: true,
            ..Default::default()
        },Default::default());
        (BoxAccounts { accounts, cache: Default::default() }, listener, file)
    }

    async fn reply(listener: &TcpListener, source: &BoxAccounts, status: &str, change: impl FnOnce()) {
        let (mut socket,_) = tokio::time::timeout(Duration::from_secs(5),listener.accept()).await.unwrap().unwrap();
        let mut bytes = vec![0;4096];
        let mut n = 0;
        loop {
            let count = socket.read(&mut bytes[n..]).await.unwrap();
            assert!(count > 0);
            n += count;
            if bytes[..n].ends_with(b"}") { break; }
        }
        assert!(source.inner.ops.try_lock().is_ok());
        change();
        let body = json!({"access_token":"new","refresh_token":"rotated","id_token":"new-id","expires_in":86400}).to_string();
        socket.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    }

    #[tokio::test]
    async fn one_rotation_for_concurrent_boxes_preserves_fields() {
        let dir = tempfile::tempdir().unwrap();
        let (source, listener, file) = fixture(dir.path()).await;
        let (first, second, _) = tokio::join!(source.active(), source.active(), reply(&listener,&source,"200 OK",||{}));
        for grants in [first,second] {
            assert_eq!(grants.len(),1);
            assert_eq!(grants[0].access_token,"new");
        }
        let mut expected = document("rotated");
        expected["tokens"]["access_token"] = json!("new");
        expected["tokens"]["id_token"] = json!("new-id");
        let mut live = read_json(&file).unwrap();
        assert!(live.as_object_mut().unwrap().remove("last_refresh").is_some());
        assert_eq!(live,expected);
    }

    #[tokio::test]
    async fn claude_rotation_keeps_cli_metadata_at_home() {
        let dir = tempfile::tempdir().unwrap();
        let (source, listener, file) = fixture(dir.path()).await;
        std::fs::write(&file, "{}").unwrap();
        let doc = json!({"other":{"keep":"local"},"claudeAiOauth":{
            "accessToken":"old","refreshToken":"fixture","expiresAt":1,"extra":[1,2]
        }});
        source.write_claude_credentials(&doc).await.unwrap();
        let (grants,_) = tokio::join!(source.active(),reply(&listener,&source,"200 OK",||{}));
        assert_eq!(grants.len(),1);
        assert_eq!(grants[0].access_token,"new");
        let grant = serde_json::to_string(&grants).unwrap();
        assert!(!grant.contains("rotated") && !grant.contains("local"));
        let live = source.read_claude_credentials().await.0.unwrap();
        assert_eq!(live["other"],doc["other"]);
        assert_eq!(live["claudeAiOauth"]["extra"],doc["claudeAiOauth"]["extra"]);
        assert_eq!(live["claudeAiOauth"]["refreshToken"],"rotated");
    }

    #[tokio::test]
    async fn cli_change_wins_during_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let (source, listener, file) = fixture(dir.path()).await;
        let mut changed = document("other");
        changed["tokens"]["access_token"] = json!("cli");
        let (grants,_) = tokio::join!(source.active(),reply(&listener,&source,"200 OK",|| {
            std::fs::write(&file,changed.to_string()).unwrap();
        }));
        assert_eq!(grants[0].access_token,"cli");
        assert_eq!(read_json(&file).unwrap(),changed);
    }

    #[tokio::test]
    async fn revoked_login_backs_off_until_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (source, listener, file) = fixture(dir.path()).await;
        for delay in [60,120,240,480,960,1800] {
            tokio::join!(source.active(),reply(&listener,&source,"400 Bad Request",||{}));
            source.cache.lock().await.latest = None;
            tokio::time::timeout(Duration::from_secs(2),source.active()).await.unwrap();
            let mut cache = source.cache.lock().await;
            let failure = cache.failures.get_mut(&P::Codex).unwrap();
            assert_eq!(failure.delay,Duration::from_secs(delay));
            if delay < 1800 { failure.next = Instant::now(); }
            else { break; }
            cache.latest = None;
        }
        assert_eq!(read_json(&file).unwrap(),document("first"));
        std::fs::write(&file,document("other").to_string()).unwrap();
        source.cache.lock().await.latest = None;
        let (grants,_) = tokio::join!(source.active(),reply(&listener,&source,"200 OK",||{}));
        assert_eq!(grants[0].access_token,"new");
        assert!(source.cache.lock().await.failures.is_empty());
    }
}
