//! WSK1, a directory flag, then sorted (u32 path length, UTF-8 path,
//! executable byte, u32 data length, data) records. Integers are little endian.
//! A standalone markdown file has one record with the empty path.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

pub const LIMIT: usize = 16 << 20;
pub const MAX_FILES: usize = 2000;
pub const MAX_PACK: usize = 20 << 20;
type Result<T> = std::result::Result<T, &'static str>;
const READ: &str = "unreadable";

pub fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn link(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}

fn excluded(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".git" | "node_modules" | "__pycache__" | ".venv" | ".ds_store" | ".env"
    ) || lower.starts_with(".env.")
}

fn component(s: &str) -> bool {
    let base = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '\0'])
        && !matches!(base.as_str(), "CON" | "AUX" | "PRN" | "NUL")
        && !(base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit())
        && !excluded(s)
}

pub fn name(s: &str) -> bool {
    !s.starts_with('.') && component(s)
}
pub fn markdown(s: &str) -> bool {
    s.to_ascii_lowercase().ends_with(".md")
}

pub struct Pack {
    pub data: Option<Vec<u8>>,
    pub target: Option<String>,
    pub id: String,
    pub size: usize,
    pub files: usize,
    pub time: i64,
    pub modes: Vec<String>,
}

pub fn modified(m: &fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn walk(dir: &Path, prefix: &str, paths: &mut Vec<String>, time: &mut i64) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|_| READ)? {
        let entry = entry.map_err(|_| READ)?;
        let file = entry.file_name();
        let s = file.to_str().ok_or(READ)?;
        if excluded(s) {
            continue;
        }
        let m = fs::symlink_metadata(entry.path()).map_err(|_| READ)?;
        if link(&m) {
            continue;
        }
        if !component(s) {
            return Err(READ);
        }
        let path = format!("{prefix}{s}");
        if path.len() > 4096 || path.matches('/').count() > 128 {
            return Err(READ);
        }
        *time = (*time).max(modified(&m));
        if m.is_dir() {
            walk(&entry.path(), &format!("{path}/"), paths, time)?;
        } else if m.is_file() {
            if paths.len() >= MAX_FILES {
                return Err("tooManyFiles");
            }
            paths.push(path);
        }
    }
    Ok(())
}

// Only a digest and its inputs' fingerprint survive a scan. The bytes are
// discarded, even for large libraries. Force a fresh read periodically in
// case an editor restored the original timestamps.
#[derive(Clone)]
pub struct Cached {
    fingerprint: [u8; 32],
    id: String,
    checked: std::time::Instant,
}

pub fn read(path: &Path, modes: &[String]) -> Result<Pack> {
    scan(path, modes, &mut None)
}

pub fn scan(path: &Path, _modes: &[String], cache: &mut Option<Cached>) -> Result<Pack> {
    let m = fs::symlink_metadata(path).map_err(|_| READ)?;
    if link(&m) {
        return Err("link");
    }
    let mut time = modified(&m);
    let mut paths = Vec::new();
    if m.is_dir() {
        walk(path, "", &mut paths, &mut time)?;
        paths.sort();
    } else if m.is_file() && markdown(path.file_name().unwrap().to_str().ok_or(READ)?) {
        paths.push(String::new());
    } else {
        return Err(READ);
    }
    let mut hasher = Sha256::new();
    hasher.update([m.is_dir() as u8]);
    let mut size = 0;
    let mut modes = vec![];
    let mut files = vec![];
    let mut stable = true;
    for s in &paths {
        let p = if s.is_empty() {
            path.to_owned()
        } else {
            path.join(s)
        };
        let meta = fs::symlink_metadata(&p).map_err(|_| READ)?;
        if link(&meta) || !meta.is_file() {
            return Err(READ);
        }
        if meta.len() > (LIMIT - size) as u64 {
            return Err("tooLarge");
        }
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode: u32 = if _modes.contains(s) { 0o111 } else { 0 };
        let exec = mode & 0o111 != 0;
        if exec {
            modes.push(s.clone());
        }
        let mtime = meta.modified().map_err(|_| READ)?;
        stable &= mtime.elapsed().is_ok_and(|age| age.as_secs() >= 3);
        hasher.update((s.len() as u32).to_le_bytes());
        hasher.update(s.as_bytes());
        hasher.update(mode.to_le_bytes());
        hasher.update(meta.len().to_le_bytes());
        hasher.update(
            mtime
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_le_bytes(),
        );
        files.push((p, exec, meta.len()));
        size += meta.len() as usize;
    }
    let fingerprint = hasher.finalize().into();
    if stable
        && let Some(old) = cache.as_ref()
        && old.fingerprint == fingerprint
        && old.checked.elapsed().as_secs() < 1800
    {
        return Ok(Pack {
            data: None,
            target: None,
            id: old.id.clone(),
            size,
            files: paths.len(),
            time,
            modes,
        });
    }
    let mut data = b"WSK1".to_vec();
    data.push(m.is_dir() as u8);
    for (s, (p, exec, len)) in paths.iter().zip(files) {
        data.extend((s.len() as u32).to_le_bytes());
        data.extend(s.as_bytes());
        data.push(exec as u8);
        data.extend((len as u32).to_le_bytes());
        if data.len() + len as usize > MAX_PACK {
            return Err("tooLarge");
        }
        let meta = fs::symlink_metadata(&p).map_err(|_| READ)?;
        if link(&meta) || !meta.is_file() {
            return Err(READ);
        }
        let n = fs::File::open(p)
            .and_then(|f| f.take(len + 1).read_to_end(&mut data))
            .map_err(|_| READ)?;
        if n as u64 != len {
            return Err(READ);
        }
    }
    let id = hash(&data);
    *cache = stable.then(|| Cached {
        fingerprint,
        id: id.clone(),
        checked: std::time::Instant::now(),
    });
    Ok(Pack {
        id,
        data: Some(data),
        target: None,
        size,
        files: paths.len(),
        time,
        modes,
    })
}

fn part<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let mut n = [0; 4];
    input.read_exact(&mut n).map_err(|_| READ)?;
    let (a, b) = input
        .split_at_checked(u32::from_le_bytes(n) as usize)
        .ok_or(READ)?;
    *input = b;
    Ok(a)
}

// Only unpack into a fresh private staging directory. Never follow or create links.
pub fn unpack(data: &[u8], dest: &Path, leaf: &str) -> Result<Vec<String>> {
    if data.len() > MAX_PACK {
        return Err("tooLarge");
    }
    let mut input = data.strip_prefix(b"WSK1").ok_or(READ)?;
    let dir = match input.first() {
        Some(1) => true,
        Some(0) if markdown(leaf) => false,
        _ => return Err(READ),
    };
    input = &input[1..];
    if dir {
        fs::create_dir(dest).map_err(|_| READ)?;
    }
    let mut modes = vec![];
    let (mut size, mut count) = (0, 0);
    let mut prev = None;
    while !input.is_empty() {
        let s = std::str::from_utf8(part(&mut input)?).map_err(|_| READ)?;
        if s.len() > 4096
            || s.matches('/').count() > 128
            || prev.is_some_and(|p| p >= s)
            || (if dir {
                !s.split('/').all(component)
            } else {
                !s.is_empty()
            })
        {
            return Err(READ);
        }
        prev = Some(s);
        let exec = match input.first() {
            Some(1) => true,
            Some(0) => false,
            _ => return Err(READ),
        };
        input = &input[1..];
        let body = part(&mut input)?;
        size += body.len();
        count += 1;
        if size > LIMIT || count > MAX_FILES {
            return Err(READ);
        }
        let path = if dir { dest.join(s) } else { dest.to_owned() };
        let write = || -> io::Result<()> {
            fs::create_dir_all(path.parent().unwrap())?;
            let mut file = fs::File::create_new(&path)?;
            file.write_all(body)?;
            #[cfg(unix)]
            if exec {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
            Ok(())
        };
        write().map_err(|_| READ)?;
        if exec {
            modes.push(s.into());
        }
    }
    if !dir && count != 1 {
        return Err(READ);
    }
    Ok(modes)
}
