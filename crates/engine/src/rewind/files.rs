//! A turn starts from HEAD plus the dirty paths. Only changed paths get
//! durable byte images. Never touch the real index or alter a branch.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Result, now, save};

const FILE: usize = 2 * 1024 * 1024;
const TURN: usize = 8 * 1024 * 1024;
const CHAT: usize = 32 * 1024 * 1024;
pub(super) const TOTAL: usize = 192 * 1024 * 1024;
pub(super) const AGE: i64 = 14 * 86_400_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    unix: (i64, i64, u64),
}

impl Stamp {
    fn read(m: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            size: m.len(),
            modified: m.modified().ok()?,
            #[cfg(unix)]
            unix: (m.ctime(), m.ctime_nsec(), m.ino()),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Image {
    Missing,
    File { data: String, mode: u32 },
    Unknown(String),
    Skipped { reason: String, stamp: Stamp },
}

impl Image {
    fn reason(&self) -> Option<&str> {
        match self {
            Self::Unknown(why) | Self::Skipped { reason: why, .. } => Some(why),
            _ => None,
        }
    }

    fn new(raw: &[u8], mode: u32, left: &mut usize) -> Self {
        if raw.len() > FILE || raw.len() > *left {
            return Self::Unknown("tooBig".into());
        }
        *left -= raw.len();
        Self::File { data: STANDARD.encode(raw), mode }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Change {
    root: PathBuf,
    path: String,
    before: Image,
    after: Image,
}

#[derive(Default)]
pub(super) struct Plan {
    pub changes: Vec<Change>,
    pub kept: Vec<Value>,
    pub commits: u64,
    pub unavailable: bool,
}

impl Plan {
    pub fn view(&self) -> Value {
        let changed: Vec<_> = self
            .changes
            .iter()
            .map(|c| {
                let kind = match (&c.before, &c.after) {
                    (Image::Missing, _) => "remove",
                    (_, Image::Missing) => "recreate",
                    _ => "restore",
                };
                json!({"path":c.path,"kind":kind})
            })
            .collect();
        let state = if self.unavailable {
            "unavailable"
        } else if changed.is_empty() && self.kept.is_empty() {
            "none"
        } else {
            "available"
        };
        json!({"state":state,"changed":changed,"kept":self.kept})
    }
}

fn command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["-c", "core.fsmonitor=false"]);
    cmd
}

// Each blocking capture gets a single deadline across all of its Git calls.
// Keep output off the pipe so a large status cannot stall while we poll.
thread_local! {
    static DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

pub(super) fn bounded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let previous = DEADLINE.replace(Some(end));
    let result = f();
    DEADLINE.set(previous);
    if std::time::Instant::now() < end { result } else { Err("Checkout scan timed out".into()) }
}

fn output(cmd: &mut Command) -> Result<(Option<i32>, Vec<u8>)> {
    use std::io::{Read, Seek};
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let end = DEADLINE.get().unwrap_or_else(|| Instant::now() + Duration::from_secs(20));
    if Instant::now() >= end {
        return Err("Checkout scan timed out".into());
    }
    let mut data = tempfile::tempfile().map_err(super::error)?;
    let mut child = cmd
        .stdout(data.try_clone().map_err(super::error)?)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Git unavailable")?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Checkout scan timed out".into());
            }
        }
    };
    data.rewind().map_err(super::error)?;
    let mut bytes = vec![];
    data.take((TURN + 1) as u64).read_to_end(&mut bytes).map_err(super::error)?;
    if bytes.len() > TURN {
        return Err("Git output too large".into());
    }
    Ok((status.code(), bytes))
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let (status, bytes) = output(command(root).args(args))?;
    if status != Some(0) {
        return Err("Cannot inspect the worktree".into());
    }
    Ok(bytes)
}

fn line(root: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git(root, args)?).map_err(|_| "Unsupported Git path")?.trim_end().to_owned())
}

fn relative(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && !part.ends_with(['.', ' ']) && !part.eq_ignore_ascii_case(".git"))
}

fn ignored(root: &Path, path: &str) -> bool {
    !relative(path)
        || !matches!(
            output(command(root).args(["check-ignore", "-q", "--no-index", "--", path])),
            Ok((Some(1), _))
        )
}

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    m.file_type().is_symlink()
}

fn mode(m: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    u32::from(m.permissions().readonly())
}

fn inspect(root: &Path, path: &str, left: &mut usize) -> Result<Image> {
    inspect_after(root, path, left, None)
}

fn inspect_after(root: &Path, path: &str, left: &mut usize, before: Option<&Image>) -> Result<Image> {
    if !relative(path) {
        return Err("Invalid path".into());
    }
    let mut full = root.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        full.push(part);
        let m = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Image::Missing),
            _ => return Err("Cannot check a path".into()),
        };
        if linked(&m) || if parts.peek().is_some() { !m.is_dir() } else { !m.is_file() } {
            return Err("Unsupported file or link".into());
        }
        if m.is_file() {
            if let Some(old @ Image::Skipped { stamp, .. }) = before
                && Stamp::read(&m).as_ref() == Some(stamp)
            {
                return Ok(old.clone());
            }
            if m.len() > FILE.min(*left) as u64 {
                let reason = if m.len() > FILE as u64 { "tooBig" } else { "notRecorded" }.to_owned();
                return Ok(match Stamp::read(&m) {
                    Some(stamp) => Image::Skipped { reason, stamp },
                    None => Image::Unknown(reason),
                });
            }
            use std::io::Read;
            let (file, _parents) = crate::uploads::open_beneath(root, Path::new(path), false)
                .map_err(|_| "Cannot safely open file")?;
            let mut bytes = vec![];
            file.take(FILE as u64 + 1).read_to_end(&mut bytes).map_err(|_| "Cannot read file")?;
            return Ok(Image::new(&bytes, mode(&m), left));
        }
    }
    Err("Empty path".into())
}

// Read HEAD and the dirty paths from one status call. In particular do
// not spawn a Git process per dirty file on the prompt dispatch path.
fn dirty(root: &Path) -> Result<(String, BTreeSet<String>)> {
    let raw = git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--no-ahead-behind",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
    )?;
    let mut paths = BTreeSet::new();
    let mut head = None;
    for row in raw.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let row = std::str::from_utf8(row).map_err(|_| "Non-UTF8 path")?;
        if let Some(oid) = row.strip_prefix("# branch.oid ") {
            head = Some(if oid == "(initial)" { String::new() } else { oid.to_owned() });
        }
        if row.starts_with("# ") {
            continue;
        }
        let path = if row.starts_with("1 ") { row.splitn(9, ' ').nth(8) } else { row.strip_prefix("? ") }
            .ok_or("Unsupported Git status")?;
        if paths.len() >= 512 {
            return Err("Too many dirty files".into());
        }
        if relative(path) {
            paths.insert(path.to_owned());
        }
    }
    Ok((head.ok_or("Missing branch information")?, paths))
}

// Also check paths tracked despite a matching ignore rule. Use a file for
// stdin so a large reply cannot fill a pipe while we are still writing.
fn exclude_ignored(root: &Path, paths: &mut BTreeSet<String>) -> Result<()> {
    use std::io::Seek;
    paths.retain(|p| relative(p));
    if paths.is_empty() {
        return Ok(());
    }
    let mut input = tempfile::tempfile().map_err(super::error)?;
    for path in paths.iter() {
        write!(input, "{path}\0").map_err(super::error)?;
    }
    input.rewind().map_err(super::error)?;
    let (status, bytes) =
        output(command(root).args(["check-ignore", "--no-index", "-z", "--stdin"]).stdin(input))?;
    if !matches!(status, Some(0 | 1)) {
        return Err("Cannot verify ignored files".into());
    }
    for p in bytes.split(|b| *b == 0) {
        paths.remove(std::str::from_utf8(p).map_err(super::error)?);
    }
    Ok(())
}

fn committed(root: &Path, head: &str, path: &str, left: &mut usize) -> Result<Image> {
    if head.is_empty() {
        return Ok(Image::Missing);
    }
    let entry = git(root, &["--literal-pathspecs", "ls-tree", "-zl", head, "--", path])?;
    if entry.is_empty() {
        return Ok(Image::Missing);
    }
    let fields = std::str::from_utf8(&entry).map_err(|_| "Unsupported Git path")?;
    let mut fields = fields.split_whitespace();
    let exec = match fields.next() {
        Some("100644") => false,
        Some("100755") => true,
        _ => return Err("Cannot restore links or submodules".into()),
    };
    let size = fields.nth(2).and_then(|n| n.parse::<usize>().ok()).ok_or("Unknown blob size")?;
    if size > FILE.min(*left) {
        return Ok(Image::Unknown("tooBig".into()));
    }
    // A Git filter may run arbitrary commands or produce different bytes.
    let filter = git(root, &["check-attr", "-z", "filter", "--", path])?;
    if !filter.ends_with(b"\0unspecified\0") && !filter.ends_with(b"\0unset\0") {
        return Err("Custom Git filter".into());
    }
    let bytes = git(root, &["cat-file", "--filters", &format!("{head}:{path}")])?;
    Ok(Image::new(
        &bytes,
        if cfg!(windows) {
            0
        } else if exec {
            0o755
        } else {
            0o644
        },
        left,
    ))
}

pub(super) struct Start {
    pub root: PathBuf,
    head: String,
    pub at: i64,
    message: String,
    dirty: BTreeMap<String, Image>,
    shared: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Turn {
    chat: String,
    message: String,
    #[serde(default)]
    pub steers: Vec<String>,
    at: i64,
    commits: u64,
    pub shared: bool,
    changes: Vec<Change>,
}

impl Start {
    pub fn capture(cwd: &Path, message: String) -> Result<Self> {
        let top = if cwd.join(".git").exists() {
            cwd.to_path_buf()
        } else {
            PathBuf::from(line(cwd, &["rev-parse", "--show-toplevel"])?)
        };
        let root = fs::canonicalize(top).map_err(|_| "No checkout")?;
        let (head, mut paths) = dirty(&root)?;
        exclude_ignored(&root, &mut paths)?;
        let mut files = BTreeMap::new();
        let mut left = TURN / 2;
        for path in paths {
            let image = inspect(&root, &path, &mut left).unwrap_or(Image::Unknown("notRecorded".into()));
            files.insert(path, image);
        }
        Ok(Self { root, head, at: now(), message, dirty: files, shared: false })
    }

    pub fn finish(mut self, chat: &str) -> Result<Turn> {
        let root = &self.root;
        let (end, mut paths) = dirty(root)?;
        paths.extend(self.dirty.keys().cloned());
        let mut commits = 0;
        if self.head != end {
            if end.is_empty() {
                return Err("HEAD disappeared".into());
            }
            let range = if self.head.is_empty() { end.clone() } else { format!("{}..{end}", self.head) };
            commits =
                line(root, &["rev-list", "--count", &range])?.parse().map_err(|_| "Cannot count commits")?;
            let diff = if self.head.is_empty() {
                git(root, &["ls-tree", "-rz", "--name-only", &end])?
            } else {
                git(root, &["diff", "--no-renames", "--name-only", "-z", &self.head, &end, "--"])?
            };
            for raw in diff.split(|b| *b == 0).filter(|p| !p.is_empty()) {
                paths.insert(std::str::from_utf8(raw).map_err(|_| "Non-UTF8 path")?.to_owned());
            }
        }
        if paths.len() > 512 {
            return Err("Large rewrite".into());
        }
        exclude_ignored(root, &mut paths)?;
        // A newly visible untracked file might have been ignored (e.g.
        // credentials) at dispatch. Never infer that it was created by
        // this turn, or read its contents, if the rules changed.
        for rule in paths.iter().filter(|p| p.rsplit('/').next() == Some(".gitignore")) {
            let current = inspect(root, rule, &mut FILE.clone())?;
            if self.dirty.get(rule) != Some(&current) || current.reason().is_some() {
                return Err("Ignore rules changed".into());
            }
        }
        let mut changes = vec![];
        let mut left = TURN;
        for path in paths {
            let after = inspect_after(root, &path, &mut left, self.dirty.get(&path))
                .unwrap_or_else(|_| Image::Unknown("notRecorded".into()));
            let before = match self.dirty.remove(&path) {
                Some(image) => image,
                None => committed(root, &self.head, &path, &mut left)
                    .unwrap_or(Image::Unknown("notRecorded".into())),
            };
            if before != after || matches!(before, Image::Unknown(_)) {
                changes.push(Change { root: root.clone(), path, before, after });
            }
        }
        Ok(Turn {
            chat: chat.into(),
            message: self.message,
            steers: vec![],
            at: self.at,
            commits,
            shared: self.shared,
            changes,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Ledger {
    pub turns: Vec<(PathBuf, usize, Arc<Turn>)>,
}

impl Ledger {
    pub fn load(&mut self, dir: &Path) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|s| s != "json") {
                continue;
            }
            if !entry.metadata().is_ok_and(|m| m.len() <= CHAT as u64) {
                continue;
            }
            if let Ok(bytes) = fs::read(&path)
                && let Ok(turn) = serde_json::from_slice::<Turn>(&bytes)
            {
                self.turns.push((path, bytes.len(), Arc::new(turn)));
            }
        }
        for file in self.trim() {
            let _ = fs::remove_file(file);
        }
    }

    pub fn trim(&mut self) -> Vec<PathBuf> {
        let mut expired = Vec::new();
        let mut total = 0;
        let mut per_chat = HashMap::new();
        let since = now() - AGE;
        self.turns.sort_by_key(|(_, _, t)| std::cmp::Reverse(t.at));
        self.turns.retain(|(file, size, turn)| {
            let used = per_chat.entry(turn.chat.clone()).or_insert(0);
            if turn.at < since || *used + size > CHAT || total + size > TOTAL {
                expired.push(file.clone());
                return false;
            }
            *used += size;
            total += size;
            true
        });
        expired
    }

    // Undo owns only our restore writes. A later turn can also contain
    // unrelated edits made by the person in the same checkout.
    pub fn plan(
        &self,
        chat: &str,
        messages: &[&str],
        active: impl Fn(&Path) -> bool,
        undo: Option<(i64, Vec<Change>)>,
    ) -> Plan {
        let mut plan = Plan::default();
        let mut missing: BTreeSet<_> = messages.iter().copied().collect();
        let mut changes = BTreeMap::<(PathBuf, String), (Change, i64, Option<&str>)>::new();
        let undoing = undo.is_some();
        let mut kept = BTreeSet::new();
        if let Some((at, previous)) = undo {
            for mut c in previous {
                let key = (c.root.clone(), c.path.clone());
                c.reverse();
                changes.insert(key, (c, at, None));
            }
        }
        for (_, _, t) in self.turns.iter().rev().filter(|(_, _, t)| {
            t.chat == chat && t.at >= now() - AGE && messages.contains(&t.message.as_str())
        }) {
            missing.remove(t.message.as_str());
            for steer in &t.steers {
                missing.remove(steer.as_str());
            }
            plan.commits += t.commits;
            for c in &t.changes {
                let key = (c.root.clone(), c.path.clone());
                if undoing {
                    if !changes.contains_key(&key) && kept.insert(key) {
                        plan.kept.push(json!({"path":c.path,"reason":"changedSince"}));
                    }
                    continue;
                }
                let (merged, _, reason) = changes.entry(key).or_insert_with(|| {
                    let mut initial = c.clone();
                    initial.after = initial.before.clone();
                    (initial, t.at, None)
                });
                if merged.after != c.before {
                    *reason = Some("changedSince");
                }
                if t.shared {
                    *reason = Some("otherChat");
                }
                if let Some(why) = c.before.reason().or_else(|| c.after.reason()) {
                    *reason = Some(why);
                }
                merged.after = c.after.clone();
            }
        }
        plan.unavailable = !missing.is_empty();
        for (change, at, mut reason) in changes.into_values() {
            let root = &change.root;
            if active(root)
                || self.turns.iter().any(|(_, _, t)| {
                    t.chat != chat
                        && t.at >= at
                        && t.changes.iter().any(|c| c.path == change.path && &c.root == root)
                })
            {
                reason = Some("otherChat");
            }
            if plan.unavailable && !undoing {
                reason = reason.or(Some("notRecorded"));
            }
            if reason.is_none() && !change.matches(&change.after) {
                reason = Some("changedSince");
            }
            if let Some(reason) = reason {
                plan.kept.push(json!({"path":change.path,"reason":reason}));
            } else if change.before != change.after {
                plan.changes.push(change);
            }
        }
        plan
    }
}

impl Change {
    fn matches(&self, image: &Image) -> bool {
        fs::canonicalize(&self.root).ok().as_ref() == Some(&self.root)
            && !ignored(&self.root, &self.path)
            && inspect(&self.root, &self.path, &mut FILE.clone()).as_ref() == Ok(image)
    }

    pub fn reverse(&mut self) {
        std::mem::swap(&mut self.before, &mut self.after);
    }

    fn write(&self, from: &Image, to: &Image) -> Result<()> {
        let dest = self.root.join(&self.path);
        if !self.matches(from) {
            return Err("File changed during rewind".into());
        }
        match to {
            Image::Missing => fs::remove_file(dest).map_err(|_| "Cannot remove changed file".into()),
            Image::Unknown(_) | Image::Skipped { .. } => Err("Missing file snapshot".into()),
            Image::File { data, mode } => {
                let bytes = STANDARD.decode(data).map_err(|_| "Unreadable file snapshot")?;
                let parent = dest.parent().ok_or("Missing directory")?;
                fs::create_dir_all(parent).map_err(|_| "Cannot create directory")?;
                let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "Cannot stage restore")?;
                tmp.write_all(&bytes).map_err(|_| "Cannot stage bytes")?;
                let mut perms =
                    tmp.as_file().metadata().map_err(|_| "Cannot inspect staged file")?.permissions();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    perms.set_mode(*mode & 0o777);
                }
                #[cfg(not(unix))]
                perms.set_readonly(*mode != 0);
                tmp.as_file().set_permissions(perms).map_err(|_| "Cannot restore file permissions")?;
                tmp.as_file().sync_all().map_err(|_| "Cannot flush staged file")?;
                if !self.matches(from) {
                    return Err("File changed while staging".into());
                }
                if *from == Image::Missing {
                    tmp.persist_noclobber(dest).map_err(|_| "Cannot recreate file")?;
                } else {
                    tmp.persist(dest).map_err(|_| "Cannot replace file")?;
                }
                Ok(())
            }
        }
    }
}

// Both directions are idempotent. Verify every source before the first
// write and check again at the actual replacement boundary.
#[cfg(test)]
fn apply(changes: &[Change]) -> Result<()> {
    apply_recorded(changes, |_| Ok(()))
}

pub(super) fn apply_recorded(changes: &[Change], mut record: impl FnMut(usize) -> Result<()>) -> Result<()> {
    for c in changes {
        if !c.matches(&c.after) {
            return Err("Files changed. Preview the edit again.".into());
        }
    }
    for (i, c) in changes.iter().enumerate() {
        record(i + 1)?;
        c.write(&c.after, &c.before)?;
    }
    Ok(())
}

pub(super) fn rollback(changes: &[Change]) -> Result<()> {
    let mut result = Ok(());
    for c in changes.iter().rev() {
        if c.matches(&c.before) {
            if let Err(e) = c.write(&c.before, &c.after) {
                result = Err(e);
            }
        }
    }
    result
}

#[cfg(test)]
pub(super) fn example_change(root: &Path) -> Change {
    git(root, &["init", "-q"]).unwrap();
    fs::write(root.join("added"), "agent").unwrap();
    Change {
        root: fs::canonicalize(root).unwrap(),
        path: "added".into(),
        before: Image::Missing,
        after: inspect(root, "added", &mut FILE.clone()).unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        git(tmp.path(), &["init", "-q"]).unwrap();
        tmp
    }

    #[test]
    fn binary_rename_delete_new_ignore_and_undo() {
        let temp = repo();
        let root = temp.path();
        fs::write(root.join(".gitignore"), ".env\n").unwrap();
        fs::write(root.join(".env"), "ignored").unwrap();
        fs::write(root.join("deleted"), "old").unwrap();
        fs::write(root.join("old"), "name").unwrap();
        fs::write(root.join("binary"), [0, 255, 1]).unwrap();
        let capture = Start::capture(root, "message".into()).unwrap();
        fs::rename(root.join("old"), root.join("renamed")).unwrap();
        fs::remove_file(root.join("deleted")).unwrap();
        fs::write(root.join("new"), "file").unwrap();
        fs::write(root.join("binary"), [1, 2, 0]).unwrap();
        fs::write(root.join(".env"), "changed").unwrap();
        let turn = capture.finish("chat").unwrap();
        assert_eq!(turn.changes.len(), 5);
        apply(&turn.changes).unwrap();
        assert_eq!(fs::read(root.join("binary")).unwrap(), [0, 255, 1]);
        assert_eq!(fs::read(root.join("deleted")).unwrap(), b"old");
        assert!(root.join("old").exists() && !root.join("renamed").exists());
        assert!(!root.join("new").exists());
        assert_eq!(fs::read(root.join(".env")).unwrap(), b"changed");
        rollback(&turn.changes).unwrap();
        assert!(root.join("renamed").exists() && root.join("new").exists());
    }

    #[test]
    fn changed_since_prevents_all_writes_and_partial_restore_rolls_back() {
        let temp = repo();
        let root = temp.path();
        let capture = Start::capture(root, "message".into()).unwrap();
        for name in ["a", "b"] {
            fs::write(root.join(name), "agent").unwrap();
        }
        let turn = capture.finish("chat").unwrap();
        fs::write(root.join("b"), "person").unwrap();
        assert!(apply(&turn.changes).is_err());
        assert_eq!(fs::read(root.join("a")).unwrap(), b"agent");
        let p = tempfile::tempdir().unwrap();
        let mut ledger = Ledger::default();
        save(&p.path().join("turn.json"), &turn).unwrap();
        ledger.load(p.path());
        let plan = ledger.plan("chat", &["message"], |_| false, None);
        assert_eq!(plan.kept[0]["reason"], "changedSince");
        assert_eq!(plan.changes.len(), 1);
        apply(&plan.changes).unwrap();
        rollback(&turn.changes).unwrap();
        rollback(&turn.changes).unwrap();
        assert_eq!(fs::read(root.join("a")).unwrap(), b"agent");
        assert_eq!(fs::read(root.join("b")).unwrap(), b"person");
    }

    #[test]
    fn unchanged_large_and_budget_skipped_files_do_not_count() {
        let tmp = repo();
        let root = tmp.path();
        for path in ["a", "b", "c"] {
            fs::write(root.join(path), vec![0; FILE]).unwrap();
        }
        fs::write(root.join("large"), vec![1; FILE + 1]).unwrap();
        let start = Start::capture(root, "msg".into()).unwrap();
        assert_eq!(start.dirty["large"].reason(), Some("tooBig"));
        assert_eq!(start.dirty["c"].reason(), Some("notRecorded"));
        assert!(start.finish("chat").unwrap().changes.is_empty());
        let start = Start::capture(root, "msg".into()).unwrap();
        fs::write(root.join("large"), vec![0; FILE + 2]).unwrap();
        let turn = start.finish("chat").unwrap();
        assert_eq!(turn.changes.len(), 1);
        assert_eq!(turn.changes[0].before.reason(), Some("tooBig"));
    }

    #[test]
    fn unreadable_postimage_is_kept_and_never_deleted() {
        let tmp = repo();
        let root = tmp.path();
        let outside = tempfile::tempdir().unwrap();
        fs::write(root.join("path"), "file").unwrap();
        let capture = Start::capture(root, "msg".into()).unwrap();
        fs::remove_file(root.join("path")).unwrap();
        #[cfg(windows)]
        junction::create(outside.path(), root.join("path")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), root.join("path")).unwrap();
        let turn = capture.finish("chat").unwrap();
        let mut ledger = Ledger::default();
        ledger.turns.push((PathBuf::new(), 0, Arc::new(turn)));
        let plan = ledger.plan("chat", &["msg"], |_| false, None);
        assert!(plan.changes.is_empty());
        assert_eq!(plan.kept[0]["reason"], "notRecorded");
        #[cfg(windows)]
        junction::delete(root.join("path")).unwrap();
    }

    #[test]
    fn undo_only_reverses_unchanged_restore_writes() {
        let tmp = repo();
        let root = tmp.path();
        fs::write(root.join("both"), "base").unwrap();
        fs::write(root.join("untouched"),"before").unwrap();
        let first = Start::capture(root, "old".into()).unwrap();
        fs::write(root.join("both"), "original").unwrap();
        fs::write(root.join("untouched"),"original").unwrap();
        let old = first.finish("chat").unwrap();
        apply(&old.changes).unwrap();
        let edit = Start::capture(root, "edit".into()).unwrap();
        fs::write(root.join("both"), "changed").unwrap();
        fs::write(root.join("new"), "response").unwrap();
        let turn = edit.finish("chat").unwrap();
        let mut ledger = Ledger::default();
        ledger.turns.push((PathBuf::new(), 0, Arc::new(turn)));
        let keep = ledger.plan("chat", &["edit"], |_| false, Some((old.at, vec![])));
        assert!(keep.changes.is_empty());
        assert_eq!(keep.kept.len(), 2);
        let undo = ledger.plan("chat", &["edit"], |_| false, Some((old.at, old.changes)));
        assert_eq!(undo.changes.len(), 1);
        assert_eq!(undo.kept.len(), 2);
        assert!(undo.kept.iter().all(|k| k["reason"] == "changedSince"));
        apply(&undo.changes).unwrap();
        assert_eq!(fs::read(root.join("new")).unwrap(), b"response");
        assert_eq!(fs::read(root.join("both")).unwrap(), b"changed");
        assert_eq!(fs::read(root.join("untouched")).unwrap(), b"original");
    }

    #[test]
    fn changing_ignore_rules_cannot_turn_a_secret_into_a_new_file() {
        let tmp = repo();
        let root = tmp.path();
        fs::write(root.join(".gitignore"), "private").unwrap();
        fs::write(root.join("private"), "ignored bytes").unwrap();
        let capture = Start::capture(root, "message".into()).unwrap();
        assert!(!capture.dirty.contains_key("private"));
        fs::remove_file(root.join(".gitignore")).unwrap();
        assert!(capture.finish("chat").is_err());
    }

    #[test]
    fn links_and_parent_traversal_are_never_restored() {
        let tmp = repo();
        let outside = tempfile::tempdir().unwrap();
        let mut left = FILE;
        assert!(inspect(tmp.path(), "../x", &mut left).is_err());
        let path = tmp.path().join("link");
        #[cfg(windows)]
        junction::create(outside.path(), &path).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), &path).unwrap();
        assert!(inspect(tmp.path(), "link/file", &mut left).is_err());
        #[cfg(windows)]
        junction::delete(&path).unwrap();
    }
}
