use super::*;
use crate::model_catalogs::PickerSource;
use crate::model_source::{ModelList, ModelSource};
use serde_json::Value;
use wavex_proto::{Model, ModelProvider};

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Snapshot {
    list: ModelList,
    rows: Vec<Model>,
}

struct Provider {
    snapshot: Snapshot,
    accounts: AgentAccounts,
    harness: HarnessId,
    provider: &'static str,
    key: Zeroized,
    check: KeyCheck,
    path: PathBuf,
}

impl AgentAccounts {
    // OAuth tokens belong to the CLI. Never forward them (or gateway
    // credentials) to a vendor's public REST endpoint.
    fn model_key(&self, harness: HarnessId, provider: &str) -> Option<String> {
        let entry = match harness {
            HarnessId::ClaudeCode => self.claude_key()?.credentials,
            HarnessId::Codex => {
                if std::env::var_os("OPENAI_BASE_URL").is_some() {
                    return None;
                }
                let config = self.inner.config.codex_home.join("config.toml");
                if config.exists() {
                    let text = std::fs::read_to_string(config).ok()?;
                    if text.contains("model_provider") || text.contains("base_url") {
                        return None;
                    }
                }
                let auth = read_json(&self.inner.config.codex_auth_file())?;
                return str_field(&auth, "OPENAI_API_KEY").filter(|s| valid_key(s));
            }
            HarnessId::Pi | HarnessId::Opencode => self.live_keyed_entry(harness, provider)?,
            _ => return None,
        };
        if entry.get("baseUrl").is_some() || entry.get("base_url").is_some() {
            return None;
        }
        let key = key_entry_secret(harness, &entry)?;
        if !valid_key(&key) {
            return None;
        }
        // Third party stores can hold references or shell commands. Restrict
        // REST discovery to keys saved through this account manager.
        if matches!(harness, HarnessId::Pi | HarnessId::Opencode) {
            let detected = key_detected(harness, provider, &entry)?;
            self.read_slot(harness, &slot_id_for(harness, &detected.account_key))?;
        }
        Some(key)
    }

    pub(crate) fn model_sources(
        &self,
        harness: HarnessId,
        root: &Path,
    ) -> Vec<Box<dyn PickerSource>> {
        let providers = match harness {
            HarnessId::Codex => vec!["openai"],
            HarnessId::ClaudeCode | HarnessId::Pi | HarnessId::Opencode => {
                wavex_proto::providers::api_key_options(harness)
                    .into_iter()
                    .map(|o| o.provider)
                    .collect()
            }
            _ => return vec![],
        };
        providers
            .into_iter()
            .filter_map(|provider| {
                let key = self.model_key(harness, provider)?;
                let digest = crate::repos::hex(&Sha256::digest(key.as_bytes()));
                let path = root
                    .join("model-catalogs")
                    .join(harness.as_str())
                    .join(format!("api-{provider}-{digest}.json"));
                Some(Box::new(Provider {
                    snapshot: std::fs::read(&path)
                        .ok()
                        .and_then(|b| serde_json::from_slice(&b).ok())
                        .unwrap_or_default(),
                    accounts: self.clone(),
                    harness,
                    provider,
                    path,
                    key: zeroize_on_drop(key),
                    check: key_check(provider)?,
                }) as Box<dyn PickerSource>)
            })
            .collect()
    }
}

impl Provider {
    fn parse(&self, item: &Value) -> Option<Model> {
        let google = matches!(self.check.auth, KeyAuth::Google);
        let id = if google {
            if !item["supportedGenerationMethods"]
                .as_array()?
                .iter()
                .any(|m| m == "generateContent")
            {
                return None;
            }
            item["name"].as_str()?.strip_prefix("models/")?
        } else {
            item["id"].as_str()?
        };
        if id.is_empty()
            || id.len() > 256
            || id.starts_with('-')
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/@+-[]".contains(&b))
            || id.contains(&self.key.0)
            || [
                "embedding",
                "moderation",
                "realtime",
                "transcribe",
                "audio",
                "tts",
                "image",
                "whisper",
                "dall-e",
                "sora",
            ]
            .iter()
            .any(|part| id.to_ascii_lowercase().contains(part))
        {
            return None;
        }
        let label = ["display_name", "displayName", "name"]
            .into_iter()
            .filter_map(|key| item[key].as_str())
            .find(|name| {
                !name.trim().is_empty()
                    && name.len() <= 160
                    && !name.chars().any(char::is_control)
                    && !name.contains(&self.key.0)
                    && !name.starts_with("models/")
            })
            .unwrap_or(id);
        let provider =
            matches!(self.harness, HarnessId::Opencode | HarnessId::Pi).then(|| ModelProvider {
                id: self.provider.into(),
                name: self.check.vendor.into(),
            });
        Some(Model {
            id: if provider.is_some() {
                format!("{}/{id}", self.provider)
            } else {
                id.into()
            },
            label: label.into(),
            provider,
            description: None,
            default: false,
            reasoning_levels: vec![],
            options: vec![],
        })
    }

    async fn request(&self, client: &reqwest::Client, base: &str) -> Option<Vec<Model>> {
        let path = match self.provider {
            "openrouter" => "/api/v1/models",
            "xai" => "/v1/models",
            _ => self.check.path,
        };
        let mut req = client.get(format!("{base}{path}"));
        req = match self.check.auth {
            KeyAuth::Bearer => req.bearer_auth(&self.key.0),
            KeyAuth::Anthropic => req
                .header("x-api-key", &self.key.0)
                .header("anthropic-version", "2023-06-01")
                .query(&[("limit", 1000)]),
            KeyAuth::Google => req
                .header("x-goog-api-key", &self.key.0)
                .query(&[("pageSize", 1000)]),
        };
        let mut models = Vec::new();
        let mut remaining = 8 * 1024 * 1024;
        let mut cursor: Option<(&str, String)> = None;
        for _ in 0..8 {
            let mut page = req.try_clone()?;
            if let Some((param, token)) = cursor.take() {
                page = page.query(&[(param, token)]);
            }
            let mut response = page.send().await.ok()?.error_for_status().ok()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.ok()? {
                if chunk.len() > remaining {
                    return None;
                }
                remaining -= chunk.len();
                bytes.extend_from_slice(&chunk);
            }
            let body: Value = serde_json::from_slice(&bytes).ok()?;
            let rows = body
                .get("data")
                .or_else(|| body.get("models"))?
                .as_array()?;
            models.extend(rows.iter().filter_map(|row| self.parse(row)));
            if models.len() > 4096 {
                return None;
            }
            cursor = if body["has_more"] == true {
                Some(("after_id", body["last_id"].as_str()?.to_owned()))
            } else {
                body["nextPageToken"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| ("pageToken", s.to_owned()))
            };
            if cursor.is_none() {
                return (!models.is_empty()).then_some(models);
            }
        }
        None
    }
}

impl PickerSource for Provider {
    fn is_current(&self) -> bool {
        self.accounts
            .model_key(self.harness, self.provider)
            .as_ref()
            == Some(&self.key.0)
    }

    fn rows(&self) -> &[Model] {
        &self.snapshot.rows
    }
}

#[async_trait::async_trait]
impl ModelSource for Provider {
    fn cached(&self) -> &ModelList {
        &self.snapshot.list
    }

    async fn refresh(&mut self, client: &reqwest::Client) -> Result<(), &'static str> {
        let rows = tokio::time::timeout(
            Duration::from_secs(10),
            self.request(client, self.check.base),
        )
        .await
        .ok()
        .flatten()
        .ok_or("provider models unavailable")?;
        self.snapshot = Snapshot {
            list: ModelList {
                ids: rows.iter().map(|m| m.id.clone()).collect(),
                fetched_at: now_ms(),
            },
            rows,
        };
        if let Some(parent) = self.path.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && let Ok(bytes) = serde_json::to_vec(&self.snapshot)
        {
            let _ = write_file_atomic(&self.path, &bytes, true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn fixture(root: &Path, provider: &'static str) -> Provider {
        Provider {
            snapshot: Snapshot::default(),
            accounts: AgentAccounts::new(AgentAccountsConfig::isolated(root)),
            harness: HarnessId::Opencode,
            provider,
            key: zeroize_on_drop("fixture-only".into()),
            check: key_check(provider).unwrap(),
            path: root.join("cache.json"),
        }
    }

    #[tokio::test]
    async fn model_api_unknown_ids_are_launchable_and_secrets_stay_out_of_rows() {
        let dir = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = vec![0; 4096];
            let n = socket.read(&mut head).await.unwrap();
            let head = String::from_utf8_lossy(&head[..n]).to_ascii_lowercase();
            assert!(head.starts_with("get /api/v1/models "));
            assert!(head.contains("authorization: bearer fixture-only"));
            let body =
                r#"{"data":[{"id":"vendor/new:free"},{"id":"fixture-only"},{"id":"-flag"}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let source = fixture(dir.path(), "openrouter");
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let models = source.request(&client, &base).await.unwrap();
        server.await.unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "openrouter/vendor/new:free");
        assert_eq!(models[0].label, "vendor/new:free");
    }

    #[test]
    fn model_api_google_only_offers_generation_and_anthropic_uses_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let google = fixture(dir.path(), "google");
        let mut row = serde_json::json!({"name":"models/future"});
        assert!(google.parse(&row).is_none());
        row["supportedGenerationMethods"] = serde_json::json!(["generateContent"]);
        assert_eq!(google.parse(&row).unwrap().id, "google/future");
        let anthropic = fixture(dir.path(), "anthropic");
        let row = serde_json::json!({"id":"next", "display_name":"Next"});
        assert_eq!(anthropic.parse(&row).unwrap().label, "Next");
    }
}
