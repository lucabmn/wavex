use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{auth::text, engine};

pub fn install(host: &ScriptHost) {
    host.async_action("projects.git", |arg| {
        let allowed = crate::plugins::preview::refuse("projects.git");
        async move {
            allowed?;
            let params = git_params(&arg)?;
            let result = if params["action"] == "copy" {
                copy_branch(params).await?
            } else {
                engine::get().call("ProjectGit", params).await?
            };
            Ok(value(&result))
        }
    });
    host.async_action("projects.folders", |arg| async move {
        let mut params = json!({});
        if let Some(path) = field(&arg, "path") {
            params["path"] = Json::from(path);
        }
        let found = call("ListFolders", params, &arg).await?;
        let entries: Vec<Json> = found["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                json!({
                    "name": e["name"],
                    "is_dir": e["isDir"].as_bool().unwrap_or(false),
                    "is_repo": e["isRepo"].as_bool().unwrap_or(false),
                })
            })
            .collect();
        Ok(value(&json!({ "path": found["path"], "entries": entries, "truncated": found["truncated"].as_bool().unwrap_or(false) })))
    });
    host.async_action("projects.drives", |arg| async move {
        let found = call("ListDrives", json!({}), &arg).await?;
        Ok(value(&found["drives"]))
    });
    host.async_action("projects.search_home", |arg| async move {
        let query = field(&arg, "query").unwrap_or_default();
        let found = call("SearchHomeFolders", json!({ "query": query, "limit": 20 }), &arg).await?;
        let matches: Vec<Json> = found["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| json!({ "path": m["path"], "relative": m["relative"], "is_repo": m["isRepo"].as_bool().unwrap_or(false) }))
            .collect();
        Ok(value(&json!({ "matches": matches, "indexing": found["indexing"].as_bool().unwrap_or(false) })))
    });
    host.async_action("projects.release_home", |arg| async move {
        let _ = call("ReleaseHomeFolderSearch", json!({}), &arg).await;
        Ok(Value::Nil)
    });
    host.async_action("projects.clone", |arg| { let allowed = crate::plugins::preview::refuse("projects.clone"); async move { allowed?;
        let url = field(&arg, "url").ok_or("Type the repository's address")?;
        let parent = field(&arg, "parent").ok_or("Choose where to clone it")?;
        let repo = call("CloneRepo", json!({ "url": url, "parent": parent }), &arg).await?;
        Ok(value(&json!({ "path": repo["path"], "name": repo["name"] })))
    } });
    host.async_action("projects.create", |arg| async move {
        let device = field(&arg, "device").ok_or("Choose a device")?;
        let path = field(&arg, "path").ok_or("Choose a folder")?;
        let id = crate::sessions::new_id();
        let mut params = json!({
            "op": "createSpace",
            "spaceId": id,
            "deviceId": device,
            "path": path,
            "gitDetected": arg.field("git").is_some_and(Value::truthy),
        });
        if let Some(repo) = field(&arg, "repo") {
            params["githubRepo"] = Json::from(repo);
        }
        engine::get().call("Mutate", params).await?;
        Ok(Value::from(id.as_str()))
    });
    host.async_action("projects.delete", |id| { let allowed = crate::plugins::preview::refuse("projects.delete"); async move {
        allowed?;
        let id = text(&id);
        if id.is_empty() {
            return Err("no project".into());
        }
        engine::get().call("Mutate", json!({ "op": "deleteSpace", "spaceId": id })).await?;
        Ok(Value::Nil)
    } });
}

// Always name the owner, even for this computer. An unavailable device
// must never turn a remote operation into one on the main desktop.
// Transfer data stays in native code. Each engine independently verifies
// the authenticated caller, pinned commit, and local checkout location.
async fn copy_branch(mut params: Json) -> Result<Json, String> {
    let source = params["source"]
        .as_str()
        .ok_or("Choose a source computer")?
        .to_owned();
    let target = params["targetDeviceId"]
        .as_str()
        .ok_or("Choose a destination computer")?
        .to_owned();
    if source == target {
        return Err("Choose another computer.".into());
    }
    let engine = engine::get();
    let call = |value| engine.call("ProjectGit", value);
    let mut export = params.clone();
    export["targetDeviceId"] = json!(source);
    export["action"] = json!("export");
    let ready = call(export).await.map_err(copy_error)?;
    let len = ready["size"]
        .as_u64()
        .filter(|n| *n > 0 && *n <= 512 << 20)
        .ok_or("Invalid project size")?;
    let read = ready["flow"].as_str().ok_or("No transfer session")?;
    let mut incoming = Json::Null;
    let result = async {
        incoming = call(json!({"targetDeviceId":target,"action":"receive","size":len})).await?;
        let write = incoming["flow"].as_str().ok_or("No destination session")?;
        let mut offset = 0u64;
        while offset < len {
            let mut chunk = call(json!({"targetDeviceId":source,"action":"readBlock","flow":read,"offset":offset})).await?;
            let next = chunk["offset"].as_u64().filter(|n| *n > offset && *n <= len).ok_or("Invalid transfer offset")?;
            let reply = call(json!({"targetDeviceId":target,"action":"writeBlock","flow":write,"offset":offset,"data":chunk["data"].take()})).await?;
            if reply["offset"].as_u64() != Some(next) {
                return Err("Transfer interrupted. Please retry.".to_owned());
            }
            offset = next;
        }
        params["flow"] = json!(write);
        params["action"] = json!("import");
        call(params).await
    }.await;
    if result.is_err() {
        for (device, flow) in [(&source, Some(read)), (&target, incoming["flow"].as_str())] {
            if let Some(id) = flow {
                let _ =
                    call(json!({"targetDeviceId":device,"action":"cancelCopy","flow":id})).await;
            }
        }
    }
    result.map_err(copy_error)
}

fn copy_error(message: String) -> String {
    if message.contains("unknown variant") || message.contains("unknown method") {
        return "Update Wavex on both computers to 4.0.1 or later, or use Clone & link.".into();
    }
    message
}

fn git_params(arg: &Value) -> Result<Json, String> {
    let device = field(arg, "device").ok_or("Choose a computer")?;
    let action = field(arg, "action").ok_or("Choose a Git action")?;
    // Block IDs and transport operations belong to the desktop relay only.
    if !matches!(
        action.as_str(),
        "copy"
            | "attach"
            | "clone"
            | "status"
            | "push"
            | "pull"
            | "fetch"
            | "auth"
            | "login"
            | "loginStatus"
    ) {
        return Err("Unknown project action".into());
    }
    let mut params = json!({ "targetDeviceId": device, "action": action });
    for key in [
        "space",
        "path",
        "repository",
        "origin",
        "head",
        "branch",
        "flow",
        "name",
        "source",
    ] {
        if let Some(value) = field(arg, key) {
            params[key] = Json::from(value);
        }
    }
    Ok(params)
}

async fn call(method: &str, mut params: Json, arg: &Value) -> Result<Json, String> {
    if arg.field("remote").is_some_and(Value::truthy)
        && let Some(device) = field(arg, "device")
    {
        params["targetDeviceId"] = Json::from(device);
    }
    engine::get().call(method, params).await
}

fn field(arg: &Value, key: &str) -> Option<String> {
    arg.field(key).map(text).filter(|s| !s.trim().is_empty())
}

fn value(json: &Json) -> Value {
    Value::from_json(&json.to_string()).unwrap_or(Value::Nil)
}

#[cfg(test)]
mod tests {
    #[test]
    fn git_never_falls_back_to_this_computer_or_forwards_credentials() {
        let arg = zgx_script::Value::from_json(r#"{"device":"box","action":"login","token":"ignored","remote":false}"#).unwrap();
        assert_eq!(super::git_params(&arg).unwrap(), serde_json::json!({"targetDeviceId":"box","action":"login"}));
        assert!(super::git_params(&zgx_script::Value::Nil).is_err());
        let internal = zgx_script::Value::from_json(r#"{"device":"box","action":"export","space":"sample"}"#).unwrap();
        assert!(super::git_params(&internal).is_err());
        let copy = zgx_script::Value::from_json(r#"{"device":"box","action":"copy","source":"mac","name":"Sample","path":"~","branch":"feature/example","head":"abc123","token":"ignored"}"#).unwrap();
        assert_eq!(super::git_params(&copy).unwrap(), serde_json::json!({"targetDeviceId":"box","action":"copy","source":"mac","name":"Sample","path":"~","branch":"feature/example","head":"abc123"}));
    }

    #[test]
    fn another_devices_calls_name_it() {
        let arg = |remote: bool| zgx_script::Value::from_json(&format!(r#"{{"device":"box","remote":{remote}}}"#)).unwrap();
        let target = |arg: &zgx_script::Value| {
            let mut params = serde_json::json!({});
            if arg.field("remote").is_some_and(zgx_script::Value::truthy)
                && let Some(device) = super::field(arg, "device")
            {
                params["targetDeviceId"] = serde_json::Value::from(device);
            }
            params
        };
        assert_eq!(target(&arg(true))["targetDeviceId"], "box");
        assert!(target(&arg(false)).get("targetDeviceId").is_none());
    }
}
