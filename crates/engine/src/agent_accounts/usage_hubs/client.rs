//! Only the credential list negotiates the API version. A missing model or
//! a failed redemption must never cause a retry against another route.
use std::time::Duration;

use chrono::Utc;
use futures::{StreamExt, stream};
use reqwest::{Client, Response, Url};
use serde_json::{Value, json};
use tokio::time::timeout;
use wavex_proto::{
    AgentUsageWindow, HarnessId, UsageHub, UsageHubAccount, UseUsageHubResetParams, plan_usage,
};

use super::super::{
    CLAUDE_USAGE_URL, CODEX_CONSUME_RESET_URL, CODEX_RESET_CREDITS_URL, CODEX_USAGE_URL, now_ms,
    parse_codex_reset_credits,
};
use super::{DEADLINE, Result, Stored};

const GROK_USAGE: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
const OPTIONAL: Duration = Duration::from_secs(2);
const INVALID: &str = "not_a_hub";
const UNREACHABLE: &str = "unreachable";
const PROVIDER: &str = "Could not read provider limits.";

fn parse_url(input: &str) -> Result<Url> {
    let url = Url::parse(input.trim()).map_err(|_| INVALID)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(INVALID);
    }
    Ok(url)
}

pub(super) fn origin(input: &str) -> Result<String> {
    Ok(parse_url(input)?.origin().ascii_serialization())
}

pub(super) fn normalize(input: &str) -> Result<String> {
    let mut url = parse_url(input)?;
    url.set_query(None);
    url.set_fragment(None);
    let mut base = url.as_str().trim_end_matches('/');
    for suffix in ["/management.html", "/v8/management", "/v0/management"] {
        if base.to_ascii_lowercase().ends_with(suffix) {
            base = base[..base.len() - suffix.len()].trim_end_matches('/');
        }
    }
    Ok(base.to_owned())
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// A hub may reflect the Authorization header even in a successful response.
pub(super) fn echoes(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => s.contains(key),
        Value::Array(values) => values.iter().any(|v| echoes(v, key)),
        Value::Object(map) => map.values().any(|v| echoes(v, key)),
        _ => false,
    }
}

pub(super) async fn body(mut response: Response) -> Result<Value> {
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err("unauthorized"),
        500..=599 if response.status().as_u16() != 501 => return Err(UNREACHABLE),
        _ => return Err(INVALID),
    }
    let mut raw = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNREACHABLE)? {
        if raw.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(INVALID);
        }
        raw.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&raw).map_err(|_| INVALID)
}

struct Api<'a> {
    client: &'a Client,
    entry: &'a Stored,
    legacy: bool,
}

impl<'a> Api<'a> {
    fn version(&self) -> &'static str {
        if self.legacy { "v0" } else { "v8" }
    }

    fn files(&self) -> &'static str {
        if self.legacy {
            "auth-files"
        } else {
            "credentials"
        }
    }

    fn endpoint(&self, route: &str) -> String {
        format!(
            "{}/{}/management/{route}",
            self.entry.endpoint(),
            self.version()
        )
    }

    async fn list(client: &'a Client, entry: &'a Stored) -> Result<(Self, Vec<Value>)> {
        let mut api = Self {
            client,
            entry,
            legacy: false,
        };
        for attempt in 0..2 {
            let response = client
                .get(api.endpoint(api.files()))
                .bearer_auth(&entry.key)
                .send()
                .await
                .map_err(|_| UNREACHABLE)?;
            if attempt == 0 && matches!(response.status().as_u16(), 404 | 405 | 501) {
                api.legacy = !api.legacy;
                continue;
            }
            let mut list = body(response).await?;
            let files = list
                .get_mut("files")
                .and_then(Value::as_array_mut)
                .ok_or(INVALID)?;
            for file in files.iter() {
                if id(file).is_none()
                    || provider(file).is_none()
                    || echoes(file, &entry.key)
                    || entry.chat.as_ref().is_some_and(|c| !c.key.is_empty() && echoes(file, &c.key))
                {
                    return Err(INVALID);
                }
            }
            return Ok((api, std::mem::take(files)));
        }
        Err(INVALID)
    }

    async fn models(&self, account: &str) -> Result<Vec<String>> {
        let response = self
            .client
            .get(self.endpoint(&format!("{}/models", self.files())))
            .query(&[("name", account)])
            .bearer_auth(&self.entry.key)
            .send()
            .await
            .map_err(|_| UNREACHABLE)?;
        let value = body(response).await?;
        Ok(value["models"]
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .filter_map(|m| field(m, "id").or_else(|| m.as_str()))
            .filter(|m| {
                !m.contains(&self.entry.key)
                    && !self.entry.chat.as_ref().is_some_and(|c| !c.key.is_empty() && m.contains(&c.key))
            })
            .map(str::to_owned)
            .collect())
    }

    async fn post(&self, route: &str, data: Value) -> Result<Value> {
        let response = self
            .client
            .post(self.endpoint(route))
            .bearer_auth(&self.entry.key)
            .json(&data)
            .send()
            .await
            .map_err(|_| UNREACHABLE)?;
        body(response).await
    }

    async fn call(&self, file: &Value, request: Upstream<'_>) -> Result<Value> {
        let index = field(file, "auth_index").ok_or(PROVIDER)?;
        let mut header = json!({"Authorization":"Bearer $TOKEN$"});
        let url = match request {
            Upstream::Claude => {
                header["anthropic-beta"] = json!("oauth-2025-04-20");
                header["User-Agent"] = json!("claude-code/2.1.273");
                CLAUDE_USAGE_URL
            }
            Upstream::Grok => {
                header["x-xai-token-auth"] = json!("xai-grok-cli");
                header["x-grok-client-version"] = json!("1.0.77");
                header["User-Agent"] = json!("grok-cli/1.0.77");
                GROK_USAGE
            }
            _ => {
                header["Content-Type"] = json!("application/json");
                header["OpenAI-Beta"] = json!("codex-1");
                header["Originator"] = json!("Codex Desktop");
                if let Some(workspace) = field(&file["id_token"], "chatgpt_account_id") {
                    header["Chatgpt-Account-Id"] = json!(workspace);
                }
                match request {
                    Upstream::Credits => CODEX_RESET_CREDITS_URL,
                    Upstream::Consume(_) => CODEX_CONSUME_RESET_URL,
                    _ => CODEX_USAGE_URL,
                }
            }
        };
        let mut data = json!({"auth_index":index, "method":"GET", "url":url, "header":header});
        if let Upstream::Consume(payload) = request {
            data["method"] = json!("POST");
            data["data"] = Value::String(payload.to_string());
        }
        let route = if self.legacy {
            "api-call"
        } else {
            "requests/api-call"
        };
        let response = self.post(route, data).await?;
        if !matches!(response["status_code"].as_u64(), Some(200..=299)) {
            return Err(PROVIDER);
        }
        let value = serde_json::from_str(response["body"].as_str().ok_or(PROVIDER)?)
            .map_err(|_| PROVIDER)?;
        if echoes(&value, &self.entry.key)
            || self
                .entry
                .chat
                .as_ref()
                .is_some_and(|c| echoes(&value, &c.key))
        {
            return Err(PROVIDER);
        }
        Ok(value)
    }

    async fn account(&self, file: &Value) -> UsageHubAccount {
        // list() has already checked these two mandatory fields.
        let id = id(file).unwrap();
        let provider = provider(file).unwrap().to_ascii_lowercase();
        let mut row = UsageHubAccount {
            id: id.into(),
            auth_index: field(file, "auth_index").unwrap_or_default().into(),
            harness: match provider.as_str() {
                "codex" => Some(HarnessId::Codex),
                "claude" => Some(HarnessId::ClaudeCode),
                _ => None,
            },
            unsupported: !matches!(provider.as_str(), "codex" | "claude" | "xai" | "grok"),
            provider,
            email: field(file, "email").map(str::to_owned),
            disabled: file["disabled"] == true,
            ..Default::default()
        };
        let previous =
            self.entry.snapshot.accounts.iter().find(|a| {
                a.id == id && a.auth_index == row.auth_index && a.provider == row.provider
            });
        let (models, usage) = tokio::join!(
            timeout(OPTIONAL, self.models(id)),
            self.usage(file, &mut row),
        );
        row.models = models
            .ok()
            .and_then(Result::ok)
            .or_else(|| previous.map(|a| a.models.clone()))
            .unwrap_or_default();
        if let Err(error) = usage {
            row.usage_error = Some(error.into());
            if let Some(old) = previous {
                row.usage_windows = old.usage_windows.clone();
                row.usage_fetched_at = old.usage_fetched_at;
                row.plan_label = old.plan_label.clone();
            }
        }
        row
    }

    async fn usage(&self, file: &Value, row: &mut UsageHubAccount) -> Result<()> {
        if row.disabled || row.unsupported {
            return Ok(());
        }
        match row.provider.as_str() {
            "codex" => {
                let (usage, credits) = tokio::join!(
                    self.call(file, Upstream::Codex),
                    timeout(OPTIONAL, self.call(file, Upstream::Credits)),
                );
                if let Ok(Ok(body)) = credits
                    && let Some(mut available) = parse_codex_reset_credits(&body)
                {
                    let now = Utc::now();
                    available
                        .credits
                        .retain(|c| c.expires_at.is_some_and(|at| at > now));
                    available.credits.sort_by_key(|c| c.expires_at);
                    available.available_count = available.credits.len() as u64;
                    row.codex_reset_credits = Some(available);
                }
                let body = usage?;
                let claims = &file["id_token"];
                if body.get("rate_limit").is_none() && row.codex_reset_credits.is_none() {
                    return Err(PROVIDER);
                }
                let (windows, plan) = plan_usage::codex(&body).unwrap_or_default();
                row.usage_windows = windows;
                row.plan_label = plan.or_else(|| {
                    plan_usage::codex_plan(
                        field(&body, "plan_type")
                            .or_else(|| field(claims, "plan_type"))
                            .or_else(|| field(claims, "chatgpt_plan_type")),
                    )
                });
            }
            "claude" => {
                let body = self.call(file, Upstream::Claude).await?;
                row.plan_label = Some("Claude Subscription".into());
                row.usage_windows = claude(&body);
            }
            _ => {
                let body = self.call(file, Upstream::Grok).await?;
                row.usage_windows = grok(&body).into_iter().collect();
            }
        }
        for window in &mut row.usage_windows {
            window.used_fraction = window.used_fraction.clamp(0., 1.);
        }
        row.usage_fetched_at = Some(now_ms());
        Ok(())
    }
}

enum Upstream<'a> {
    Codex,
    Claude,
    Grok,
    Credits,
    Consume(&'a Value),
}

fn id(file: &Value) -> Option<&str> {
    field(file, "id").or_else(|| field(file, "name"))
}

fn provider(file: &Value) -> Option<&str> {
    field(file, "provider").or_else(|| field(file, "type"))
}

fn claude(body: &Value) -> Vec<AgentUsageWindow> {
    let mut windows = plan_usage::claude(body).unwrap_or_default();
    for limit in body["limits"].as_array().into_iter().flatten() {
        if limit["kind"] == "weekly_scoped"
            && let Some(name) = field(&limit["scope"]["model"], "display_name")
            && let Some(percent) = limit["percent"].as_f64()
        {
            windows.push(AgentUsageWindow {
                label: format!("{name} Week"),
                used_fraction: (percent / 100.) as f32,
                resets_at: plan_usage::parse_when(limit.get("resets_at")),
            });
        }
    }
    for (key, limit) in body.as_object().into_iter().flatten() {
        if let Some(model) = key.strip_prefix("seven_day_")
            && let Some(percent) = limit["utilization"].as_f64()
            && !windows
                .iter()
                .any(|w| w.label.eq_ignore_ascii_case(&format!("{model} Week")))
        {
            windows.push(AgentUsageWindow {
                label: format!("{model} Week"),
                used_fraction: (percent / 100.) as f32,
                resets_at: plan_usage::parse_when(limit.get("resets_at")),
            });
        }
    }
    windows
}

fn grok(body: &Value) -> Option<AgentUsageWindow> {
    let config = &body["config"];
    let period = &config["currentPeriod"];
    let label = match field(period, "type")
        .unwrap_or_default()
        .trim_start_matches("USAGE_PERIOD_TYPE_")
    {
        "WEEKLY" => "Week",
        "MONTHLY" => "Month",
        _ => "Subscription",
    };
    let end = plan_usage::parse_when(period.get("end"));
    // The billing endpoint omits zero for complete weekly/monthly periods.
    let percent = config["creditUsagePercent"].as_f64().or_else(|| {
        let start = plan_usage::parse_when(period.get("start"))?;
        (label != "Subscription" && start < end?).then_some(0.)
    })?;
    Some(AgentUsageWindow {
        label: label.into(),
        used_fraction: (percent / 100.) as f32,
        resets_at: end,
    })
}

pub(super) async fn read(client: &Client, entry: &Stored) -> Result<UsageHub> {
    let (api, files) = Api::list(client, entry).await?;
    let accounts = stream::iter(
        files
            .iter()
            .map(|file| api.account(file))
            .collect::<Vec<_>>(),
    )
    .buffered(4)
    .collect()
    .await;
    Ok(UsageHub {
        accounts,
        api: Some(api.version().into()),
        state: "ok".into(),
        error: None,
        fetched_at: Some(now_ms()),
        ..entry.snapshot.clone()
    })
}

// A stable request id protects retries after a timeout, including after restart.
fn redemption_id(workspace: &str, credit: &str) -> uuid::Uuid {
    // UUIDv5 in T3 Code's redemption namespace. This is an idempotency
    // identifier shared with other clients, never an authentication token.
    let mut hash = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
    hash.update(&[
        0x6f, 0x1c, 0x2a, 0x9e, 0x2d, 0x4b, 0x4c, 0x1e, 0x9a, 0x7f, 0x3b, 0x8d, 0x5e, 0x0c, 0x1a,
        0x42,
    ]);
    hash.update(format!("{workspace}:{credit}").as_bytes());
    uuid::Builder::from_sha1_bytes(hash.finish().as_ref()[..16].try_into().unwrap()).into_uuid()
}

pub(super) async fn reset(
    client: &Client,
    entry: &mut Stored,
    p: UseUsageHubResetParams,
) -> Result<()> {
    let index = entry
        .snapshot
        .accounts
        .iter()
        .position(|row| row.id == p.account_id)
        .ok_or("Unknown hub account.")?;
    let old = &entry.snapshot.accounts[index];
    let credit = old
        .codex_reset_credits
        .as_ref()
        .and_then(|list| {
            list.credits.iter().find(|c| {
                p.credit_id.as_ref().is_none_or(|id| id == &c.id)
                    && c.expires_at.is_some_and(|at| at > Utc::now())
            })
        })
        .ok_or("No available reset credit.")?;
    let deadline = tokio::time::Instant::now() + DEADLINE;
    let (api, files) = timeout(DEADLINE, Api::list(client, entry))
        .await
        .map_err(|_| UNREACHABLE)??;
    let file = files
        .iter()
        .find(|file| {
            id(file) == Some(&p.account_id)
                && provider(file) == Some("codex")
                && field(file, "auth_index") == Some(&old.auth_index)
                && file["disabled"] != true
        })
        .ok_or("The Codex account changed or is disabled.")?;
    let workspace = field(&file["id_token"], "chatgpt_account_id").unwrap_or(&old.id);
    let payload = json!({
        "credit_id": credit.id, "redeem_request_id": redemption_id(workspace, &credit.id),
    });
    let outcome = tokio::time::timeout_at(deadline, api.call(file, Upstream::Consume(&payload)))
        .await
        .map_err(|_| UNREACHABLE)??;
    match field(&outcome, "code") {
        Some("reset" | "already_redeemed") => {}
        Some("nothing_to_reset") => return Err("There is nothing to reset."),
        Some("no_credit") => return Err("No available reset credit."),
        _ => return Err("Unexpected reset result."),
    }

    // Once the provider accepted the credit, report any subsequent failure as
    // a warning on the account and do not offer the same credit again.
    let route = if api.legacy {
        "reset-quota"
    } else {
        "routing/cooldown/reset"
    };
    let cleared = matches!(
        timeout(
            OPTIONAL,
            api.post(route, json!({"auth_index":old.auth_index}))
        )
        .await,
        Ok(Ok(_))
    );
    let mut row = timeout(DEADLINE, api.account(file))
        .await
        .unwrap_or_else(|_| {
            let mut row = old.clone();
            row.usage_error = Some("Reset used. Could not refresh limits.".into());
            row
        });
    if let Some(list) = &mut row.codex_reset_credits {
        list.credits.retain(|c| c.id != credit.id);
        list.available_count = list.credits.len() as u64;
    }
    if !cleared {
        row.usage_error = Some("Reset used. Could not clear the hub cooldown.".into());
    }
    entry.snapshot.api = Some(api.version().into());
    entry.snapshot.accounts[index] = row;
    Ok(())
}
