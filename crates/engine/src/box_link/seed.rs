use super::*;
use super::git::{Login, Settings, command, git, output};
use anyhow::{Context, ensure};
use std::fs;
use serde::{Deserialize, Serialize};

use super::extras::MIB;

pub(super) fn allowed(path: &str) -> bool {
    path.len() <= 4096 && !path.contains(['\\',':','\0']) && path.split('/').all(|c| {
        c.len() <= 255 && !c.chars().any(char::is_control) && !matches!(c, "" | "." | "..") && !c.trim_end_matches([' ','.']).eq_ignore_ascii_case(".git")
    })
}

pub(super) fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return true; }
    }
    meta.is_symlink()
}

pub(super) fn checked(root: &Path, name: &str) -> anyhow::Result<PathBuf> {
    ensure!(allowed(name), "Unsafe Box path.");
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        match path.symlink_metadata() {
            Ok(m) => ensure!(!link(&m), "A Box path crosses a symbolic link."),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

#[derive(Serialize, Deserialize)]
struct Header {
    path: String,
    branch: String,
    head: String,
    settings: Settings,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub hosts: git::Hosts,
    pub missing: bool,
    pub skipped: Vec<String>,
}

impl Outcome {
    pub fn notice(&self) -> Option<String> {
        let mut notices = Vec::new();
        if self.missing {
            notices.push("The Box started without Git sign-in for one or more remotes, so sign in there before pushing.".into());
        }
        if !self.skipped.is_empty() {
            let names = self.skipped.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            let more = if self.skipped.len() > 3 { " and other files" } else { "" };
            notices.push(format!("The Box skipped {names}{more} because they were unavailable, unsafe or too large to copy."));
        }
        (!notices.is_empty()).then(|| notices.join(" "))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Message(&'static str);

const FILENAME: Message = Message("A project filename is too long or unsupported. Rename it before starting the Box.");

pub(super) fn explain(error: anyhow::Error) -> String {
    error.downcast_ref::<Message>().map(|m| m.0)
        .unwrap_or("The project transfer was interrupted. Check the Box connection and free disk space.").into()
}

async fn changes(path: &Path, scratch: &Path, head: &str) -> anyhow::Result<Vec<u8>> {
    let index = scratch.join("index");
    let list = scratch.join("paths");
    let source = git(path, &["rev-parse","--git-path","index"]).await?;
    let tracked = git(path, &["ls-files","-z","--cached"]).await.context(FILENAME)?;
    let names = git(path, &["ls-files","-z","--others","--exclude-standard"]).await.context(FILENAME)?;
    let (project, copy, paths) = (path.to_owned(),index.clone(),list.clone());
    let add = tokio::task::spawn_blocking(move || {
        let mut parents = std::collections::HashSet::new();
        for name in tracked.split_terminator('\0') {
            ensure!(allowed(name), FILENAME);
            if let Some((parent, _)) = name.rsplit_once('/') && parents.insert(parent) {
                checked(&project, parent).context(Message("A project folder is inaccessible or is a link. Choose the original folder."))?;
            }
        }
        fs::copy(project.join(source), copy)?;
        let mut add = Vec::new();
        for name in names.split_terminator('\0') {
            ensure!(allowed(name), FILENAME);
            if checked(&project, name).is_ok_and(|p| p.is_file()) {
                add.extend_from_slice(name.as_bytes());
                add.push(0);
            }
        }
        if !add.is_empty() { fs::write(paths, &add)?; }
        anyhow::Ok(!add.is_empty())
    }).await??;
    if add {
        output(command(path).env("GIT_INDEX_FILE", &index).env("GIT_LITERAL_PATHSPECS","1")
            .args(["add", "--intent-to-add", "--pathspec-file-nul"])
            .arg(format!("--pathspec-from-file={}", list.display()))).await?;
    }
    // Git performs clean conversion (including attributes and autocrlf), and
    // uses the index mode on hosts without executable bits.
    output(command(path).env("GIT_INDEX_FILE", &index)
        .args(["diff", "--binary", "--full-index", "--no-color", "--no-renames", "--no-ext-diff",
               "--no-textconv", "--ignore-submodules=all", "--src-prefix=a/", "--dst-prefix=b/", head, "--"])).await
}

pub(super) async fn send(mux: &Mux, seed: &BoxSeed, home: &Path, login: Option<&dyn Login>) -> anyhow::Result<Outcome> {
    let path = &seed.space_path;
    for dir in [path.to_owned(), path.join(".git")] {
        let meta = dir.symlink_metadata().context(Message("Choose an existing Git project folder."))?;
        ensure!(!link(&meta), Message("The project folder or its Git folder is a link. Choose the original folder."));
    }
    ensure!(git(path, &["rev-parse","--show-prefix"]).await?.is_empty(), Message("Choose the root of the Git project."));
    let current = git(path, &["branch", "--show-current"]).await?;
    let branch = seed.branch.as_deref().filter(|s| !s.is_empty()).unwrap_or(&current);
    let reference = format!("refs/heads/{branch}");
    git(path, &["check-ref-format", &reference]).await.context(Message("Choose a local Git branch."))?;
    let head = git(path, &["rev-parse", "--verify", &reference]).await
        .context(Message("The selected branch is missing or has no commits. Choose another branch."))?;
    let paths = git(path, &["ls-tree","-rz","--name-only",&head]).await.context(FILENAME)?;
    tokio::task::spawn_blocking(move || {
        ensure!(paths.split_terminator('\0').all(allowed), FILENAME);
        anyhow::Ok(())
    }).await??;
    let temp = tempfile::tempdir()?;
    let bundle = temp.path().join("branch.bundle");
    let settings = Settings::collect(path, branch, if seed.carry_logins { login } else { None }).await?;
    crate::rpc::project_git::transfer::bundle_with_defaults(path, branch, &head, &bundle, &settings.defaults).await
        .map_err(|_| Message("Git could not bundle the selected history. Check that the branch has not moved."))?;
    let mut file = tokio::fs::File::open(bundle).await?;
    let size = file.metadata().await?.len();
    ensure!(size <= 512*MIB, Message("The selected Git history exceeds the 512 MiB Box limit."));
    let patch = if seed.carry_changes && branch == current {
        changes(path, temp.path(), &head).await.map_err(|error| {
            if error.downcast_ref::<Message>().is_some() { error }
            else { anyhow::Error::new(Message("Git could not copy local changes. Check the index and file permissions.")) }
        })?
    } else { Vec::new() };
    let mut result = Outcome { hosts: settings.hosts(), missing: settings.missing, skipped: Vec::new() };
    let mut envs = Vec::new();
    if seed.carry_env {
        match git(path, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard",
            "--", ".env", ".env.*", ".dev.vars", "*/.env", "*/.env.*", "*/.dev.vars"]).await {
            Ok(names) => for name in names.split_terminator('\0').filter(|s| extras::env(s)) {
                if let Some((parent, _)) = name.rsplit_once('/') &&
                    git(path, &["check-ignore", "--", parent]).await.is_ok() { continue; }
                envs.push(name.to_owned());
            },
            Err(_) => result.skipped.push("environment files".into()),
        }
    }
    let header = serde_json::to_vec(&Header {
        path: seed.guest_path.clone(), branch: branch.into(), head, settings,
    })?;
    ensure!(header.len() <= (4*MIB) as usize, Message("The Git settings exceed the 4 MiB Box limit."));
    ensure!(patch.len() <= (512*MIB) as usize, Message("Uncommitted changes exceed 512 MiB. Start without local changes."));
    let mut stream = mux.open("seed", false).await?;
    write_bytes(&mut stream, &header).await?;
    stream.write_u64(size).await?;
    tokio::io::copy(&mut file, &mut stream).await?;
    write_bytes(&mut stream, &patch).await?;
    let (skipped, names) = extras::send(&mut stream, home, path, envs).await?;
    result.skipped.extend(skipped);
    stream.shutdown().await?;
    match stream.read_u8().await? {
        1 => {}
        2 => {
            let index = stream.read_u32().await? as usize;
            result.skipped.push(names.get(index).cloned().unwrap_or_else(|| "some personal or environment files".into()));
        }
        3 => anyhow::bail!(Message("The Box already has a different project at this path.")),
        4 => anyhow::bail!(Message("Git could not check out the project in the Box. Check filenames and disk space.")),
        _ => anyhow::bail!(Message("The Box could not install the project. Check its storage and Git configuration.")),
    }
    Ok(result)
}

pub(super) async fn receive(stream: &mut DuplexStream, home: &Path, target: &Path) -> anyhow::Result<(u8, Option<u32>)> {
    let header: Header = serde_json::from_slice(&read_bytes(stream, 4*MIB).await?)?;
    let name = target.file_name().and_then(|s| s.to_str()).context("Invalid Box project.")?;
    ensure!(Path::new(&header.path) == target && target.parent() == Some(home)
        && allowed(name) && !name.starts_with('.'), "Invalid Box destination.");
    let scratch = tempfile::tempdir_in(home)?;
    let bundle = scratch.path().join("branch.bundle");
    let size = stream.read_u64().await?;
    ensure!((1..=512*MIB).contains(&size), "Invalid Git bundle size.");
    let mut file = tokio::fs::File::create(&bundle).await?;
    ensure!(tokio::io::copy(&mut (&mut *stream).take(size), &mut file).await? == size, "Incomplete Box transfer.");
    file.flush().await?;
    drop(file);
    let patch = read_bytes(stream, 512*MIB).await?;
    let marker = ".git/wavex-box-seeded";
    let existing = target.symlink_metadata().is_ok();
    let envs = scratch.path().join("env");
    let skipped = extras::receive(stream, home, &envs, existing).await?;
    if existing {
        return Ok((if checked_marker(target, marker) { 1 } else { 3 }, None));
    }
    let stage = tempfile::tempdir_in(home)?;
    let path = stage.path();
    let bundle = bundle.to_str().context("Invalid bundle path.")?;
    if git(path, &["clone", "--no-recurse-submodules", "--branch", &header.branch, "--", bundle, "."]).await.is_err() {
        return Ok((4,None));
    }
    ensure!(git(path, &["rev-parse","HEAD"]).await? == header.head, "The project branch moved.");
    if !patch.is_empty() {
        let diff = scratch.path().join("changes.patch");
        tokio::fs::write(&diff, patch).await?;
        if output(command(path).args(["apply", "--binary", "--whitespace=nowarn", "--"]).arg(diff)).await.is_err() {
            return Ok((4,None));
        }
    }
    header.settings.install(path, home, &header.branch).await?;
    let target = target.to_owned();
    tokio::task::spawn_blocking(move || {
        let path = stage.path();
        let skipped = skipped.or(extras::place_env(&envs, path).then_some(u32::MAX));
        fs::write(path.join(marker), b"1")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(path, target)?;
        drop(scratch);
        anyhow::Ok((if skipped.is_some() { 2 } else { 1 }, skipped))
    }).await?
}

fn checked_marker(target: &Path, marker: &str) -> bool {
    [target.to_owned(), target.join(".git"), target.join(marker)].iter()
        .all(|p| p.symlink_metadata().is_ok_and(|m| !link(&m))) && target.join(marker).is_file()
}
