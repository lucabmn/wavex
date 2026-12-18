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
pub(crate) async fn bundle(path: &Path, branch: &str, head: &str, bundle: &Path) -> Result<(), RpcError> {
    bundle_with_defaults(path, branch, head, bundle, &Default::default()).await
}

pub(crate) async fn bundle_with_defaults(
    path: &Path,
    branch: &str,
    head: &str,
    bundle: &Path,
    defaults: &std::collections::BTreeMap<String, String>,
) -> Result<(), RpcError> {
    let file = bundle.to_str().ok_or_else(invalid)?;
    let reference = format!("refs/heads/{branch}");
    let mut args = vec!["bundle", "create", file, &reference];
    args.extend(defaults.keys().map(String::as_str));
    git(path, &args).await?;
    let actual = git(path, &["bundle", "list-heads", file]).await?;
    let mut expected = vec![format!("{head} {reference}")];
    expected.extend(defaults.iter().map(|(r,h)| format!("{h} {r}")));
    if actual.lines().count() != expected.len() || !expected.iter().all(|line| actual.lines().any(|a| a == line)) {
        return Err(fail("The branch moved while copying. Refresh and retry."));
    }
    Ok(())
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
    self::bundle(path, branch, &status.head, &bundle).await?;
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

impl super::EngineRpc {
    pub(crate) async fn copy_box_branch(&self, chat_id: &str) -> Result<wavex_rpc::RpcReply, RpcError> {
        if !wavex_rpc::caller().is_person() {
            return Err(fail("Only a person can copy a Box branch."));
        }
        let record = self.sandboxes.as_ref().and_then(|keeper| keeper.list().into_iter()
            .find(|r| r.chat_id.as_deref() == Some(chat_id)))
            .ok_or_else(|| fail("This computer does not own the Box."))?;
        let device = &record.device_id;
        let space = self.workspace.space(record.space_id.as_deref().ok_or_else(invalid)?).ok().flatten()
            .filter(|s| s.device_id == self.workspace.device_id())
            .ok_or_else(|| fail("The original project is unavailable on this computer."))?;
        let call = |params| async move {
            match self.forward(device, wavex_rpc::methods::PROJECT_GIT, params).await? {
                wavex_rpc::RpcReply::Value(v) => Ok(v),
                _ => Err(invalid()),
            }
        };
        let reply = call(json!({"action":"boxExport","targetDeviceId":device,"space":chat_id})).await?;
        let flow = reply["flow"].as_str().ok_or_else(invalid)?;
        let size = reply["size"].as_u64().filter(|n| (1..=MAX).contains(n)).ok_or_else(invalid)?;
        let tmp = io(tempfile::tempdir())?;
        let bundle = tmp.path().join("branch.bundle");
        let mut file = io(std::fs::File::create(&bundle))?;
        let mut offset = 0;
        while offset < size {
            let block = call(json!({"action":"readBlock","targetDeviceId":device,"flow":flow,"offset":offset})).await?;
            let data = block["data"].as_str().filter(|s| s.len() <= 2*CHUNK).ok_or_else(invalid)?;
            let bytes = STANDARD.decode(data).map_err(|_| invalid())?;
            if bytes.len() as u64 != (size-offset).min(CHUNK as u64) { return Err(invalid()); }
            io(file.write_all(&bytes))?;
            offset += bytes.len() as u64;
        }
        drop(file);
        let result = install_branch(Path::new(&space.path), &bundle,
            reply["branch"].as_str().ok_or_else(invalid)?, reply["head"].as_str().ok_or_else(invalid)?).await?;
        Ok(wavex_rpc::RpcReply::Value(result))
    }
}

pub(crate) async fn install_branch(path: &Path, bundle: &Path, branch: &str, head: &str) -> Result<Value, RpcError> {
    let file = bundle.to_str().ok_or_else(invalid)?;
    let source = format!("refs/heads/{branch}");
    if !matches!(head.len(), 40 | 64) || !head.bytes().all(|b| b.is_ascii_hexdigit())
        || branch.len() > 1024 || branch.contains([':', '*', '\n', '\r'])
        || git(path, &["check-ref-format", &source]).await.is_err()
        || git(path, &["bundle", "list-heads", file]).await? != format!("{head} {source}") {
        return Err(fail("The Box branch could not be verified."));
    }
    git(path, &["-c", "fetch.fsckObjects=true", "fetch", "--no-write-fetch-head", "--no-tags",
        "--no-recurse-submodules", "--no-auto-maintenance", "--refmap=", "--", file, &source]).await?;
    git(path, &["merge-base", "HEAD", head]).await
        .map_err(|_| fail("The Box and project have no common history."))?;
    let commits = git(path, &["rev-list", "--count", head, "--not", "--all"]).await?
        .parse::<u64>().map_err(|_| invalid())?;
    let name = format!("wavex/box-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    git(path, &["update-ref", "--no-deref", &format!("refs/heads/{name}"), head, ""]).await?;
    Ok(json!({"branch":name,"commits":commits}))
}
