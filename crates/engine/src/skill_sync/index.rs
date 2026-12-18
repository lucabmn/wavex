use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub saved_at: i64,
    pub device: String,
    pub size: usize,
    pub files: usize,
    pub retired: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub key: String,
    pub current: Option<Version>,
    // Ordering hint only. The downloaded pack is always validated separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub changed_at: i64,
    pub changed_on: String,
    pub versions: Vec<Version>,
}

impl Entry {
    pub fn id(&self) -> Option<&str> {
        self.current.as_ref().map(|v| v.id.as_str())
    }
    pub fn remember(&mut self, version: Option<Version>) {
        if let Some(mut v) = version {
            v.retired = Some(now_ms());
            self.versions.retain(|x| x.id != v.id);
            self.versions.insert(0, v);
        }
        let current = self.current.as_ref();
        self.versions.retain(|x| {
            current.is_none_or(|v| v.id != x.id) && x.retired.is_some_and(|t| t >= now_ms() - KEEP)
        });
        self.versions.truncate(40);
    }
    pub fn all(&self) -> impl Iterator<Item = &Version> {
        self.current.iter().chain(self.versions.iter())
    }
    pub fn valid(&self) -> bool {
        self.changed_on.len() <= 128
            && self.all().all(|v| {
                v.id.len() == 64
                    && v.id.bytes().all(|b| b.is_ascii_hexdigit())
                    && v.device.len() <= 128
            })
    }
}

// Registry IDs are limited to 256 ASCII characters.
pub fn row_id(key: &str) -> String {
    if key.len() <= 256
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.:@-".contains(&c))
    {
        key.into()
    } else {
        format!("sha256:{}", pack::hash(key.as_bytes()))
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Base {
    pub id: Option<String>,
    pub modes: Vec<String>,
    pub missing_since: Option<i64>,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    #[serde(skip)]
    pub cache: BTreeMap<String, pack::Cached>,
    pub disabled: bool,
    pub local: BTreeSet<String>,
    pub bases: BTreeMap<String, Base>,
    pub last: Option<i64>,
}

#[derive(PartialEq, Debug)]
pub enum Plan {
    Same,
    Publish,
    Apply,
    KeepThenApply,
}

pub fn plan(
    base: &Base,
    local: Option<&str>,
    time: i64,
    remote: Option<&Entry>,
    device: &str,
) -> Plan {
    let head = remote.and_then(Entry::id);
    if local == head {
        return Plan::Same;
    }
    let old = base.id.as_deref();
    // Deletions always carry an explicit marker. Absence alone must never erase a folder.
    if remote.is_none() {
        return Plan::Publish;
    }
    if local == old {
        return Plan::Apply;
    }
    // Re-creating a deletion already applied here is a local edit, even
    // when the copied file has an older mtime than the deletion.
    if head == old && (old.is_some() || base.deleted_at == remote.map(|r| r.changed_at)) {
        return Plan::Publish;
    }
    if remote.is_none_or(|r| (time, device) > (r.changed_at, r.changed_on.as_str())) {
        Plan::Publish
    } else if local.is_some() {
        Plan::KeepThenApply
    } else {
        Plan::Apply
    }
}
