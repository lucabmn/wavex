//! WSL1 contains one UTF-8 target key. Never serialize host paths or
//! dereference a link to read a skill's files.
use super::{disk::Roots, *};
use std::path::Component;

const MAGIC: &[u8] = b"WSL1";
const INVALID: &str = "Invalid skill link.";

fn normalize(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let path = dunce::simplified(path);
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    return None;
                }
            }
            _ => result.push(part.as_os_str()),
        }
    }
    result.is_absolute().then_some(result)
}

fn same(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        dunce::simplified(a).to_string_lossy().to_lowercase()
            == dunce::simplified(b).to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn root_matches(root: &Path, parent: &Path) -> bool {
    if normalize(root).is_some_and(|p| same(&p, parent)) {
        return true;
    }
    // TEMP and some Windows homes use 8.3 aliases. Expand only the trusted
    // link-free root, never the incoming path or the child it names.
    #[cfg(windows)]
    if root.to_string_lossy().contains('~') && disk::safe_root(root) {
        return fs::canonicalize(root).is_ok_and(|p| same(&p, parent));
    }
    false
}

// Compare a single lexical hop. Canonicalizing here would flatten a chain
// or turn an external link into an apparently valid reference.
pub fn hop(roots: &Roots, path: &Path) -> Option<String> {
    let raw = fs::read_link(path).ok()?;
    let target = normalize(&path.parent()?.join(raw))?;
    let parent = target.parent()?;
    let (id, root) = roots.iter().find(|(_, dir)| root_matches(dir, parent))?;
    if same(&target, path) || !disk::safe_root(root) {
        return None;
    }
    let name = target.file_name()?.to_str()?;
    #[cfg(windows)]
    let actual = fs::read_dir(root).ok().and_then(|list| {
        list.flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .find(|s| s.to_lowercase() == name.to_lowercase())
    });
    #[cfg(windows)]
    let name = actual.as_deref().unwrap_or(name);
    let key = format!("{id}:{name}");
    disk::key(roots, &key)?;
    Some(key)
}

pub fn encode(key: &str) -> Vec<u8> {
    [MAGIC, key.as_bytes()].concat()
}

pub fn read(roots: &Roots, path: &Path, meta: &fs::Metadata) -> Result<pack::Pack, &'static str> {
    let key = hop(roots, path).ok_or("link")?;
    let data = encode(&key);
    Ok(pack::Pack {
        id: pack::hash(&data),
        size: data.len(),
        files: 0,
        time: pack::modified(meta),
        modes: vec![],
        data: Some(data),
        target: Some(key),
    })
}

pub fn decode(bytes: &[u8]) -> anyhow::Result<Option<&str>> {
    if bytes.starts_with(MAGIC) {
        anyhow::ensure!(bytes.len() <= MAGIC.len() + 1024, INVALID);
    }
    bytes
        .strip_prefix(MAGIC)
        .map(std::str::from_utf8)
        .transpose()
        .map_err(|_| anyhow::anyhow!(INVALID))
}

// Check each hop independently, including any existing links on this device.
// Keep the original first hop for installation. None means a missing target.
pub fn resolve(roots: &Roots, source: &Path, key: &str) -> anyhow::Result<Option<PathBuf>> {
    let mut current = key.to_owned();
    let mut first = None;
    let mut seen = vec![source.to_path_buf()];
    for _ in 0..40 {
        let (root, name) = disk::key(roots, &current).ok_or_else(|| anyhow::anyhow!(INVALID))?;
        let dir = &roots[root];
        let path = dir.join(name);
        anyhow::ensure!(
            disk::safe_root(dir) && !seen.iter().any(|p| same(&path, p)),
            INVALID
        );
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        #[cfg(windows)]
        if name.contains('~') {
            // A DOS short name must not alias an excluded entry.
            anyhow::ensure!(
                fs::read_dir(dir)?
                    .flatten()
                    .any(|e| same(Path::new(&e.file_name()), Path::new(name))),
                INVALID
            );
        }
        first.get_or_insert_with(|| path.clone());
        if !pack::link(&meta) {
            anyhow::ensure!(
                meta.is_dir() || (meta.is_file() && pack::markdown(name)),
                INVALID
            );
            return Ok(first);
        }
        current = hop(roots, &path).ok_or_else(|| anyhow::anyhow!(INVALID))?;
        seen.push(path);
    }
    anyhow::bail!(INVALID)
}

pub fn create(roots: &Roots, source: &Path, dest: &Path, key: &str) -> anyhow::Result<()> {
    let target = resolve(roots, source, key)?.ok_or_else(|| anyhow::anyhow!("link"))?;
    #[cfg(windows)]
    if target.is_dir() {
        junction::create(&target, dest)?;
    } else {
        std::os::windows::fs::symlink_file(&target, dest)?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, dest)?;
    Ok(())
}

// The registry hint permits target-first installation even for chains that
// run against alphabetical order. Cycles are rejected by resolve, never followed.
pub fn ordered(mut keys: BTreeSet<String>, dependencies: &BTreeMap<String, String>) -> Vec<String> {
    let mut result = Vec::with_capacity(keys.len());
    while let Some(key) = keys.pop_first() {
        let mut chain = vec![key];
        while let Some(target) = dependencies.get(chain.last().unwrap()) {
            if !keys.remove(target) {
                break;
            }
            chain.push(target.clone());
        }
        result.extend(chain.into_iter().rev());
    }
    result
}
