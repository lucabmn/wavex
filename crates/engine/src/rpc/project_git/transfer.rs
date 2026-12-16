//! A person can copy one reviewed branch without setting up Git hosting on
//! the destination. The desktop relays bounded blocks, never file paths to
//! read, working tree contents, local configuration or credentials.
use super::{Action, Request, RpcError, fail, git};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use tempfile::TempDir;
use wavex_rpc::Caller;

const CHUNK: usize = 1024 * 1024;
const MAX: u64 = 512 * 1024 * 1024;
struct Transfer {
    caller: Caller,
    device: String,
    file: std::fs::File,
    _tmp: TempDir,
    read: bool,
    offset: u64,
    size: u64,
}
static ACTIVE: LazyLock<Mutex<HashMap<String, Transfer>>> = LazyLock::new(Default::default);
fn io<T>(r: std::io::Result<T>) -> Result<T, RpcError> {
    r.map_err(|_| {
        fail("Could not stage the project. Check free disk space and folder permissions.")
    })
}
fn invalid() -> RpcError {
    fail("Transfer expired or interrupted. Start the copy again.")
}
fn register(
    device: &str,
    tmp: TempDir,
    file: std::fs::File,
    read: bool,
    size: u64,
) -> Result<String, RpcError> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut all = ACTIVE.lock().map_err(|_| invalid())?;
    if all.len() >= 8 || size == 0 || size > MAX {
        return Err(fail(
            "Too many active copies or branch history exceeds 512 MiB. Use Clone instead.",
        ));
    }
    all.insert(
        id.clone(),
        Transfer {
            caller: wavex_rpc::caller(),
            device: device.into(),
            _tmp: tmp,
            file,
            read,
            offset: 0,
            size,
        },
    );
    let key = id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(900)).await;
        if let Ok(mut all) = ACTIVE.lock() {
            all.remove(&key);
        }
    });
    Ok(id)
}
fn take(req: &Request) -> Result<Transfer, RpcError> {
    let id = req.flow.as_ref().ok_or_else(invalid)?;
    let mut all = ACTIVE.lock().map_err(|_| invalid())?;
    let x = all.get(id).ok_or_else(invalid)?;
    if x.device != req.target_device_id || x.caller != wavex_rpc::caller() {
        return Err(invalid());
    }
    all.remove(id).ok_or_else(invalid)
}
pub(super) fn block(req: &Request) -> Result<Value, RpcError> {
    if req.action == Action::Receive {
        let tmp = io(tempfile::tempdir())?;
        let file = io(std::fs::File::create(tmp.path().join("branch.bundle")))?;
        return Ok(
            json!({"flow":register(&req.target_device_id,tmp,file,false,req.size.ok_or_else(invalid)?)?}),
        );
    }
    let mut state = take(req)?;
    if req.action == Action::CancelCopy {
        return Ok(json!({}));
    }
    if Some(state.offset) != req.offset || state.offset >= state.size {
        return Err(invalid());
    }
    let length = (state.size - state.offset).min(CHUNK as u64) as usize;
    let mut result = json!({"offset":state.offset+length as u64});
    if state.read && req.action == Action::ReadBlock {
        let mut bytes = vec![0; length];
        io(state.file.read_exact(&mut bytes))?;
        result["data"] = json!(STANDARD.encode(bytes));
    } else if !state.read && req.action == Action::WriteBlock {
        let data = req
            .data
            .as_ref()
            .filter(|s| s.len() <= CHUNK * 2)
            .ok_or_else(invalid)?;
        let bytes = STANDARD.decode(data).map_err(|_| invalid())?;
        if bytes.len() != length {
            return Err(invalid());
        }
        io(state.file.write_all(&bytes))?;
    } else {
        return Err(invalid());
    }
    state.offset += length as u64;
    if !state.read || state.offset < state.size {
        ACTIVE
            .lock()
            .map_err(|_| invalid())?
            .insert(req.flow.clone().ok_or_else(invalid)?, state);
    }
    Ok(result)
}
fn branch(req: &Request) -> Result<&str, RpcError> {
    req.branch
        .as_deref()
        .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.starts_with('(') && *s != "HEAD")
        .ok_or_else(|| fail("Choose a local branch with at least one commit."))
}
pub(super) async fn export(
    path: &Path,
    req: &Request,
    status: &super::Status,
) -> Result<Value, RpcError> {
    let branch = branch(req)?;
    if status.branch != branch
        || req.head.as_ref() != Some(&status.head)
        || status.origin != req.origin
        || status.head == "(initial)"
    {
        return Err(fail(
            "Branch changed. Refresh the source and review it again.",
        ));
    }
    if git(path, &["rev-parse", "--is-shallow-repository"]).await? != "false" {
        return Err(fail("This is a shallow checkout. Use Clone instead."));
    }
    let tmp = io(tempfile::tempdir())?;
    let bundle = tmp.path().join("branch.bundle");
    let file = bundle.to_str().ok_or_else(invalid)?;
    git(
        path,
        &["bundle", "create", file, &format!("refs/heads/{branch}")],
    )
    .await?;
    if git(path, &["bundle", "list-heads", file]).await?
        != format!("{} refs/heads/{branch}", status.head)
    {
        return Err(fail("The branch moved while copying. Refresh and retry."));
    }
    let handle = io(std::fs::File::open(&bundle))?;
    let size = io(handle.metadata())?.len();
    Ok(json!({"size":size,"flow":register(&req.target_device_id,tmp,handle,true,size)?}))
}
pub(super) async fn import(parent: &Path, req: &Request) -> Result<PathBuf, RpcError> {
    let state = take(req)?;
    if state.read || state.offset != state.size {
        return Err(invalid());
    }
    drop(state.file);
    let branch = branch(req)?;
    let name = req.name.as_deref().ok_or_else(invalid)?;
    if !valid_name(name) {
        return Err(fail("Choose a simple folder name without a path."));
    }
    let dest = parent.join(name);
    if dest.symlink_metadata().is_ok() {
        return Err(fail(
            "That folder already exists. Use Attach existing or change the folder name.",
        ));
    }
    let bundle = state._tmp.path().join("branch.bundle");
    let file = bundle.to_str().ok_or_else(invalid)?;
    if git(parent, &["bundle", "list-heads", file]).await?
        != format!(
            "{} refs/heads/{branch}",
            req.head.as_deref().ok_or_else(invalid)?
        )
    {
        return Err(fail(
            "The received branch did not match the reviewed commit.",
        ));
    }
    // Stage under the requested parent. Reserve the final name exclusively,
    // including against empty directories and symlinks created mid-transfer.
    let staging = io(tempfile::tempdir_in(parent))?;
    git(
        staging.path(),
        &[
            "clone",
            "--no-recurse-submodules",
            "--no-checkout",
            "--branch",
            branch,
            "--",
            file,
            ".",
        ],
    )
    .await?;
    if Some(git(staging.path(), &["rev-parse", "HEAD"]).await?) != req.head {
        return Err(invalid());
    }
    if let Some(url) = &req.origin {
        super::clone_name(url).ok_or_else(invalid)?;
        git(staging.path(), &["remote", "set-url", "origin", url]).await?;
    } else {
        git(staging.path(), &["remote", "remove", "origin"]).await?;
    }
    git(staging.path(), &["reset", "--hard", "HEAD"]).await?;
    io(std::fs::create_dir(&dest))?;
    for entry in io(std::fs::read_dir(staging.path()))? {
        let entry = io(entry)?;
        io(std::fs::rename(entry.path(), dest.join(entry.file_name())))?;
    }
    Ok(dest)
}
pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 180
        && !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.trim() == name
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
}
