//! Desktop bindings for the two PR streams. Dropping a watch releases engine demand.
use std::{cell::RefCell, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine::{self, rpc::{Rpc, Watch}};
use crate::plugins::{json_value, value_json};

fn rename(value: Json, snake: bool) -> Json {
    match value {
        Json::Array(rows) => Json::Array(rows.into_iter().map(|row| rename(row, snake)).collect()),
        Json::Object(fields) => Json::Object(fields.into_iter().map(|(key, value)| {
            let mut out = String::new();
            let mut upper = false;
            for c in key.chars() {
                if snake && c.is_ascii_uppercase() {
                    out.push('_');
                    out.push(c.to_ascii_lowercase());
                } else if !snake && c == '_' {
                    upper = true;
                } else {
                    out.push(if upper { c.to_ascii_uppercase() } else { c });
                    upper = false;
                }
            }
            (out, rename(value, snake))
        }).collect()),
        other => other,
    }
}

struct Stream {
    shared: Rc<Shared>,
    method: &'static str,
    params: Option<Json>,
    watch: Option<Watch>,
}

impl Stream {
    fn connect(&mut self, rpc: &Rpc) {
        let Some(params) = self.params.clone() else { return };
        let shared = self.shared.clone();
        let failed = shared.clone();
        self.watch = Some(rpc.watch_ending(self.method, params,
            move |item| {
                shared.set(json_value(&rename(item, true)));
            },
            move |error| {
                if !error.is_empty() {
                    failed.set(json_value(&json!({"error":error})));
                }
            },
        ));
    }
}

pub fn install(host: &ScriptHost) {
    for (action, key, method) in [
        ("pr_care.watch", "pr_care", "WatchPrCare"),
        ("reviews.watch", "reviews", "WatchReviews"),
    ] {
        let stream = Rc::new(RefCell::new(Stream {
            shared: Rc::new(host.shared(key, Value::Nil)), method, params: None, watch: None,
        }));
        let weak = Rc::downgrade(&stream);
        engine::get().on_connect(move |rpc| {
            if let Some(stream) = weak.upgrade() {
                stream.borrow_mut().connect(rpc);
            }
        });
        host.action(action, move |args| {
            if crate::plugins::preview::refuse(action).is_err() { return }
            let mut params = rename(value_json(&args), false);
            let stop = params.as_object_mut().and_then(|p| p.remove("stop")) == Some(Json::Bool(true));
            let mut stream = stream.borrow_mut();
            if stop && stream.params.as_ref() != Some(&params) { return }
            stream.watch = None;
            stream.shared.set(Value::Nil);
            stream.params = (!stop).then_some(params);
            if let Some(rpc) = engine::get().current() {
                stream.connect(&rpc);
            }
        });
    }
    for (action, method) in [
        ("pr_care.set", "SetPrCare"),
        ("pr_care.get_settings", "GetPrCareSettings"),
        ("pr_care.set_settings", "SetPrCareSettings"),
        ("reviews.start", "StartReview"),
        ("reviews.cancel", "CancelReview"),
        ("reviews.triage", "TriageFinding"),
        ("reviews.send", "SendFindings"),
        ("reviews.get_settings", "GetReviewSettings"),
        ("reviews.set_settings", "SetReviewSettings"),
    ] {
        host.async_action(action, move |args| {
            let allowed = crate::plugins::preview::refuse(action);
            let mut params = rename(value_json(&args), false);
            if !params.is_object() { params = json!({}) }
            async move {
                allowed?;
                let item = engine::get().call(method, params).await?;
                Ok(json_value(&rename(item, true)))
            }
        });
    }
}
