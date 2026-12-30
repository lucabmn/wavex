//! Git transport. No stash, user index writes, branch resets, or pushes.
//! Only the newly allocated private checkout is ever written.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use super::{Code, Reason};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) const MAX: usize = 96 << 20;
const FILE_LIMIT: usize = 16 << 20;
const INVENTORY: usize = 4 << 20;

pub(super) fn digest(bytes: &[u8]) -> String {
    crate::repos::hex(&Sha256::digest(bytes))
}

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(dir)
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.longpaths=true", "-c", "core.hooksPath=/dev/null",
               "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false",
               "-c", "core.quotePath=false"]);
    for key in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_COMMON_DIR",
                "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES"] {
        cmd.env_remove(key);
    }
    cmd
}

fn pipe(dir: &Path, args: &[&str], input: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut child = command(dir).args(args).stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut bytes = vec![];
    let result = std::thread::scope(|scope| {
        let mut stderr = child.stderr.take().unwrap();
        let errors = scope.spawn(move || {
            let mut first = Vec::new();
            let _ = stderr.by_ref().take(8192).read_to_end(&mut first);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            first
        });
        let writer = (!input.is_empty()).then(|| scope.spawn(move || stdin.write_all(input)));
        let read = child.stdout.take().unwrap().take(limit as u64 + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() > limit {
            let _ = child.kill();
        }
        let status = child.wait()?;
        read?;
        ensure!(bytes.len() <= limit, "tooLarge");
        if !status.success() {
            let stderr = errors.join().unwrap();
            if Reason::disk_full(&String::from_utf8_lossy(&stderr)) { bail!(Code::NoSpace.reason()); }
            if args[0] == "symbolic-ref" && status.code() == Some(1) { bail!(Code::DetachedHead.reason()); }
            bail!("git {} failed", args[0]);
        }
        if let Some(writer) = writer {
            writer.join().unwrap()?;
        }
        Ok::<_, anyhow::Error>(())
    });
    result?;
    Ok(bytes)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(pipe(dir, args, &[], INVENTORY)?)?.trim_end_matches(['\n','\r']).to_owned())
}

fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn remote(dir: &Path) -> Option<String> {
    // Never pass a credential-bearing URL, file transport or remote helper to a peer.
    let url = git(dir, &["remote", "get-url", "origin"]).ok()?;
    let parsed = crate::source_control::parse_git_remote(&url)?;
    let safe = |s: &str| !s.is_empty() && s != "." && s != ".."
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c));
    if !safe(&parsed.owner) || !safe(&parsed.repository) || !safe(&parsed.host) {
        return None;
    }
    Some(format!("https://{}/{}/{}.git", parsed.host, parsed.owner, parsed.repository))
}

fn safe_path(path: &str) -> Result<()> {
    ensure!(path.len() <= 4096 && !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|c| !c.is_empty() && c != "." && c != ".."
            && !c.ends_with(['.', ' ']) && !c.eq_ignore_ascii_case(".git")
            && !c.to_ascii_lowercase().starts_with("git~")), Code::UnsupportedFile.file(path));
    Ok(())
}

fn file(root: &Path, path: &str) -> Result<PathBuf> {
    safe_path(path)?;
    let mut dir = root.to_owned();
    for part in path.split('/') {
        dir.push(part);
        match dir.symlink_metadata() {
            Ok(m) => {
                ensure!(!m.is_symlink(), Code::UnsupportedFile.file(path));
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(m.file_attributes() & 0x400 == 0, Code::UnsupportedFile.file(path));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(dir)
}

// Only untracked files and upload names use this policy. Git already
// carries tracked content, including locally edited credential templates.
pub(super) fn secret(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    if parts.any(|dir| matches!(dir, ".ssh" | ".aws" | ".gnupg" | ".kube")) { return true; }
    match name {
        ".env.example" | ".env.sample" | ".env.template" => false,
        ".env" | ".npmrc" | ".netrc" | ".git-credentials" | "kubeconfig"
            | "id_rsa" | "id_dsa" | "id_ed25519" | "id_ecdsa" | "id_ecdsa_sk"
            | "id_ed25519_sk" | "id_xmss" => true,
        _ => name.starts_with(".env.") || [".pem", ".key", ".pfx", ".p12", ".jks", ".keystore", ".kdbx"]
            .iter().any(|suffix| name.ends_with(suffix)),
    }
}

pub(super) fn sensitive(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    if text.match_indices("-----BEGIN ").any(|(i, _)| {
        let header = &text[i + 11..];
        header.split_once("-----").is_some_and(|(kind, _)|
            kind.len() < 64 && kind.ends_with("PRIVATE KEY") && !kind.contains(['\n','\r']))
    }) { return true; }
    if ["ghp_", "github_pat_", "sk-live-", "sk_live_", "xoxb-"].iter().any(|&prefix| {
        text.match_indices(prefix).any(|(i, _)| text.as_bytes().get(i + prefix.len())
            .is_some_and(u8::is_ascii_alphanumeric))
    }) { return true; }
    text.match_indices("AKIA").any(|(i, _)| {
        let end = i + 20;
        (i == 0 || !bytes_at(&text, i-1).is_ascii_alphanumeric())
            && text.as_bytes().get(i+4..end).is_some_and(|tail|
                tail.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
            && !bytes_at(&text, end).is_ascii_alphanumeric()
    })
}

fn bytes_at(text: &str, i: usize) -> u8 {
    text.as_bytes().get(i).copied().unwrap_or_default()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Changes {
    pub branch: String,
    pub ahead: usize,
    pub files: usize,
    pub bytes: usize,
    pub untracked: usize,
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Skipped {
    pub path: String,
    pub why: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Image {
    mode: String,
    data: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Entry {
    path: String,
    staged: bool,
    index: Option<Image>,
    work: Option<Image>,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct Tree {
    pub head: String,
    pub branch: String,
    entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Package {
    tree: Tree,
    hash: String,
    bundle: String,
    pub snapshot: String,
}

pub(super) struct Scan {
    pub root: PathBuf,
    pub relative: String,
    pub changes: Changes,
    pub tree: Tree,
}

fn image(mode: &str, data: &[u8]) -> Result<Image> {
    ensure!(matches!(mode, "100644" | "100755"), "unsupported Git mode");
    Ok(Image { mode: mode.into(), data: B64.encode(data) })
}

fn mode(meta: &std::fs::Metadata, index: Option<&str>) -> &'static str {
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        let _ = index;
        meta.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = { let _ = meta; index == Some("100755") };
    if executable { "100755" } else { "100644" }
}

pub(super) fn scan(cwd: &Path, take: bool) -> Result<Scan> {
    let identity = git(cwd, &["rev-parse", "--show-toplevel", "--show-prefix", "--absolute-git-dir", "HEAD"])?;
    let mut fields = identity.lines();
    let root = PathBuf::from(fields.next().context("project root")?);
    let relative = fields.next().context("prefix")?.trim_end_matches('/').to_owned();
    if !relative.is_empty() { safe_path(&relative)?; }
    let git_dir = Path::new(fields.next().context("git directory")?);
    let operation = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply",
                     "sequencer", "BISECT_START", "index.lock"].iter().any(|m| git_dir.join(m).exists());
    let head = fields.next().context("HEAD")?.to_owned();
    ensure!(fields.next().is_none(), "invalid project root");

    let status = git(&root, &["status", "--porcelain=v1", "--no-renames", "-z",
        "--untracked-files=all", "--ignored=matching", "--ignore-submodules=none"]).map_err(|err| {
            if err.is::<std::string::FromUtf8Error>() { Code::UnsupportedFile.reason().into() } else { err }
        })?;
    let mut paths = BTreeMap::new();
    let mut ignored = BTreeSet::new();
    let mut changes = Changes::default();
    for row in status.split_terminator('\0') {
        ensure!(row.len() > 3 && row.is_char_boundary(3), "invalid status");
        let p = &row[3..];
        let xy = &row[..2];
        if xy == "!!" {
            ignored.insert(p.trim_end_matches('/'));
            changes.skipped.push(Skipped { path: p.into(), why: "ignored".into() });
            continue;
        }
        safe_path(p)?;
        ensure!(!xy.contains('U') && !matches!(xy, "AA" | "DD"), Code::Unmerged.file(p));
        ensure!(xy != " A" && !p.ends_with('/'), Code::UnsupportedFile.file(p));
        let pair = paths.entry(p).or_insert((false, false));
        pair.0 |= !matches!(row.as_bytes()[0], b' ' | b'?');
        pair.1 |= xy == "??";
    }
    ensure!(!operation, Code::GitOperation.reason());
    let branch = git(&root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    ensure!(oid(&head) && !branch.starts_with('-'), "conflict");
    changes.branch = branch.clone();
    ensure!(paths.len() <= 4096 && changes.skipped.len() <= 8192, "tooLarge");
    let mut index = BTreeMap::new();
    {
        // status omits assume-unchanged and skip-worktree edits. They
        // can't be distinguished from a clean worktree by the verifier.
        let output = pipe(&root, &["ls-files", "-v", "-s", "-z"], &[], MAX)?;
        for row in std::str::from_utf8(&output)?.split_terminator('\0') {
            let (header, path) = row.split_once('\t').context("index")?;
            let meta = header.strip_prefix("H ").ok_or_else(|| Code::UnsupportedFile.file(path))?;
            ensure!(!meta.starts_with("160000 "), Code::Submodule.file(path));
            if !paths.contains_key(path) { continue; }
            let mut fields = meta.split(' ');
            let mode = fields.next().context("mode")?;
            let id = fields.next().context("id")?;
            ensure!(oid(id) && fields.next() == Some("0") && mode != "160000", "conflict");
            index.insert(path.to_owned(), (mode.to_owned(), id.to_owned()));
        }
    }
    // One batch for the index, even for thousands of staged files.
    let mut ids = String::new();
    for (&path, &(staged, _)) in &paths {
        if staged && let Some((_, id)) = index.get(path) {
            ids.push_str(id);
            ids.push('\n');
        }
    }
    let blobs = if ids.is_empty() { vec![] } else {
        pipe(&root, &["cat-file", "--batch"], ids.as_bytes(), MAX)?
    };
    let mut images = BTreeMap::new();
    let mut remaining = blobs.as_slice();
    while !remaining.is_empty() {
        let (id, kind, contents) = next_object(&mut remaining)?;
        ensure!(kind == "blob", "unsupported entry");
        images.insert(id, contents);
    }
    // What Wavex copied into this worktree stays, even where the branch no longer ignores it.
    let private = crate::environment::private_files(&root)?;
    let mut entries = vec![];
    for (p, (staged, untracked)) in paths {
        let item = index.get(p);
        // A staged removal can leave an ignored local replacement. Keep
        // the deletion in the index without reading the replacement.
        let hidden = ignored.contains(p) || p.match_indices('/').any(|(i, _)| ignored.contains(&p[..i]));
        let mut omit = untracked && (secret(p) || crate::environment::excluded(&private, p));
        let mut meta = None;
        let mut bytes = vec![];
        if !hidden && !omit {
            let path = file(&root, p)?;
            match path.metadata() {
                Ok(m) if m.is_file() => {
                    ensure!(m.len() <= FILE_LIMIT as u64, Code::TooLarge.file(p));
                    std::fs::File::open(&path)?.take(FILE_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
                    ensure!(bytes.len() <= FILE_LIMIT, Code::SourceChanged.file(p));
                    omit = untracked && sensitive(&bytes);
                    if !omit { meta = Some(m); }
                }
                Ok(_) => bail!(Code::UnsupportedFile.file(p)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !untracked => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(Code::SourceChanged.file(p)),
                Err(e) => return Err(e.into()),
            }
        }
        if omit {
            changes.skipped.push(Skipped { path: p.into(), why: "secret".into() });
            // The replacement is untracked, but its staged deletion travels.
            if !staged { continue; }
            bytes.clear();
        }
        let mut staged_bytes = None;
        if staged && let Some((mode, id)) = item {
            ensure!(matches!(mode.as_str(), "100644" | "100755"), Code::UnsupportedFile.file(p));
            let data = images.get(id.as_str()).context("missing staged blob")?;
            ensure!(data.len() <= FILE_LIMIT, Code::TooLarge.file(p));
            staged_bytes = Some(*data);
        }
        changes.files += 1;
        changes.untracked += usize::from(untracked && !omit);
        changes.bytes += bytes.len() + staged_bytes.map_or(0, <[u8]>::len);
        ensure!(changes.bytes <= MAX/2, Code::TooLarge.file(p));
        if take {
            entries.push(Entry {
                path: p.into(), staged,
                index: staged_bytes.map(|v| image(&item.unwrap().0, v)).transpose()?,
                work: meta.as_ref().map(|m| image(mode(m, item.map(|i| i.0.as_str())), &bytes)).transpose()?,
            });
        }
    }
    Ok(Scan { root, relative, changes, tree: Tree { head, branch, entries } })
}

pub(super) fn tips(dir: &Path) -> Result<Vec<String>> {
    ensure!(git(dir, &["rev-parse", "--show-prefix"])?.is_empty(), "choose the project root");
    let ids = git(dir, &["rev-list", "--max-count=512", "HEAD", "--branches", "--remotes"])?;
    Ok(ids.lines().map(str::to_string).collect())
}

pub(super) fn preview_base(scan: &mut Scan, tips: &[String], cloning: bool) -> Result<()> {
    if cloning {
        // The picker must not fetch. A real move repeats negotiation with
        // the actual cloned objects before packing any history.
        let remote = git(&scan.root, &["rev-list", "--max-count=512", "--remotes=origin"])?;
        let known: Vec<_> = remote.lines().map(str::to_owned).collect();
        if known.is_empty() { return Ok(()); }
        return preview_base(scan, &known, false);
    }
    let base = base(scan, tips)?;
    if scan.changes.ahead > 0 {
        let range = base.map(|id| format!("{id}..{}", scan.tree.head))
            .unwrap_or_else(|| scan.tree.head.clone());
        check_objects(&scan.root, &range)?;
    }
    Ok(())
}

pub(super) fn base(scan: &mut Scan, tips: &[String]) -> Result<Option<String>> {
    ensure!(tips.len() <= 512 && tips.iter().all(|id| oid(id)), "invalid base");
    let known: BTreeSet<_> = tips.iter().map(String::as_str).collect();
    let history = git(&scan.root, &["rev-list", "--max-count=4096", &scan.tree.head])?;
    let base = history.lines().find(|id| known.contains(id)).map(str::to_owned);
    if !known.is_empty() && base.is_none() {
        bail!(Code::NoCommonCommit.reason());
    }
    let range = match &base {
        Some(id) => format!("{id}..{}", scan.tree.head),
        None => scan.tree.head.clone(),
    };
    scan.changes.ahead = git(&scan.root, &["rev-list", "--count", &range])?.parse()?;
    Ok(base)
}

fn next_object<'a>(rest: &mut &'a [u8]) -> Result<(&'a str, &'a str, &'a [u8])> {
    let end = rest.iter().position(|b| *b == b'\n').context("object header")?;
    let mut header = std::str::from_utf8(&rest[..end])?.split(' ');
    let id = header.next().context("object id")?;
    let kind = header.next().context("type")?;
    let n = header.next().context("length")?.parse::<usize>()?;
    let contents = rest.get(end+1..end+1+n).context("object body")?;
    *rest = rest.get(end+2+n..).context("object boundary")?;
    Ok((id, kind, contents))
}

// Bound the expanded history without reading or classifying blob contents.
fn check_objects(dir: &Path, range: &str) -> Result<()> {
    let ids = git(dir, &["rev-list", "--objects", "--no-object-names", range])? + "\n";
    let sizes = pipe(dir, &["cat-file", "--batch-check=%(objecttype) %(objectsize)"], ids.as_bytes(), INVENTORY)?;
    let mut total = 0usize;
    for line in std::str::from_utf8(&sizes)?.lines() {
        let (kind, size) = line.split_once(' ').context("object size")?;
        let size = size.parse::<usize>()?;
        total = total.saturating_add(size);
        ensure!(total <= MAX && (!matches!(kind, "blob" | "commit") || size <= FILE_LIMIT), Code::TooLarge.reason());
    }
    Ok(())
}

pub(super) fn pack(scan: Scan, base: Option<&str>, snapshot: &[u8]) -> Result<Vec<u8>> {
    let mut bundle = Vec::new();
    if base != Some(&scan.tree.head) {
        let mut args = vec!["bundle", "create", "-", "HEAD"];
        let exclude = base.map(|id| format!("^{id}"));
        if let Some(exclude) = &exclude { args.push(exclude); }
        let range = base.map(|b| format!("{b}..{}", scan.tree.head)).unwrap_or_else(|| scan.tree.head.clone());
        check_objects(&scan.root, &range)?;
        bundle = pipe(&scan.root, &args, &[], MAX/2)?;
        ensure!(bundle.split(|c| *c == b'\n').take_while(|line| !line.is_empty())
            .any(|line| line == format!("{} HEAD", scan.tree.head).as_bytes()), "HEAD changed");
    }
    ensure!(snapshot.len() + bundle.len() + scan.changes.bytes <= MAX * 2/3, "tooLarge");
    let package = Package {
        hash: scan.tree.hash()?, tree: scan.tree, bundle: B64.encode(bundle), snapshot: B64.encode(snapshot),
    };
    let bytes = serde_json::to_vec(&package)?;
    ensure!(bytes.len() <= MAX, "tooLarge");
    Ok(bytes)
}

impl Tree {
    pub fn hash(&self) -> Result<String> {
        // The commit fixes all unchanged entries. Hash path, index and work
        // image independently, including absence, executable bit and raw bytes.
        Ok(digest(&serde_json::to_vec(self)?))
    }
}

fn install(root: &Path, entry: &Entry) -> Result<()> {
    let path = file(root, &entry.path)?;
    if entry.staged {
        if let Some(data) = &entry.index {
            ensure!(matches!(data.mode.as_str(), "100644" | "100755"), "mode");
            let id = String::from_utf8(pipe(root, &["hash-object", "-w", "--stdin"], &B64.decode(&data.data)?, 128)?)?;
            ensure!(oid(id.trim()), "blob");
            git(root, &["update-index", "--add", "--cacheinfo", &data.mode, id.trim(), &entry.path])?;
        } else {
            git(root, &["update-index", "--force-remove", "--", &entry.path])?;
        }
    }
    if path.try_exists()? {
        ensure!(path.is_file(), "conflict");
        std::fs::remove_file(&path)?;
    }
    if let Some(work) = &entry.work {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let mut output = std::fs::File::create_new(&path)?;
        output.write_all(&B64.decode(&work.data)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(std::fs::Permissions::from_mode(if work.mode == "100755" { 0o755 } else { 0o644 }))?;
        }
        output.sync_all()?;
    }
    Ok(())
}

pub(super) fn unpack(stage: &Path, origin: Option<&str>, relative: &str) -> Result<(PathBuf, String, Vec<u8>)> {
    let package: Package = serde_json::from_reader(std::fs::File::open(stage.join("incoming"))?)?;
    let repo = stage.join("base.git");
    let root = stage.join("work");
    let tree = &package.tree;
    ensure!(oid(&tree.head) && !tree.branch.starts_with('-') && tree.hash()? == package.hash, "checksum");
    git(&repo, &["check-ref-format", "--branch", &tree.branch])?;
    if !package.bundle.is_empty() {
        let bundle = stage.join("commits.bundle");
        std::fs::write(&bundle, B64.decode(package.bundle)?)?;
        let path = bundle.to_str().context("path")?;
        git(&repo, &["bundle", "verify", path])?;
        git(&repo, &["bundle", "unbundle", path])?;
        std::fs::remove_file(bundle)?;
    }
    // Both the bare namespace and this worktree belong solely to this move.
    // Even an existing branch checked out in another folder stays untouched.
    if let Some(url) = origin {
        git(&repo, &["remote", "set-url", "origin", url])?;
    } else {
        git(&repo, &["remote", "remove", "origin"])?;
    }
    let branch = format!("refs/heads/{}", tree.branch);
    git(&repo, &["update-ref", &branch, &tree.head])?;
    git(&repo, &["worktree", "add", "--detach", root.to_str().context("path")?, &tree.head])?;
    git(&root, &["symbolic-ref", "HEAD", &branch])?;
    for entry in &tree.entries { install(&root, entry)?; }
    let actual = scan(&root, true)?;
    ensure!(actual.tree.hash()? == package.hash, "tree mismatch");
    let cwd = if relative.is_empty() { root } else { file(&root, relative)? };
    ensure!(cwd.is_dir(), "missing project subdirectory");
    Ok((cwd, tree.branch.clone(), B64.decode(package.snapshot)?))
}
