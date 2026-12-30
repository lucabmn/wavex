//! Device-scoped CLIProxyAPI connections for Usage.
use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{agents::hub_account_fields, auth::text, chat::model_value, engine};

pub fn install(host: &ScriptHost) {
    // A hub account's models as whole rows, the same as an agent's own in the picker: name, reasoning levels, options, provider, the one default.
    host.async_action("usage_hubs.models", move |args| {
        let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
        let harness = arg("harness").unwrap_or_default();
        let params = json!({
            "harness": harness, "accountId": arg("account"),
            "chatId": arg("chat"), "targetDeviceId": arg("device"),
        });
        async move {
            let data = engine::get().call("ListModels", params).await?;
            Ok(models(&harness, &data))
        }
    });
    for (action, method) in [
        ("usage_hubs.list", "ListUsageHubs"),
        ("usage_hubs.add", "AddUsageHub"),
        ("usage_hubs.update", "UpdateUsageHub"),
        ("usage_hubs.remove", "RemoveUsageHub"),
        ("usage_hubs.use_reset", "UseUsageHubReset"),
        ("usage_hubs.share", "ShareUsageHub"),
    ] {
        host.async_action(action, move |args| {
            let params = params(method, &args);
            // The preview of a plugin sees the hubs, and changes none.
            let allowed = if method == "ListUsageHubs" { Ok(()) } else { crate::plugins::preview::refuse(action) };
            async move {
                allowed?;
                let data = engine::get().call(method, params).await?;
                Ok(match method {
                    "ListUsageHubs" => Value::record([("hubs", list(&data["hubs"], hub))]),
                    "RemoveUsageHub" => Value::Bool(true),
                    _ => hub(&data),
                })
            }
        });
    }
}

fn params(method: &str, args: &Value) -> Json {
    let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
    let mut params = match method {
        "ListUsageHubs" => json!({"force": matches!(args.field("force"), Some(Value::Bool(true)))}),
        "UseUsageHubReset" => json!({
            "hubId": arg("hub"), "accountId": arg("account"), "creditId": arg("credit"),
        }),
        "RemoveUsageHub" => json!({"id": arg("id")}),
        // Sent to the hub's device (`device`), which sets the same hub up on `to`.
        "ShareUsageHub" => json!({"id": arg("id"), "toDeviceId": arg("to")}),
        _ => {
            let mut fields = json!({
                "name": args.field("name").map(text), "url": arg("url"), "managementKey": arg("key"),
            });
            if let Some(Value::Bool(enabled)) = args.field("use_for_chats") {
                fields["useForChats"] = json!(enabled);
            }
            if let Some(key) = args.field("client_key") {
                fields["clientKey"] = json!(text(key));
            }
            if method == "UpdateUsageHub" {
                fields["id"] = json!(arg("id"));
            } else if let Some(via) = arg("via") {
                // The hub runs on another of the person's devices: the address is that device's.
                fields["viaDeviceId"] = json!(via);
            }
            fields
        }
    };
    if let Some(device) = arg("device") {
        params["targetDeviceId"] = json!(device);
    }
    params
}

fn list(data: &Json, map: impl Fn(&Json) -> Value) -> Value {
    Value::List(
        data.as_array()
            .into_iter()
            .flatten()
            .map(map)
            .collect::<Vec<_>>()
            .into(),
    )
}

fn string(data: &Json) -> Value {
    data.as_str().map_or(Value::Nil, Value::from)
}

/// `ListModels`' rows (bare or under `models`) as the picker's: an engine that still answers with ids alone gets rows named by them.
fn models(harness: &str, data: &Json) -> Value {
    let rows = if data.is_array() { data } else { &data["models"] };
    let rows: Vec<Json> = rows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| match m {
            Json::String(id) if !id.is_empty() => Some(json!({ "id": id })),
            Json::Object(_) if m["id"].as_str().is_some_and(|id| !id.is_empty()) => {
                let mut row = m.clone();
                // A provider said by its id alone is named by it too; the page gives it its proper name.
                if let Some(id) = m["provider"].as_str().filter(|p| !p.is_empty()) {
                    row["provider"] = json!({ "id": id, "name": id });
                }
                Some(row)
            }
            _ => None,
        })
        .collect();
    Value::List(rows.iter().map(|m| model_value(harness, m)).collect::<Vec<_>>().into())
}

fn hub(data: &Json) -> Value {
    let accounts = list(&data["accounts"], |account| {
        let mut fields = hub_account_fields(account);
        fields.extend([
            ("hub", string(&data["id"])),
            ("harness", string(&account["harness"])),
            ("models", list(&account["models"], string)),
            ("disabled", Value::Bool(account["disabled"] == true)),
            ("unsupported", Value::Bool(account["unsupported"] == true)),
        ]);
        Value::record(fields)
    });
    Value::record([
        ("id", string(&data["id"])),
        ("name", string(&data["name"])),
        ("url", string(&data["url"])),
        ("api", string(&data["api"])),
        ("use_for_chats", Value::Bool(data["useForChats"] == true)),
        // Why chats don't run through it right now, though they are meant to; which agents it serves; the device it runs on, when that's another one.
        ("chat_error", string(&data["chatError"])),
        ("chat_harnesses", list(&data["chatHarnesses"], string)),
        ("via", string(&data["viaDeviceId"])),
        ("state", string(&data["state"])),
        ("error", string(&data["error"])),
        (
            "fetched",
            data["fetchedAt"]
                .as_i64()
                .map_or(Value::Nil, |ms| Value::from(ms as f64 / 1000.)),
        ),
        ("accounts", accounts),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suite(prefix: &str, at_least: usize) {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some(prefix), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the suite runs");
        assert!(report.outcomes.len() >= at_least, "only {} tests matched", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
    }

    /// `ui/tests/usage_hubs.test.luau`, on `ui/usage_hubs_fixture.luau`'s stand-in for the host actions.
    #[test]
    fn the_usage_hubs_luau_suite_passes() {
        suite("usage hubs:", 24);
    }

    /// `ui/tests/hub_chats.test.luau`: a hub's account and models in the model picker.
    #[test]
    fn the_hub_chats_luau_suite_passes() {
        suite("hub chats:", 5);
    }

    #[test]
    fn usage_hubs_records_share_the_account_meters_and_reset_list() {
        let value = hub(&json!({
            "id":"h", "name":"Test", "state":"ok", "api":"v8", "fetchedAt":123000,
            "accounts":[{
                "id":"a", "provider":"codex", "harness":"codex", "models":["model"],
                "email":"test@example.invalid", "planLabel":"ChatGPT Plus", "usageFetchedAt":122000,
                "usageWindows":[
                    {"label":"Session","usedFraction":0.25,"resetsAt":"2030-01-01T00:00:00Z"},
                    {"label":"Week","usedFraction":0.5}
                ],
                "codexResetCredits":{"availableCount":1,"credits":[{"id":"c"}]}
            }]
        }));
        assert_eq!(value.field("fetched").and_then(Value::as_f64), Some(123.));
        let accounts = value.field("accounts").unwrap().list().to_vec();
        let row = &accounts[0];
        assert_eq!(row.field("hub").map(text).as_deref(), Some("h"));
        assert_eq!(row.field("provider").map(text).as_deref(), Some("codex"));
        assert_eq!(row.field("session").and_then(Value::as_f64), Some(0.25));
        assert_eq!(row.field("week").and_then(Value::as_f64), Some(0.5));
        assert_eq!(
            row.field("session_resets").and_then(Value::as_f64),
            Some(1893456000.)
        );
        assert_eq!(row.field("fetched").and_then(Value::as_f64), Some(122.));
        assert_eq!(row.field("banked").and_then(Value::as_f64), Some(1.));
        assert_eq!(row.field("resets").unwrap().list().len(), 1);
        assert_eq!(text(&row.field("models").unwrap().list()[0]), "model");
    }

    #[test]
    fn usage_hubs_actions_address_the_selected_device() {
        let args = Value::record([
            ("device", Value::from("cloud")),
            ("hub", Value::from("h")),
            ("account", Value::from("a")),
            ("credit", Value::from("c")),
        ]);
        assert_eq!(
            params("UseUsageHubReset", &args),
            json!({
                "targetDeviceId":"cloud", "hubId":"h", "accountId":"a", "creditId":"c",
            })
        );
        assert_eq!(params("ListUsageHubs", &Value::Nil), json!({"force":false}));
    }

    #[test]
    fn a_hub_is_added_through_another_device_and_shared_from_its_own() {
        let add = Value::record([
            ("url", Value::from("http://127.0.0.1:8317")),
            ("key", Value::from("k")),
            ("via", Value::from("desk")),
            ("use_for_chats", Value::Bool(true)),
        ]);
        let p = params("AddUsageHub", &add);
        assert_eq!(p["viaDeviceId"], json!("desk"));
        assert_eq!(p["useForChats"], json!(true));
        assert!(p.get("targetDeviceId").is_none());
        // A change never moves the hub to another device.
        assert!(params("UpdateUsageHub", &add).get("viaDeviceId").is_none());
        let share = Value::record([("id", Value::from("h")), ("to", Value::from("laptop")), ("device", Value::from("desk"))]);
        assert_eq!(params("ShareUsageHub", &share), json!({"id":"h", "toDeviceId":"laptop", "targetDeviceId":"desk"}));
    }

    #[test]
    fn a_hub_says_why_chats_dont_run_through_it_for_which_agents_and_from_where() {
        let value = hub(&json!({
            "id":"h", "useForChats":true, "chatError":"no_client_key",
            "chatHarnesses":["claude-code","codex"], "viaDeviceId":"desk", "accounts":[]
        }));
        assert_eq!(value.field("chat_error").map(text).as_deref(), Some("no_client_key"));
        assert_eq!(value.field("via").map(text).as_deref(), Some("desk"));
        let agents: Vec<String> = value.field("chat_harnesses").unwrap().list().iter().map(text).collect();
        assert_eq!(agents, ["claude-code", "codex"]);
        let quiet = hub(&json!({ "id":"h", "accounts":[] }));
        assert!(matches!(quiet.field("chat_error"), Some(Value::Nil) | None));
        assert!(matches!(quiet.field("via"), Some(Value::Nil) | None));
    }

    #[test]
    fn a_hubs_models_come_as_whole_rows_like_an_agents_own() {
        let rows = models("codex", &json!([
            { "id":"gpt-6.3-astra", "label":"GPT-6.3 Astra", "default":true, "reasoningLevels":["low","medium","high"],
              "provider": { "id":"openai", "name":"OpenAI" } },
            { "id":"gemini-3-pro", "label":"Gemini 3 Pro", "provider":"gemini" },
            "bare-id", "", 7
        ]));
        let rows = rows.list().to_vec();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].field("value").map(text).as_deref(), Some("codex/gpt-6.3-astra"));
        assert_eq!(rows[0].field("label").map(text).as_deref(), Some("GPT-6.3 Astra"));
        assert!(matches!(rows[0].field("default"), Some(Value::Bool(true))));
        assert_eq!(rows[0].field("efforts").map(Value::list).map(<[Value]>::len), Some(3));
        assert_eq!(rows[0].field("effort").map(text).as_deref(), Some("high"));
        let provider = rows[1].field("provider").cloned().expect("a provider");
        assert_eq!(provider.field("id").map(text).as_deref(), Some("gemini"));
        assert_eq!(rows[2].field("label").map(text).as_deref(), Some("bare-id"));
        assert_eq!(models("codex", &json!({ "models": [{ "id":"m" }] })).list().len(), 1);
    }
}
