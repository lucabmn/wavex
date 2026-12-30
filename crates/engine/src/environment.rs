//! Device-local configuration and restartable worktree preparation.
//! Only the public step list is streamed. Commands and paths never enter the chat doc.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use wavex_proto::{ProjectActionRun, TerminalEvent};

use crate::{DocHost, EngineError, ProjectActionsStore, Terminals, WorkspaceHost};
use crate::project_actions::ProjectActionSetupHandoff;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Environment {
    copy: Vec<String>,
    startup: Vec<Command>,
    wait_for_ready: bool,
    timeout_seconds: u64,
}

impl Default for Environment {
    fn default() -> Self {
        Self { copy: vec![], startup: vec![], wait_for_ready: true, timeout_seconds: 300 }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Command {
    id: String,
    title: String,
    command: String,
    ready: Ready,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Ready {
    Exit,
    Port { port: u16 },
    Output { text: String },
    None,
}

impl Environment {
    fn validate(&self) -> Result<(), String> {
        if self.copy.len() > 100 || self.startup.len() > 30 || !(1..=86400).contains(&self.timeout_seconds) {
            return Err("Invalid preparation size or timeout".into());
        }
        for file in &self.copy { relative(file)?; }
        let mut ids = std::collections::HashSet::new();
        for c in &self.startup {
            if c.id.is_empty() || c.id.len() > 96 || !ids.insert(&c.id) || matches!(c.id.as_str(), "copy" | "setup")
                || c.title.trim().is_empty() || c.title.len() > 300 || c.command.trim().is_empty()
                || c.command.len() > 16384 || c.command.contains('\0')
                || matches!(&c.ready, Ready::Port { port: 0 })
                || matches!(&c.ready, Ready::Output { text } if text.is_empty() || text.len() > 4096)
            {
                return Err("Invalid startup command or readiness check".into());
            }
        }
        Ok(())
    }
}

fn relative(file: &str) -> Result<(), String> {
    if file.len() > 2048 || file.contains(['\\', ':', '\0']) || file.split('/').any(|part| {
        part.is_empty() || part.ends_with(['.', ' ']) || part.eq_ignore_ascii_case(".git")
            || part.chars().any(char::is_control)
    }) {
        return Err("Expected a relative path inside the project".into());
    }
    Ok(())
}

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

// Reject links even in intermediate directories and in the destination
// checkout. A branch can contain an attacker-controlled symlink.
fn checked(root: &Path, file: &str, destination: bool) -> Result<PathBuf, String> {
    relative(file)?;
    let mut path = root.to_path_buf();
    let mut parts = file.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let last = parts.peek().is_none();
        match fs::symlink_metadata(&path) {
            Ok(m) if !link(&m) && if last { m.is_file() } else { m.is_dir() } => {}
            Err(e) if destination && e.kind() == std::io::ErrorKind::NotFound => {
                if !last { fs::create_dir(&path).map_err(|_| "Cannot create destination directory")?; }
            }
            _ => return Err("Missing file or unsafe path".into()),
        }
    }
    Ok(path)
}

fn git(root: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command.current_dir(root).env("GIT_OPTIONAL_LOCKS", "0");
    command
}

// Keep the exclusion outside the checkout, including after chat archival.
fn exclusions(root: &Path) -> PathBuf {
    let dot = root.join(".git");
    let dir = if dot.is_file() {
        let line = fs::read_to_string(&dot).unwrap_or_default();
        root.join(line.trim().strip_prefix("gitdir: ").unwrap_or(".git"))
    } else { dot };
    dir.join("wavex-private-files")
}

pub(crate) fn private_files(root: &Path) -> std::io::Result<Vec<String>> {
    match fs::read(exclusions(root)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

fn protect(root: &Path, file: &str) -> std::io::Result<()> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut files = private_files(root)?;
    if !files.iter().any(|f| f == file) {
        files.push(file.into());
        crate::runner::write_private_atomic(&exclusions(root), &serde_json::to_vec(&files)?)
            .map_err(std::io::Error::other)?;
    }
    Ok(())
}

pub(crate) fn excluded(files: &[String], file: &str) -> bool {
    file.split('/').any(|p| p.starts_with(".wavex-copy-"))
        || files.iter().any(|f| f.eq_ignore_ascii_case(file))
}

fn copy_until(root: &Path, worktree: &Path, file: &str, deadline: std::time::Instant) -> Result<Option<String>, String> {
    checked(root, file, false)?;
    if !git(root).args(["check-ignore", "-q", "--", file]).output().is_ok_and(|o| o.status.success()) {
        return Err("Only files ignored by Git can be copied".into());
    }
    let path = checked(worktree, file, true)?;
    if !git(worktree).args(["check-ignore", "-q", "--", file]).output().is_ok_and(|o| o.status.success()) {
        return Ok(Some(format!("{file} isn't ignored on this branch, so it wasn't copied.")));
    }
    let result = (|| -> std::io::Result<()> {
        let (mut input, _source_dirs) = crate::uploads::open_beneath(root, Path::new(file), false)?;
        let metadata = input.metadata()?;
        if !metadata.is_file() { return Err(std::io::ErrorKind::InvalidInput.into()) }
        let permissions = metadata.permissions();
        if path.exists() { return Ok(()) }
        protect(worktree, file)?;
        let name = format!(".wavex-copy-{}", uuid::Uuid::new_v4());
        let rel = Path::new(file).with_file_name(name);
        let tmp = worktree.join(&rel);
        #[cfg(windows)]
        let (mut output, _target_dirs) = crate::uploads::open_for_publication(worktree, &rel, true, true)?;
        #[cfg(not(windows))]
        let (mut output, _target_dirs) = crate::uploads::open_beneath(worktree, &rel, true)?;
        let staged = (|| {
            use std::io::{Read, Write};
            let mut buf = [0; 65536];
            loop {
                if std::time::Instant::now() >= deadline { return Err(std::io::ErrorKind::TimedOut.into()) }
                let n = input.read(&mut buf)?;
                if n == 0 { break }
                output.write_all(&buf[..n])?;
            }
            output.set_permissions(permissions)?;
            drop(output);
            // No-clobber publication also handles a file created during the copy.
            #[allow(deprecated)]
            let staged = tempfile::TempPath::from_path(tmp.clone());
            match staged.persist_noclobber(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(e) => Err(e.error),
            }
        })();
        if staged.is_err() { let _ = fs::remove_file(tmp); }
        staged
    })();
    result.map(|_| None).map_err(|error| {
        if error.kind() == std::io::ErrorKind::TimedOut {
            "Preparation timed out".into()
        } else {
            format!("Could not copy the ignored file ({})",error.kind())
        }
    })
}

pub(crate) fn suggest(root: &Path) -> Result<Value, String> {
    let out = git(root).args(["ls-files","-z","--others","--ignored","--exclude-standard","--",
        ":(glob)**/.env*",":(exclude,glob)**/node_modules/**",":(exclude,glob)**/target/**",
        ":(exclude,glob)**/vendor/**",":(exclude,glob)**/.venv/**",":(exclude,glob)**/dist/**",
        ":(exclude,glob)**/build/**"]).output().map_err(|_| "Git unavailable")?;
    if !out.status.success() { return Err("Cannot list ignored paths".into()) }
    let files: Vec<_> = out.stdout.split(|b| *b == 0).filter_map(|raw| {
        let file = std::str::from_utf8(raw).ok()?;
        let path = checked(root, file, false).ok()?;
        Some(json!({"path":file,"bytes":fs::metadata(path).ok()?.len()}))
    }).take(100).collect();
    Ok(json!({"copy":files}))
}

#[derive(Default, Serialize, Deserialize, Clone)]
struct State {
    projects: HashMap<String,Environment>,
    // CreateWorktree can precede chat creation. Don't start services until
    // there's a chat that owns their terminals and can resolve failures.
    #[serde(default)]
    fresh: HashMap<PathBuf,String>,
    chats: HashMap<String,Plan>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Plan {
    space: String,
    root: PathBuf,
    worktree: PathBuf,
    command: String,
    environment: Environment,
    state: String,
    steps: Vec<Value>,
    #[serde(default)]
    restricted: bool,
}

impl Plan {
    fn begin(&mut self, setup: bool) {
        // A resumed turn may immediately depend on files from this device.
        if self.command.starts_with("move:") { self.environment.wait_for_ready = true; }
        self.state = "preparing".into();
        self.steps.clear();
        let mut step = |id: &str, title: &str| self.steps.push(json!({"id":id,"title":title,"state":"waiting"}));
        if !self.environment.copy.is_empty() { step("copy", "Copy ignored files"); }
        if setup { step("setup", "Project setup"); }
        for cmd in &self.environment.startup { step(&cmd.id, &cmd.title); }
        if self.restricted {
            for s in &mut self.steps {
                if s["id"] != "copy" {
                    s["state"] = json!("skipped");
                    s["detail"] = json!("Only a person or an agent with full access can start project commands.");
                }
            }
        }
    }

    fn fail(&mut self, why: &str) {
        self.state = "failed".into();
        if let Some(step) = self.steps.iter_mut().find(|s| matches!(s["state"].as_str(),Some("running"|"waiting"))) {
            step["state"] = json!("failed");
            step["detail"] = json!(why);
        }
    }
}

pub(crate) struct Environments {
    path: PathBuf,
    data: Mutex<State>,
    changed: watch::Sender<u64>,
}

impl Environments {
    pub fn open(root: &Path) -> Result<Arc<Self>, EngineError> {
        let path = root.join("worktree-environments.json");
        let mut data: State = match fs::read(&path) {
            // Preparation is a convenience. A damaged file is set aside, never a reason not to start.
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(data) => data,
                Err(error) => {
                    let aside = path.with_extension(format!("unreadable-{}.json", uuid::Uuid::new_v4()));
                    fs::rename(&path, aside)?;
                    tracing::warn!(%error, "worktree preparation settings are unreadable, starting without them");
                    State::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e.into()),
        };
        for plan in data.chats.values_mut() {
            if plan.state == "preparing" { plan.fail("Preparation interrupted by restart. Retry or start anyway."); }
        }
        Ok(Arc::new(Self { path, data: Mutex::new(data), changed: watch::channel(0).0 }))
    }

    fn read(&self) -> std::sync::MutexGuard<'_,State> {
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn edit<T>(&self, f: impl FnOnce(&mut State) -> Result<T,String>) -> Result<T,String> {
        let mut data = self.read();
        let mut next = data.clone();
        let result = f(&mut next)?;
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        crate::runner::write_private_atomic(&self.path, &bytes).map_err(|_| "Cannot save preparation")?;
        *data = next;
        self.changed.send_modify(|n| *n += 1);
        Ok(result)
    }

    pub fn get(&self, space: &str) -> Environment {
        self.read().projects.get(space).cloned().unwrap_or_default()
    }

    pub fn set(&self, space: &str, env: Environment) -> Result<(),String> {
        env.validate()?;
        self.edit(|s| { s.projects.insert(space.into(), env); Ok(()) })
    }

    pub fn has_fresh(&self) -> bool {
        !self.read().fresh.is_empty()
    }

    pub fn remember(&self, space: &str, path: &str) -> Result<bool, String> {
        let env = self.get(space);
        if env.copy.is_empty() && env.startup.is_empty() { return Ok(false) }
        let path = fs::canonicalize(path).map_err(|_| "Worktree is unavailable")?;
        self.edit(|s| { s.fresh.insert(path, space.into()); Ok(true) })
    }

    pub fn finished(&self, chat: &str) -> Result<bool, String> {
        let state = self.read();
        let Some(plan) = state.chats.get(chat) else { return Ok(true) };
        match plan.state.as_str() {
            "preparing" => Ok(false),
            "failed" => Err(plan.steps.iter().find(|s| s["state"] == "failed").and_then(|s| s["detail"].as_str())
                .unwrap_or("Worktree preparation failed.").to_owned()),
            _ => Ok(true),
        }
    }

    pub fn blocked(&self, chat: &str) -> bool {
        self.read().chats.get(chat).is_some_and(|p| p.environment.wait_for_ready
            && matches!(p.state.as_str(), "preparing" | "failed"))
    }

    pub fn watch(&self) -> watch::Receiver<u64> { self.changed.subscribe() }

    pub fn view(&self, chat: &str) -> Value {
        self.read().chats.get(chat).map_or(Value::Null, |p| json!({"state":p.state,"steps":p.steps}))
    }

    fn update(&self, chat: &str, f: impl FnOnce(&mut Plan)) -> Result<(),String> {
        self.edit(|s| {
            f(s.chats.get_mut(chat).ok_or("Chat is gone")?);
            Ok(())
        })
    }
}

// Execution is owned by the host of the checkout, including for a remote send.
#[derive(Clone)]
pub(crate) struct Preparation {
    pub envs: Arc<Environments>,
    pub actions: ProjectActionsStore,
    pub terminals: Terminals,
    pub docs: DocHost,
}

impl Preparation {
    pub(crate) fn moved(&self, chat: &str, id: &str, repo: Option<&str>, work: &Path) -> Result<(), EngineError> {
        let Some(repo) = repo else { return Ok(()) };
        if self.envs.read().projects.is_empty() { return Ok(()) }
        let command = format!("move:{id}");
        if self.envs.read().chats.get(chat).is_some_and(|p| p.command == command) { return Ok(()) }
        let Some(workspace) = self.docs.workspace() else { return Ok(()) };
        let Ok(root) = fs::canonicalize(repo) else { return Ok(()) };
        // The source space id names a project on the other computer.
        for space in workspace.read_spaces()? {
            if space.device_id == self.docs.device_id()
                && fs::canonicalize(&space.path).ok().as_ref() == Some(&root)
                && self.plan(chat, &command, &space.id, repo, &work.to_string_lossy(), false)?
            {
                self.start(chat);
                break;
            }
        }
        Ok(())
    }

    pub fn attach(&self, chat: &str, command: &str, cwd: &str, restricted: bool) -> Result<bool,EngineError> {
        if self.envs.read().fresh.is_empty() { return Ok(false) }
        let Ok(path) = fs::canonicalize(cwd) else { return Ok(false) };
        let Some(space) = self.envs.read().fresh.get(&path).cloned() else { return Ok(false) };
        let Some(repo) = crate::workspace_host::linked_worktree_root(&path) else { return Ok(false) };
        self.make_plan(chat, command, &space, &repo, cwd, true, restricted)
    }

    pub fn plan(&self, chat: &str, command: &str, space: &str, repo: &str, path: &str, restricted: bool) -> Result<bool,EngineError> {
        self.make_plan(chat, command, space, repo, path, false, restricted)
    }

    fn make_plan(&self, chat: &str, command: &str, space: &str, repo: &str, path: &str, attached: bool, restricted: bool)
        -> Result<bool,EngineError>
    {
        let environment = self.envs.get(space);
        if !restricted && environment.copy.is_empty() && environment.startup.is_empty() { return Ok(false) }
        let root = self.project(space).map_err(EngineError::Other)?;
        if fs::canonicalize(&root)? != fs::canonicalize(repo)? {
            return Err(EngineError::Other("Wrong worktree project".into()));
        }
        let mut plan = Plan {
            space: space.into(), root, worktree: fs::canonicalize(path)?, command: command.into(),
            restricted, environment, state: String::new(), steps: vec![],
        };
        plan.begin(self.actions.setup_action(space, &plan.root)?.is_some());
        self.envs.edit(|s| {
            if attached && s.fresh.remove(&plan.worktree).is_none() { return Ok(false) }
            s.chats.insert(chat.into(),plan);
            Ok(true)
        }).map_err(EngineError::Other)
    }

    fn project(&self, space: &str) -> Result<PathBuf,String> {
        let workspace = self.docs.workspace().ok_or("Workspace unavailable")?;
        let project = workspace.space(space).ok().flatten().ok_or("Project unavailable")?;
        if workspace.team_device().is_some() || project.device_id != self.docs.device_id()
            || wavex_proto::is_sandbox_device(self.docs.device_id()) {
            return Err("Preparation belongs on the personal project device".into());
        }
        Ok(project.path.into())
    }

    fn close(&self, plan: &Plan) {
        for step in &plan.steps {
            if let Some(id) = step["terminalId"].as_str() { let _ = self.terminals.close(id); }
        }
    }

    pub fn resolve(&self, chat: &str, action: &str) -> Result<(),String> {
        let plan = self.envs.read().chats.get(chat).cloned().ok_or("No preparation")?;
        let retry = match action {
            "retry" => true,
            "startAnyway" => false,
            _ => return Err("Unknown preparation action".into()),
        };
        let setup = retry && self.actions.setup_action(&plan.space, &self.project(&plan.space)?)
            .map_err(|e| e.to_string())?.is_some();
        let environment = self.envs.get(&plan.space);
        self.envs.edit(|s| {
            let p = s.chats.get_mut(chat).ok_or("No preparation")?;
            if p.state != "failed" { return Err("Preparation has not failed".into()) }
            if retry {
                p.environment = environment;
                p.begin(setup);
            } else {
                p.state = "skipped".into();
            }
            Ok(())
        })?;
        if retry {
            self.close(&plan);
            self.start(chat);
        }
        if !self.envs.blocked(chat) { self.release(chat); }
        Ok(())
    }

    fn release(&self, chat: &str) {
        let docs = self.docs.clone();
        let Ok(handle) = docs.open(chat) else { return };
        self.docs.spawn_worker(async move {
            docs.drain_commands(&handle).await;
            docs.drain_queue(&handle).await;
        });
    }

    pub fn start(&self, chat: &str) {
        let chat = chat.to_owned();
        let worker = self.clone();
        self.docs.spawn_worker(async move {
            let Some(plan) = worker.envs.read().chats.get(&chat).cloned() else { return };
            let timeout = Duration::from_secs(plan.environment.timeout_seconds);
            let result = worker.run(&chat,&plan,std::time::Instant::now()+timeout).await;
            if let Err(why) = result {
                let current = worker.envs.read().chats.get(&chat).cloned();
                if let Some(current) = current {
                    let cleanup = worker.clone();
                    let _ = tokio::task::spawn_blocking(move || cleanup.close(&current)).await;
                }
                let _ = worker.envs.update(&chat, |p| p.fail(&why));
                worker.handoff(&chat,&plan,None,Some(&why));
            } else if worker.envs.update(&chat, |p| p.state = "ready".into()).is_ok() {
                if plan.restricted || !plan.steps.iter().any(|s| s["id"] == "setup") {
                    worker.handoff(&chat,&plan,None,None);
                }
                if plan.environment.wait_for_ready { worker.release(&chat); }
            }
        });
    }

    fn handoff(&self, chat: &str, plan: &Plan, setup_action: Option<ProjectActionRun>, error: Option<&str>) {
        self.actions.complete_setup_handoff(&plan.command, chat, ProjectActionSetupHandoff {
            setup_action, setup_error: error.map(String::from),
        });
    }

    async fn sibling_server(&self, chat: &str, command: &str, port: u16) -> bool {
        let Some(sessions) = self.docs.sessions() else { return false };
        let Some(goals) = sessions.goals() else { return false };
        let others = goals.other_candidates(chat);
        let ids: Vec<_> = {
            let state = self.envs.read();
            others.iter().filter_map(|other| {
                let plan = state.chats.get(other)?;
                plan.environment.startup.iter().find(|c| c.id == command
                    && matches!(c.ready, Ready::Port { port: p } if p == port))?;
                let step = plan.steps.iter().find(|s| s["id"] == command && s["state"] == "ready")?;
                Some(step["terminalId"].as_str()?.to_owned())
            }).collect()
        };
        if ids.is_empty() { return false }
        // A ready step can outlive its server. Check the current listener, too.
        let terminals = self.terminals.clone();
        tokio::task::spawn_blocking(move || owns_port(&terminals,&ids,port)).await.unwrap_or(false)
    }

    async fn run(&self, chat: &str, plan: &Plan, deadline: std::time::Instant) -> Result<(), String> {
        let root = self.project(&plan.space).map_err(|_| "Project unavailable")?;
        if plan.root != root || fs::canonicalize(&plan.worktree).ok().as_ref() != Some(&plan.worktree) {
            return Err("Project or checkout has moved".into());
        }
        for (i,step) in plan.steps.iter().enumerate() {
            if step["state"] == "skipped" { continue }
            if std::time::Instant::now() >= deadline { return Err("Preparation timed out".into()) }
            self.envs.update(chat, |p| p.steps[i]["state"] = json!("running")).map_err(|_| "Cannot save progress")?;
            let id = step["id"].as_str().ok_or("Invalid step")?;
            if id == "copy" {
                let files = plan.environment.copy.clone();
                let (src,dst) = (root.clone(),plan.worktree.clone());
                let skipped = tokio::task::spawn_blocking(move || files.iter()
                    .map(|f| copy_until(&src,&dst,f,deadline)).collect::<Result<Vec<_>,_>>())
                    .await.map_err(|_| "Copy interrupted")??;
                let reasons = skipped.into_iter().flatten().collect::<Vec<_>>();
                if !reasons.is_empty() {
                    self.envs.update(chat, |p| {
                        p.steps[i]["state"] = json!("skipped");
                        p.steps[i]["detail"] = json!(reasons.join(" "));
                    })?;
                    continue;
                }
            } else {
                let setup = if id == "setup" {
                    Some(self.actions.setup_action(&plan.space, &root).ok().flatten().ok_or("Setup unavailable")?)
                } else { None };
                let (command,ready) = match &setup {
                    Some(a) => (&a.command, &Ready::Exit),
                    None => {
                        let c = plan.environment.startup.iter().find(|c| c.id == id).ok_or("Unknown command")?;
                        (&c.command, &c.ready)
                    }
                };
                // An existing listener would otherwise pass this command's readiness check.
                if let Ready::Port { port } = ready
                    && tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,*port)).await.is_ok()
                {
                    if self.sibling_server(chat,id,*port).await {
                        self.envs.update(chat, |p| {
                            p.steps[i]["state"] = json!("skipped");
                            p.steps[i]["detail"] = json!(format!("Another candidate in this comparison is already serving port {port}."));
                        })?;
                        continue;
                    }
                    return Err(format!("Port {port} is already in use. Stop the other service or change the startup port."));
                }
                let mut env = HashMap::from([
                    ("WAVEX_PROJECT_ROOT".into(), root.to_string_lossy().to_string()),
                    ("WAVEX_WORKTREE_PATH".into(), plan.worktree.to_string_lossy().to_string()),
                ]);
                let script = script(command, &mut env);
                let terminal = self.terminals.open_with_command(&plan.worktree.to_string_lossy(),120,32,&env,&script)
                    .map_err(|_| "Could not open terminal")?;
                let tid = terminal.id.clone();
                if self.terminals.associate_chat(&tid,chat).is_err()
                    || self.envs.update(chat, |p| p.steps[i]["terminalId"] = json!(tid)).is_err()
                {
                    let _ = self.terminals.close(&tid);
                    return Err("Cannot attach terminal to chat".into());
                }
                if let Some(a) = setup {
                    self.handoff(chat,plan,Some(ProjectActionRun { action_id:a.id, action_name:a.name, terminal }),None);
                }
                tokio::time::timeout_at(deadline.into(),wait(&self.terminals,&tid,ready))
                    .await.map_err(|_| "Preparation timed out")??;
            }
            self.envs.update(chat, |p| p.steps[i]["state"] = json!("ready")).map_err(|_| "Cannot save progress")?;
        }
        Ok(())
    }

    pub fn follow(&self, ws: &WorkspaceHost) {
        let mut chats = ws.watch_chats();
        let mut changes = self.envs.watch();
        let worker = self.clone();
        self.docs.spawn_worker(async move {
            let mut seen = std::collections::HashSet::new();
            loop {
                let gone: Vec<_> = {
                    let chats = chats.borrow_and_update();
                    let state = worker.envs.read();
                    state.chats.iter().filter_map(|(id,p)| {
                        let stop = match chats.iter().find(|c| &c.id == id) {
                            Some(c) => { seen.insert(id.clone()); c.archived || c.device_id != worker.docs.device_id() }
                            None => seen.contains(id),
                        };
                        stop.then(|| (id.clone(),p.clone()))
                    }).collect()
                };
                for (id,p) in gone {
                    seen.remove(&id);
                    worker.close(&p);
                    let _ = worker.envs.edit(|state| { state.chats.remove(&id); Ok(()) });
                }
                tokio::select! {
                    result = chats.changed() => if result.is_err() { break },
                    result = changes.changed() => if result.is_err() { break },
                }
            }
        });
    }
}

#[cfg(not(windows))]
fn owns_port(terminals: &Terminals, ids: &[String], port: u16) -> bool {
    use wavex_preview::discovery::{Origins,listeners};
    let Some(listeners) = listeners(&mut Origins::default()) else { return false };
    listeners.iter().any(|l| l.address.port() == port
        && (l.address.ip().is_unspecified() || l.address.ip().is_loopback())
        && ids.iter().any(|id| l.origin.as_ref() == Some(&wavex_proto::terminal_origin(id))
            && terminals.status(id).is_ok_and(|s| !s.exited)))
}

#[cfg(windows)]
fn owns_port(terminals: &Terminals, ids: &[String], port: u16) -> bool {
    use std::os::windows::process::CommandExt;
    use sysinfo::{Pid,ProcessRefreshKind,RefreshKind,System};
    let Some(root) = std::env::var_os("SystemRoot") else { return false };
    let Ok(output) = std::process::Command::new(Path::new(&root).join("System32/netstat.exe"))
        .args(["-ano"]).creation_flags(0x08000000).output() else { return false };
    let system = System::new_with_specifics(RefreshKind::new().with_processes(ProcessRefreshKind::new()));
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        // The state column is localized. A listening TCP socket has no remote endpoint.
        let ["TCP",local,"0.0.0.0:0" | "[::]:0",_,pid] = fields.as_slice() else { continue };
        let Ok(addr) = local.parse::<std::net::SocketAddr>() else { continue };
        if addr.port() != port || !(addr.ip().is_unspecified() || addr.ip() == std::net::Ipv4Addr::LOCALHOST) { continue }
        let Ok(mut pid) = pid.parse::<u32>() else { continue };
        for _ in 0..64 {
            if ids.iter().any(|id| terminals.running_shell(id) == Some(pid)) { return true }
            let Some(parent) = system.process(Pid::from_u32(pid)).and_then(|p| p.parent()) else { break };
            pid = parent.as_u32();
        }
    }
    false
}

// Interactive terminals normally stay open after the command. Here the
// command's exit code is the readiness signal. Avoid matching its own echo.
fn script(command: &str, env: &mut HashMap<String,String>) -> String {
    let shell = crate::terminals::selected_shell();
    if crate::terminals::is_powershell(&shell) {
        env.insert("WAVEX_PREPARE".into(),command.into());
        "$ErrorActionPreference='Stop'; try { Invoke-Expression $env:WAVEX_PREPARE; if (!$?) {exit 1}; exit 0 } catch {exit 1}".into()
    } else if cfg!(windows) {
        env.insert("WAVEX_PREPARE".into(),command.into());
        "%WAVEX_PREPARE% && exit 0 || exit 1".into()
    } else if shell.ends_with("fish") {
        format!("{command}\nexit $status")
    } else {
        format!("{command}\nexit $?")
    }
}

async fn wait(terminals: &Terminals, id: &str, ready: &Ready) -> Result<(), &'static str> {
    if matches!(ready, Ready::None) { return Ok(()) }
    let rx = terminals.subscribe(id,None).map_err(|_| "Terminal unavailable")?;
    wait_for_ready(rx,ready).await
}

async fn wait_for_ready(
    mut rx: tokio::sync::mpsc::UnboundedReceiver<TerminalEvent>,
    ready: &Ready,
) -> Result<(), &'static str> {
    let mut tail = Vec::new();
    let mut interval = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            _ = interval.tick(), if matches!(ready, Ready::Port { .. }) => {
                if let Ready::Port { port } = ready
                    && tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,*port)).await.is_ok() {
                    return Ok(())
                }
            }
            event = rx.recv() => match event {
                Some(TerminalEvent::Data { data, .. }) => if let Ready::Output { text } = ready {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                        tail.extend(bytes);
                        if tail.windows(text.len()).any(|w| w == text.as_bytes()) { return Ok(()) }
                        tail.drain(..tail.len().saturating_sub(text.len()));
                    }
                },
                Some(TerminalEvent::Exit { exit_code:0, .. }) if matches!(ready,Ready::Exit) => return Ok(()),
                _ => return Err("Command failed or exited before it was ready"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_can_span_chunks_and_exit_must_succeed() {
        let (tx,rx) = tokio::sync::mpsc::unbounded_channel();
        for (i,s) in ["server rea","dy"].iter().enumerate() {
            tx.send(TerminalEvent::Data {
                seq:i as u64, data:base64::engine::general_purpose::STANDARD.encode(s),
            }).unwrap();
        }
        drop(tx);
        wait_for_ready(rx,&Ready::Output { text:"ready".into() }).await.unwrap();
        for code in [0,1] {
            let (tx,rx) = tokio::sync::mpsc::unbounded_channel();
            tx.send(TerminalEvent::Exit { seq:1, exit_code:code, signal:None }).unwrap();
            assert_eq!(wait_for_ready(rx,&Ready::Exit).await.is_ok(), code == 0);
        }
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,0)).await.unwrap();
        let (_tx,rx) = tokio::sync::mpsc::unbounded_channel();
        let port = listener.local_addr().unwrap().port();
        tokio::time::timeout(Duration::from_secs(2),wait_for_ready(rx,&Ready::Port { port })).await.unwrap().unwrap();
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_the_engine_starts() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("worktree-environments.json");
        fs::write(&file, "{\"projects\":").unwrap();
        let envs = Environments::open(temp.path()).unwrap();
        assert!(!envs.blocked("chat") && !envs.has_fresh());
        assert!(!file.exists());
        let aside: Vec<_> = fs::read_dir(temp.path()).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read_to_string(&aside[0]).unwrap(), "{\"projects\":");
        envs.set("project", Environment::default()).unwrap();
        assert!(Environments::open(temp.path()).is_ok() && file.exists());
    }

    #[cfg(windows)]
    #[test]
    fn cannot_save_over_a_file_that_could_not_be_set_aside() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("worktree-environments.json");
        fs::write(&path,"{").unwrap();
        let _reader = fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        assert!(Environments::open(temp.path()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(),"{");
    }

    fn copy(src:&Path, dst:&Path, file:&str) -> Result<Option<String>, String> {
        copy_until(src,dst,file,std::time::Instant::now()+Duration::from_secs(30))
    }

    #[test]
    fn ignored_files_only_no_overwrite_no_escape_or_link() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("source");
        let dst = temp.path().join("worktree");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        assert!(git(&src).arg("init").output().unwrap().status.success());
        fs::write(src.join(".gitignore"),".env*\nnode_modules/\n").unwrap();
        fs::write(src.join(".env"),"private").unwrap();
        fs::create_dir(src.join("node_modules")).unwrap();
        fs::write(src.join("node_modules/.env"),"private").unwrap();
        fs::write(src.join("public"),"public").unwrap();
        assert_eq!(suggest(&src).unwrap(), json!({"copy":[{"path":".env","bytes":7}]}));
        for file in ["../.env","/root","C:/secret",".git/config","x/../../file","public","a\\..\\b",".env:foo"] {
            assert!(copy(&src,&dst,file).is_err());
        }
        assert!(git(&dst).arg("init").output().unwrap().status.success());
        assert!(copy(&src,&dst,".env").unwrap().is_some());
        assert!(!dst.join(".env").exists());
        fs::write(dst.join(".gitignore"),".env*\n").unwrap();
        assert!(copy_until(&src,&dst,".env",std::time::Instant::now()).is_err());
        assert!(!dst.join(".env").exists());
        assert!(!fs::read_dir(&dst).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".wavex-copy-")));
        copy(&src,&dst,".env").unwrap();
        fs::write(src.join(".env"),"changed").unwrap();
        copy(&src,&dst,".env").unwrap();
        assert_eq!(fs::read_to_string(dst.join(".env")).unwrap(),"private");
        fs::remove_file(dst.join(".gitignore")).unwrap();
        assert!(excluded(&private_files(&dst).unwrap(), ".env"));
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join(".env"),"private").unwrap();
        for root in [&src,&dst] {
            let path = root.join("link");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&outside,&path).unwrap();
            #[cfg(windows)]
            junction::create(&outside,&path).unwrap();
            assert!(copy(&src,&dst,"link/.env").is_err());
            #[cfg(windows)]
            junction::delete(&path).unwrap();
            #[cfg(unix)]
            fs::remove_file(&path).unwrap();
            if root == &src {
                // Windows can leave an empty directory after removing the junction.
                fs::create_dir_all(src.join("link")).unwrap();
                assert!(!link(&fs::symlink_metadata(src.join("link")).unwrap()));
                fs::write(src.join("link/.env"),"private").unwrap();
            }
        }
        assert_eq!(fs::read_to_string(outside.join(".env")).unwrap(),"private");
    }

    #[test]
    fn restart_during_preparation_fails_closed_and_can_retry() {
        let temp = tempfile::tempdir().unwrap();
        let store = Environments::open(temp.path()).unwrap();
        let mut p = Plan {
            space:"project".into(),root:"root".into(),worktree:"checkout".into(),command:"cmd".into(),
            environment:Environment { copy:vec![".env".into()],..Default::default() },
            restricted:false,state:String::new(),steps:vec![],
        };
        p.restricted = true;
        p.begin(true);
        assert_eq!(p.steps[0]["state"],"waiting");
        assert_eq!(p.steps[1]["state"],"skipped");
        p.restricted = false;
        p.begin(true);
        p.steps[0]["state"] = json!("running");
        store.edit(|s| { s.chats.insert("chat".into(),p); Ok(()) }).unwrap();
        assert!(store.blocked("chat"));
        drop(store);
        let store = Environments::open(temp.path()).unwrap();
        assert_eq!(store.view("chat")["steps"][0]["state"],"failed");
        assert_eq!(store.view("chat")["state"],"failed");
        assert!(store.blocked("chat"));
        store.update("chat",|p| p.begin(true)).unwrap();
        assert_eq!(store.view("chat")["steps"][0]["state"],"waiting");
        store.update("chat",|p| p.state="ready".into()).unwrap();
        assert!(!store.blocked("chat"));
    }
}
