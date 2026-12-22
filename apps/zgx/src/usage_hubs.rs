//! Device-scoped CLIProxyAPI connections for Usage.
use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{agents::hub_account_fields, auth::text, engine};

pub fn install(host: &ScriptHost) {
    host.async_action("usage_hubs.models", move |args| {
        let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
        let params = json!({
            "harness": arg("harness"), "accountId": arg("account"),
            "chatId": arg("chat"), "targetDeviceId": arg("device"),
        });
        async move {
            let data = engine::get().call("ListModels", params).await?;
            Ok(list(&data, |model| string(&model["id"])))
        }
    });
    for (action, method) in [
        ("usage_hubs.list", "ListUsageHubs"),
        ("usage_hubs.add", "AddUsageHub"),
        ("usage_hubs.update", "UpdateUsageHub"),
        ("usage_hubs.remove", "RemoveUsageHub"),
        ("usage_hubs.use_reset", "UseUsageHubReset"),
    ] {
        host.async_action(action, move |args| {
            let params = params(method, &args);
            async move {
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
}
