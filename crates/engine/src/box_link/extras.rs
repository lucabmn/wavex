use super::*;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::fs;
use tokio::sync::mpsc;

const BUDGET: u64 = 256 * MIB;
const MAX_FILES: usize = 20000;
pub(super) const MIB: u64 = 1024 * 1024;
const SKILLS: &[&str] = &[
    ".agents/skills", ".claude/skills", ".codex/skills", ".pi/agent/skills",
    ".config/opencode/skills", ".hermes/skills", ".cursor/skills", ".gemini/skills",
];
const INSTRUCTIONS: &[&str] = &[
    ".codex/AGENTS.md", ".codex/AGENTS.override.md", ".claude/CLAUDE.md", ".agents/AGENTS.md",
    ".config/opencode/AGENTS.md", ".pi/agent/AGENTS.md", ".gemini/GEMINI.md", ".hermes/SOUL.md",
];


use super::seed::{allowed, checked, link};

fn skill(name: &str) -> bool {
    allowed(name) && SKILLS.iter().any(|root| {
        name.strip_prefix(root).and_then(|tail| tail.strip_prefix('/'))
            .is_some_and(|tail| tail.split('/').all(|c| !c.starts_with('.') && c != "node_modules"))
    })
}

pub(super) fn env(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|name| matches!(name, ".env" | ".dev.vars") || name.starts_with(".env."))
}

#[derive(Serialize, Deserialize)]
struct Record {
    name: String,
    global: bool,
    executable: bool,
    target: Option<String>,
}

struct Scan {
    tx: mpsc::Sender<(Vec<u8>, Vec<u8>)>,
    remaining: u64,
    names: Vec<String>,
    skipped: Vec<String>,
    links: Vec<Record>,
}

impl Scan {
    fn skip(&mut self, name: &str) {
        if self.skipped.len() < 4 {
            self.skipped.push(name.chars().filter(|c| !c.is_control()).take(100).collect());
        }
    }

    fn emit(&mut self, record: Record, bytes: Vec<u8>) -> anyhow::Result<()> {
        ensure!(self.names.len() < MAX_FILES && bytes.len() as u64 <= self.remaining, "Personal file limit reached.");
        let meta = serde_json::to_vec(&record)?;
        ensure!(meta.len() <= 32768, "Filename too long.");
        self.names.push(record.name.chars().take(100).collect());
        self.remaining -= bytes.len() as u64;
        self.tx.blocking_send((meta, bytes)).map_err(|_| anyhow::anyhow!("The transfer ended."))
    }

    fn visit(&mut self, root: &Path, name: &str, global: bool, top: bool) -> anyhow::Result<()> {
        ensure!(allowed(name) && name.split('/').count() <= 64, "Invalid personal filename.");
        if (top || !global) && let Some((parent,_)) = name.rsplit_once('/') { checked(root,parent)?; }
        let path = name.split('/').fold(root.to_owned(), |path, part| path.join(part));
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if top && e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut record = Record { name: name.into(), global, executable: false, target: None };
        if link(&meta) {
            ensure!(global && skill(name) && self.links.len() < MAX_FILES, "Unsupported link.");
            let target = path.canonicalize()?;
            let relative = target.strip_prefix(root)?.to_str().context("Unsupported skill name.")?.replace('\\', "/");
            ensure!(skill(&relative) && checked(root, &relative)? == target, "External skill link.");
            record.target = Some(relative);
            self.links.push(record);
            return Ok(());
        }
        let path = checked(root, name)?;
        if meta.is_dir() && global && !INSTRUCTIONS.contains(&name) {
            for entry in fs::read_dir(path)? {
                if self.tx.is_closed() { break; }
                if self.names.len() >= MAX_FILES { self.skip(name); break; }
                let Some(child) = entry.ok().and_then(|e| e.file_name().into_string().ok()) else {
                    self.skip(name);
                    continue;
                };
                if !child.starts_with('.') && child != "node_modules"
                    && self.visit(root, &format!("{name}/{child}"), true, false).is_err() {
                    self.skip(&format!("{name}/{child}"));
                }
            }
            return Ok(());
        }
        let limit = self.remaining.min(if global { 8 * MIB } else { MIB });
        ensure!(meta.is_file() && meta.len() <= limit, "File too large.");
        let mut bytes = Vec::new();
        let mut input = std::io::Read::take(fs::File::open(path)?, limit + 1);
        std::io::Read::read_to_end(&mut input, &mut bytes)?;
        ensure!(bytes.len() as u64 <= limit && !bytes.split(|&b| b == b'\n')
            .any(|line| line.starts_with(b"-----BEGIN ") && line.windows(12).any(|s| s == b"PRIVATE KEY-")), "Excluded file.");
        #[cfg(unix)]
        { record.executable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0; }
        #[cfg(not(unix))]
        { record.executable = bytes.starts_with(b"#!"); }
        self.emit(record, bytes)
    }
}

pub(super) async fn send(stream: &mut wavex_preview::mux::Stream, home: &Path, path: &Path, envs: Vec<String>) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let (tx, mut rx) = mpsc::channel(4);
    let (home, path) = (home.to_owned(), path.to_owned());
    let scan = tokio::task::spawn_blocking(move || {
        let mut scan = Scan { tx, remaining: BUDGET, names: Vec::new(), skipped: Vec::new(), links: Vec::new() };
        for name in envs {
            if scan.visit(&path, &name, false, false).is_err() { scan.skip(&name); }
        }
        if home.is_absolute() {
            let home = match home.canonicalize() { Ok(h) => h, Err(_) => return (vec!["personal folders".into()], scan.names) };
            for name in SKILLS.iter().chain(INSTRUCTIONS) {
                if scan.visit(&home, name, true, true).is_err() { scan.skip(name); }
            }
            for record in std::mem::take(&mut scan.links) {
                let name = record.name.clone();
                if scan.emit(record, Vec::new()).is_err() { scan.skip(&name); }
            }
        }
        (scan.skipped, scan.names)
    });
    while let Some((meta, data)) = rx.recv().await {
        write_bytes(stream, &meta).await?;
        write_bytes(stream, &data).await?;
    }
    stream.write_u64(0).await?;
    Ok(scan.await.unwrap_or_else(|_| (vec!["personal files".into()], Vec::new())))
}

fn install(record: Record, bytes: Vec<u8>, home: &Path, project: &Path) -> anyhow::Result<()> {
    let name = &record.name;
    ensure!(if record.global { skill(name) || INSTRUCTIONS.contains(&name.as_str()) } else { env(name) }, "Invalid Box file.");
    let root = if record.global { home } else { project };
    let path = checked(root, name)?;
    let dir = path.parent().context("Missing folder.")?;
    fs::create_dir_all(dir)?;
    if let Some(target) = record.target {
        ensure!(record.global && skill(name) && skill(&target) && bytes.is_empty(), "Invalid skill link.");
        let target_path = checked(home, &target)?;
        ensure!(target_path.exists() && target_path.canonicalize()?.starts_with(home.canonicalize()?), "Missing skill target.");
        #[cfg(unix)]
        {
            let mut relative = PathBuf::new();
            for _ in dir.strip_prefix(home)?.components() { relative.push(".."); }
            relative.push(target);
            std::os::unix::fs::symlink(relative, path)?;
        }
        #[cfg(windows)]
        junction::create(target_path, path)?;
        return Ok(());
    }
    ensure!(bytes.len() as u64 <= if record.global { 8*MIB } else { MIB }, "File too large.");
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut tmp, &bytes)?;
    #[cfg(unix)]
    if record.executable {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file().set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    if let Err(e) = tmp.persist_noclobber(path) {
        ensure!(e.error.kind() == std::io::ErrorKind::AlreadyExists, "Could not install a Box file.");
    }
    Ok(())
}

pub(super) async fn receive(stream: &mut DuplexStream, home: &Path, project: &Path, existing: bool) -> anyhow::Result<Option<u32>> {
    let (tx, mut rx) = mpsc::channel::<(u32, Vec<u8>, Vec<u8>)>(4);
    let (home, project) = (home.to_owned(), project.to_owned());
    let worker = tokio::task::spawn_blocking(move || {
        let mut skipped = None;
        while let Some((index, meta, data)) = rx.blocking_recv() {
            if existing { continue; }
            if !serde_json::from_slice::<Record>(&meta)
                .is_ok_and(|record| install(record, data, &home, &project).is_ok()) {
                skipped.get_or_insert(index);
            }
        }
        skipped
    });
    let mut remaining = BUDGET;
    for index in 0..=MAX_FILES {
        let meta = read_bytes(stream, 32768).await?;
        if meta.is_empty() { break; }
        ensure!(index < MAX_FILES, "Too many Box files.");
        let bytes = read_bytes(stream, remaining.min(8*MIB)).await?;
        remaining -= bytes.len() as u64;
        let _ = tx.send((index as u32, meta, bytes)).await;
    }
    drop(tx);
    Ok(worker.await.unwrap_or(Some(u32::MAX)))
}

pub(super) fn place_env(root: &Path, project: &Path) -> bool {
    fn walk(dir: &Path, root: &Path, project: &Path) -> anyhow::Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(&path, root, project)?;
            } else {
                let name = path.strip_prefix(root)?.to_str().context("Unsupported name.")?.replace('\\',"/");
                let dest = checked(project,&name)?;
                fs::create_dir_all(dest.parent().context("Missing folder.")?)?;
                if !dest.exists() { fs::rename(path,dest)?; }
            }
        }
        Ok(())
    }
    root.exists() && walk(root,root,project).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_rejects_non_skill_targets_and_linked_ancestors() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path();
        let outside = root.join("other");
        let alias = root.join(".agents/skills/alias");
        fs::create_dir_all(alias.parent().unwrap())?;
        fs::create_dir_all(&outside)?;
        fs::write(outside.join("file"),"test")?;
        #[cfg(windows)]
        junction::create(&outside,&alias)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside,&alias)?;
        for target in ["other/file",".agents/skills/../../other/file",".agents/skills/alias/file"] {
            let item = Record {
                global:true, name:".claude/skills/tool".into(), target:Some(target.into()), executable:false,
            };
            assert!(install(item,Vec::new(),root,root).is_err());
        }
        #[cfg(windows)]
        junction::delete(alias)?;
        Ok(())
    }
}
