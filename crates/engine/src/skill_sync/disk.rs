use super::*;
use std::io::ErrorKind;

pub type Roots = BTreeMap<String, PathBuf>;

pub fn managed(root: &str, name: &str) -> bool {
    root == "claude" && name.eq_ignore_ascii_case("synced")
}

pub fn key<'a>(roots: &Roots, s: &'a str) -> Option<(&'a str, &'a str)> {
    let (root, name) = s.split_once(':')?;
    (roots.contains_key(root) && pack::name(name) && s.len() <= 1024 && !managed(root, name))
        .then_some((root, name))
}

pub fn relevant(root: &str, dir: &Path, paths: &[PathBuf]) -> bool {
    paths.is_empty()
        || paths.iter().any(|p| {
            let name = p
                .strip_prefix(dir)
                .ok()
                .and_then(|p| p.iter().next())
                .and_then(|s| s.to_str());
            name.is_none_or(|s| !managed(root, s))
        })
}

pub fn safe_root(path: &Path) -> bool {
    path.is_absolute()
        && !path.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("plugins") || s == "..")
        })
        && path.ancestors().all(|p| match fs::symlink_metadata(p) {
            Ok(m) => !pack::link(&m),
            Err(e) => e.kind() == ErrorKind::NotFound,
        })
}

pub fn keys(roots: &Roots) -> (BTreeSet<String>, BTreeMap<String, String>) {
    let mut links = BTreeMap::new();
    let mut keys = BTreeSet::new();
    for (root, path) in roots {
        if !safe_root(path) {
            continue;
        }
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !managed(root, &name)
                    && pack::name(&name)
                    && (pack::markdown(&name) || !entry.file_type().is_ok_and(|t| t.is_file()))
                {
                    let key = format!("{root}:{name}");
                    if entry.metadata().is_ok_and(|m| pack::link(&m))
                        && let Some(target) = links::hop(roots, &entry.path())
                    {
                        links.insert(key.clone(), target);
                    }
                    keys.insert(key);
                }
            }
        }
    }
    (keys, links)
}

pub fn inspect(
    roots: &Roots,
    path: &Path,
    modes: &[String],
    cache: &mut Option<pack::Cached>,
) -> Result<Option<pack::Pack>, &'static str> {
    if !safe_root(path.parent().unwrap()) {
        return Err("link");
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err("unreadable"),
        Ok(m) if pack::link(&m) => links::read(roots, path, &m).map(Some),
        Ok(_) => pack::scan(path, modes, cache).map(Some),
    }
}

pub fn prune(trash: &Path) {
    if let Ok(files) = fs::read_dir(trash) {
        for entry in files.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .split('-')
                .next()
                .and_then(|v| v.parse::<i64>().ok())
                .is_some_and(|t| t < now_ms() - KEEP)
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

pub fn install(
    roots: &Roots,
    path: &Path,
    trash: &Path,
    before: Option<&str>,
    modes: &[String],
    data: Option<Vec<u8>>,
) -> anyhow::Result<Vec<String>> {
    let root = path.parent().unwrap();
    anyhow::ensure!(
        safe_root(root),
        "The skill folder is linked or inaccessible."
    );
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix(".wavex-")
        .tempdir_in(root)?;
    let fresh = stage.path().join("new");
    let replacing = data.is_some();
    let next = if let Some(ref data) = data
        && let Some(target) = links::decode(data)?
    {
        links::create(roots, path, &fresh, target)?;
        vec![]
    } else if let Some(data) = data {
        pack::unpack(&data, &fresh, path.file_name().unwrap().to_str().unwrap())
            .map_err(|_| anyhow::anyhow!("The skill archive could not be unpacked."))?
    } else {
        vec![]
    };
    let current = inspect(roots, path, modes, &mut None)
        .map_err(|_| anyhow::anyhow!("The skill is inaccessible."))?;
    anyhow::ensure!(
        current.as_ref().map(|p| p.id.as_str()) == before,
        "The skill changed during download."
    );
    let bin = trash.join(format!("{}-{}", now_ms(), crate::new_id()));
    let old = bin.join(path.file_name().unwrap());
    if current.is_some() {
        fs::create_dir_all(&bin)?;
        fs::rename(path, &old)?;
    }
    if replacing && let Err(e) = fs::rename(&fresh, path) {
        if current.is_some() {
            fs::rename(old, path)?;
        }
        return Err(e.into());
    }
    Ok(next)
}
