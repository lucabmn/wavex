//! `skills.sync`: Settings → Skills asks the engine's `SkillSync` for the
//! person's own skills, kept the same on all their personal devices
//! (`ui/account/skill_sync.luau`, `ui/screens/settings/skills.luau`).
//!
//! Only the page's actions and their own keys pass, and every call names the
//! computer it is for, as `projects.git` does: an unknown device never turns
//! into this one, or this one into another.

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{auth::text, engine};

pub fn install(host: &ScriptHost) {
    host.async_action("skills.sync", |arg| {
        // A preview may look, but not change what syncs.
        let read_only = matches!(field(&arg, "action").as_deref(), Some("status" | "versions"));
        let allowed = if read_only { Ok(()) } else { crate::plugins::preview::refuse("skills.sync") };
        async move {
            allowed?;
            let params = sync_params(&arg)?;
            let result = engine::get().call("SkillSync", params).await?;
            Ok(Value::from_json(&result.to_string()).unwrap_or(Value::Nil))
        }
    });
}

fn sync_params(arg: &Value) -> Result<Json, String> {
    let device = field(arg, "device").ok_or("Choose a computer")?;
    let action = field(arg, "action").ok_or("Choose a skill sync action")?;
    let mut params = json!({ "targetDeviceId": device, "action": action });
    let needs: &[&str] = match action.as_str() {
        "status" | "syncNow" => &[],
        "setEnabled" => &["enabled"],
        "setLocalOnly" => &["key", "localOnly"],
        "versions" => &["key"],
        "restore" => &["key", "version"],
        _ => return Err("Unknown skill sync action".into()),
    };
    for key in needs {
        if arg.field(key).is_none() {
            return Err(format!("Missing {key}"));
        }
    }
    let takes: &[&str] = match action.as_str() {
        "setEnabled" => &["enabled"],
        "setLocalOnly" => &["key", "localOnly"],
        "versions" => &["key"],
        "restore" => &["key", "version"],
        _ => &[],
    };
    for &key in takes {
        let Some(value) = arg.field(key) else { continue };
        params[key] = match key {
            "enabled" | "localOnly" => Json::Bool(value.truthy()),
            "version" => match value {
                Value::Num(n) if n.fract() == 0.0 => json!(*n as i64),
                Value::Num(n) => json!(*n),
                _ => Json::from(field(arg, key).ok_or_else(|| format!("Missing {key}"))?),
            },
            _ => Json::from(field(arg, key).ok_or_else(|| format!("Missing {key}"))?),
        };
    }
    Ok(params)
}

fn field(arg: &Value, key: &str) -> Option<String> {
    arg.field(key).map(text).filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zgx_script::Value;

    fn arg(json: &str) -> Value {
        Value::from_json(json).unwrap()
    }

    #[test]
    fn skill_sync_names_the_computer_and_passes_only_its_own_keys() {
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"status","key":"ignored","remote":true,"token":"x"}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"status"})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"setEnabled","enabled":false}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"setEnabled","enabled":false})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"setLocalOnly","key":"claude/pdf","localOnly":true,"path":"/etc"}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"setLocalOnly","key":"claude/pdf","localOnly":true})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"versions","key":"claude/pdf"}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"versions","key":"claude/pdf"})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"restore","key":"claude/pdf","version":"v2"}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"restore","key":"claude/pdf","version":"v2"})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"mac","action":"restore","key":"claude/pdf","version":7}"#)).unwrap(),
            json!({"targetDeviceId":"mac","action":"restore","key":"claude/pdf","version":7})
        );
        assert_eq!(
            super::sync_params(&arg(r#"{"device":"box","action":"syncNow"}"#)).unwrap(),
            json!({"targetDeviceId":"box","action":"syncNow"})
        );
    }

    /// `ui/tests/skill_sync.test.luau`: Settings → Skills on
    /// `ui/skills_fixture.luau`'s stand-in for the engine.
    #[test]
    fn the_skill_sync_luau_suite_passes() {
        let ui = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut said = Vec::new();
        let report = zgx_script::test_runner::run(&ui, Some("skill sync:"), |outcome| {
            if let Some(failure) = &outcome.failure {
                said.push(format!("{}: {failure}", outcome.name));
            }
        })
        .expect("the skill sync suite runs");
        assert!(report.outcomes.len() >= 9, "only {} tests matched", report.outcomes.len());
        assert_eq!(report.failed(), 0, "{}", said.join("\n"));
    }

    #[test]
    fn skill_sync_refuses_what_the_page_never_asks() {
        // No computer: never this one by default.
        assert!(super::sync_params(&arg(r#"{"action":"status"}"#)).is_err());
        assert!(super::sync_params(&arg(r#"{"device":"  ","action":"status"}"#)).is_err());
        assert!(super::sync_params(&Value::Nil).is_err());
        for action in ["upload", "download", "delete", "", "Status"] {
            let given = format!(r#"{{"device":"mac","action":"{action}"}}"#);
            assert!(super::sync_params(&arg(&given)).is_err(), "{action} passed");
        }
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"setEnabled"}"#)).is_err());
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"setLocalOnly","key":"k"}"#)).is_err());
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"restore"}"#)).is_err());
        // The engine restores only a named version, a deleted skill's too.
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"restore","key":"claude:old"}"#)).is_err());
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"restore","key":"claude:old","version":""}"#)).is_err());
        assert!(super::sync_params(&arg(r#"{"device":"mac","action":"versions","key":""}"#)).is_err());
    }
}
