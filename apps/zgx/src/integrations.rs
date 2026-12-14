//! Integrations for the pages: the person's accounts in other services as
//! this device's engine lists them, connecting and removing one, and the
//! tool runs that wait for their yes (`WatchIntegrationRequests`, the shared
//! value `integrations.requests`).

use std::{cell::RefCell, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::engine::{self, rpc::Watch};
use crate::plugins::json_value;

#[derive(Default)]
struct Integrations {
    now: RefCell<Json>,
    shared: RefCell<Vec<Shared>>,
    watch: RefCell<Option<Watch>>,
}

thread_local! {
    static INTEGRATIONS: Rc<Integrations> = Rc::new(Integrations::default());
}

/// The engine shortens each line for its summary. The expanded review needs
/// the whole value that approval runs, including the end of long messages.
fn request_shown(request: &Json) -> Json {
    let mut shown = request.clone();
    if let Some(object) = shown.as_object_mut() {
        object.insert("at".into(), request["at"].as_i64().map_or(Json::Null, |at| json!(at / 1000)));
        if let Some(Json::Object(arguments)) = object.remove("arguments") {
            let lines = arguments.into_iter().map(|(field, value)| {
                let text = match value {
                    Json::String(text) => text,
                    other => other.to_string(),
                };
                json!({ "field": field, "value": text })
            }).collect();
            object.insert("lines".into(), Json::Array(lines));
        }
    }
    shown
}

fn requests_shown(now: &Json) -> Json {
    let list: Vec<Json> = now["requests"].as_array().into_iter().flatten().map(request_shown).collect();
    json!({ "requests": list })
}

/// What the engine lists, for the pages: nothing available until it says so.
fn listed(reply: &Json) -> Json {
    let apps = reply.get("apps").filter(|apps| apps.is_array()).cloned().unwrap_or_else(|| json!([]));
    json!({ "available": reply["available"] == true, "apps": apps })
}

impl Integrations {
    fn heard(&self, item: Json) {
        if *self.now.borrow() == item {
            return;
        }
        *self.now.borrow_mut() = item;
        let value = json_value(&requests_shown(&self.now.borrow()));
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

fn id_of(args: &Value, key: &str) -> String {
    args.field(key).map(text).unwrap_or_default()
}

pub fn install(host: &ScriptHost) {
    let integrations = INTEGRATIONS.with(Rc::clone);
    integrations
        .shared
        .borrow_mut()
        .push(host.shared("integrations.requests", json_value(&requests_shown(&integrations.now.borrow()))));
    if integrations.shared.borrow().len() == 1 {
        let weak = Rc::downgrade(&integrations);
        engine::get().on_connect(move |rpc| {
            let Some(integrations) = weak.upgrade() else { return };
            // An engine from before integrations answers with an error and
            // no item: the pages then show none.
            let heard = Rc::downgrade(&integrations);
            let watch = rpc.watch("WatchIntegrationRequests", json!({}), move |item| {
                if let Some(integrations) = heard.upgrade() {
                    integrations.heard(item);
                }
            });
            *integrations.watch.borrow_mut() = Some(watch);
        });
    }

    host.async_action("integrations.list", |_| {
        async move {
            let reply = engine::get().call("ListIntegrations", json!({})).await?;
            Ok(json_value(&listed(&reply)))
        }
    });

    // The answer is the page the person signs in on; the script opens it.
    host.async_action("integrations.connect", |args| {
        let allowed = crate::plugins::preview::refuse("integrations.connect");
        let app = id_of(&args, "app");
        async move {
            allowed?;
            let reply = engine::get().call("ConnectIntegration", json!({ "app": app })).await?;
            match reply["url"].as_str().filter(|url| url.starts_with("https://")) {
                Some(url) => Ok(Value::from(url)),
                None => Err("The sign-in page didn't come back; try again.".into()),
            }
        }
    });

    host.async_action("integrations.disconnect", |args| {
        let allowed = crate::plugins::preview::refuse("integrations.disconnect");
        let id = id_of(&args, "id");
        async move {
            allowed?;
            engine::get().call("DisconnectIntegration", json!({ "id": id })).await.map(|_| Value::Nil)
        }
    });

    host.async_action("integrations.answer", |args| {
        let allowed = crate::plugins::preview::refuse("integrations.answer");
        let id = id_of(&args, "id");
        let approve = args.field("approve").is_some_and(|v| v.truthy());
        async move {
            allowed?;
            let reply = engine::get().call("ResolveIntegrationRequest", json!({ "id": id, "approve": approve })).await?;
            Ok(json_value(&request_shown(&reply["request"])))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_you_can_expand_a_long_argument_past_the_engines_summary() {
        let mut app = crate::roster::tests::pages_at(
            "ui/agents_page_fixture.luau", Default::default(), Json::Null, false, |_, _| {},
        );
        app.host.run_command("agents_page.team");
        app.host.run_command("agents_page.open");
        let arguments = json!({"body": format!("{}End of message", "word ".repeat(820))});
        let lines = wavex_proto::integration_request_lines(arguments.as_object().unwrap());
        let requests = requests_shown(&json!({"requests": [{
            "id": "w-long", "app": "outlook", "appName": "Outlook", "title": "Send email", "byAgentId": "ada",
            "status": "pending", "arguments": arguments, "lines": lines
        }]}));
        app.host.shared("integrations.requests", Value::Nil).set(json_value(&requests));
        app.frames(30);
        assert!(app.host.open_route("/office/needs"), "the page of what needs the person");
        app.frames(30);
        app.click("#agent-writes >> role:button \"Show all\"");
        app.frames(10);
        assert!(app.texts().iter().any(|t| t.ends_with("End of message")));
        assert_eq!(app.error(), None);
    }

    #[test]
    fn a_request_is_read_with_its_moment_in_seconds_and_without_its_raw_arguments() {
        let kept = json!({ "requests": [{
            "id": "w1", "app": "outlook", "appName": "Outlook", "tool": "OUTLOOK_SEND_EMAIL", "title": "Send email",
            "arguments": { "to": "a@example.com" }, "lines": [{ "field": "to", "value": "a@example.com" }],
            "status": "pending", "at": 1_700_000_123_456_i64,
        }] });
        let shown = requests_shown(&kept);
        let first = &shown["requests"][0];
        assert_eq!(first["at"], 1_700_000_123);
        assert!(first.get("arguments").is_none());
        assert_eq!(first["lines"][0]["value"], "a@example.com");
        assert_eq!(requests_shown(&Json::Null), json!({ "requests": [] }));
    }

    #[test]
    fn what_the_engine_lists_is_nothing_until_it_says_integrations_are_there() {
        assert_eq!(listed(&Json::Null), json!({ "available": false, "apps": [] }));
        let reply = json!({ "available": true, "apps": [{ "id": "outlook", "name": "Outlook", "allowed": true }] });
        assert_eq!(listed(&reply)["apps"][0]["id"], "outlook");
        assert_eq!(listed(&reply)["available"], true);
    }
}
