use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use wavex_proto::{Chat, ChatConfig, Device, MAX_SIDEBAR_PINS, Session, SidebarPreferences, Space};

use crate::schema::DocError;
use crate::workspace::{DeletedSpace, WorkspaceState};

pub const KIND_DEVICES: &str = "devices";
pub const KIND_SPACES: &str = "spaces";
pub const KIND_CHATS: &str = "chats";
pub const KIND_SESSIONS: &str = "sessions";
pub const KIND_PREFERENCES: &str = "preferences";

pub const SIDEBAR_PINS_STATE_ID: &str = "sidebarPins";
pub const KIND_SIDEBAR_PINS: &str = "sidebarPins";
pub const KIND_REPOSITORY_LOOKS: &str = "repositoryLooks";
mod agents;
mod skills;
pub use agents::{KIND_AGENT_GROUPS, KIND_AGENTS, SaveAgentError};
mod agent_grants;
pub use agent_grants::KIND_AGENT_GRANTS;
mod guest;
pub use guest::{GuestRefusal, MEMBER_CHAT_FIELDS, NEW_MEMBER_CHAT_FIELDS};
mod cloud_agents;
pub use cloud_agents::{CloudAgentChoice, CloudAgentChoices, KIND_CLOUD_AGENTS};
mod op_budget;
mod repository_looks;
mod requests;
pub use requests::{KIND_REQUESTS, WaitingRequest};
mod row_cache;
mod sidebar_pins;
mod sidebar_sections;

pub const REGISTRY_DOC_ID: &str = "registry1";

pub fn encode_hlc(ms: i64, counter: u32, device: &str) -> String {
    format!("{ms:013}-{counter:06}-{device}")
}

fn hlc_newer(a: &str, b: Option<&str>) -> bool {
    match b {
        None => true,
        Some(b) => a > b,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HlcClock {
    last_ms: i64,
    counter: u32,
}

impl HlcClock {
    fn next(&mut self, now_ms: i64, device: &str) -> String {
        if now_ms > self.last_ms {
            self.last_ms = now_ms;
            self.counter = 0;
        } else {
            self.counter += 1;
            if self.counter > 999_999 {
                self.last_ms += 1;
                self.counter = 0;
            }
        }
        encode_hlc(self.last_ms, self.counter, device)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRow {
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub del_hlc: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    #[serde(default)]
    pub clocks: BTreeMap<String, String>,
}

impl RegistryRow {
    fn tombstone(kind: &str, id: &str, hlc: String) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.to_string(),
            seq: 0,
            deleted: true,
            del_hlc: Some(hlc),
            fields: BTreeMap::new(),
            clocks: BTreeMap::new(),
        }
    }

    fn max_clock(&self) -> Option<&str> {
        let mut max = self.del_hlc.as_deref();
        for clock in self.clocks.values() {
            if max.is_none_or(|m| clock.as_str() > m) {
                max = Some(clock);
            }
        }
        max
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpKind {
    Upsert,
    Update,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowOp {
    pub kind: String,
    pub id: String,
    pub op: OpKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<BTreeMap<String, Value>>,
    pub hlc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clocks: Option<BTreeMap<String, String>>,
}

impl RowOp {
    fn clock_for<'a>(&'a self, field: &str) -> &'a str {
        self.clocks
            .as_ref()
            .and_then(|c| c.get(field))
            .map_or(self.hlc.as_str(), String::as_str)
    }
}

pub fn apply_op(row: Option<&RegistryRow>, op: &RowOp) -> (Option<RegistryRow>, bool) {
    if op.op == OpKind::Delete {
        return match row {
            None => (
                Some(RegistryRow::tombstone(&op.kind, &op.id, op.hlc.clone())),
                true,
            ),
            Some(row) => {
                let beats = if row.deleted {
                    hlc_newer(&op.hlc, row.del_hlc.as_deref())
                } else {
                    hlc_newer(&op.hlc, row.max_clock())
                };
                if beats {
                    let mut gone = row.clone();
                    gone.deleted = true;
                    gone.del_hlc = Some(op.hlc.clone());
                    gone.fields.clear();
                    gone.clocks.clear();
                    (Some(gone), true)
                } else {
                    (Some(row.clone()), false)
                }
            }
        };
    }

    let mut base = match row {
        None => {
            if op.op == OpKind::Update {
                return (None, false);
            }
            RegistryRow {
                kind: op.kind.clone(),
                id: op.id.clone(),
                seq: 0,
                deleted: false,
                del_hlc: None,
                fields: BTreeMap::new(),
                clocks: BTreeMap::new(),
            }
        }
        Some(row) if row.deleted => {
            if op.op == OpKind::Update || !hlc_newer(&op.hlc, row.del_hlc.as_deref()) {
                return (Some(row.clone()), false);
            }
            RegistryRow {
                kind: row.kind.clone(),
                id: row.id.clone(),
                seq: row.seq,
                deleted: false,
                del_hlc: row.del_hlc.clone(),
                fields: BTreeMap::new(),
                clocks: BTreeMap::new(),
            }
        }
        Some(row) => row.clone(),
    };

    let mut changed = row.is_none() || (row.is_some_and(|r| r.deleted) && !base.deleted);
    if let Some(set) = &op.set {
        for (key, value) in set {
            let clock = op.clock_for(key);
            if !hlc_newer(clock, base.clocks.get(key).map(String::as_str)) {
                continue;
            }
            if value.is_null() {
                base.fields.remove(key);
            } else {
                base.fields.insert(key.clone(), value.clone());
            }
            base.clocks.insert(key.clone(), clock.to_string());
            changed = true;
        }
    }
    if changed {
        base.deleted = false;
        (Some(base), true)
    } else {
        (Some(base), false)
    }
}

pub fn row_to_seed_op(row: &RegistryRow) -> RowOp {
    if row.deleted {
        return RowOp {
            kind: row.kind.clone(),
            id: row.id.clone(),
            op: OpKind::Delete,
            set: None,
            hlc: row
                .del_hlc
                .clone()
                .unwrap_or_else(|| encode_hlc(0, 0, "seed")),
            clocks: None,
        };
    }
    RowOp {
        kind: row.kind.clone(),
        id: row.id.clone(),
        op: OpKind::Upsert,
        set: Some(
            row.fields
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        ),
        hlc: row
            .max_clock()
            .map(str::to_string)
            .unwrap_or_else(|| encode_hlc(0, 0, "seed")),
        clocks: Some(row.clocks.clone()),
    }
}

pub fn coalesce_ops(a: &RowOp, b: &RowOp) -> Option<RowOp> {
    if a.kind != b.kind || a.id != b.id {
        return None;
    }
    let (op, hlc) = match (a.op, b.op) {
        (OpKind::Delete, _) | (_, OpKind::Delete) => return None,
        (_, OpKind::Update) => (a.op, a.hlc.clone()),
        (OpKind::Upsert, OpKind::Upsert) if b.hlc <= a.hlc || shadows(b, a) => {
            (OpKind::Upsert, a.hlc.clone().max(b.hlc.clone()))
        }
        (OpKind::Update, OpKind::Upsert) if shadows(b, a) => (OpKind::Upsert, b.hlc.clone()),
        _ => return None,
    };
    let mut writes: BTreeMap<String, (Value, String)> = BTreeMap::new();
    for (key, value) in a.set.iter().flatten() {
        writes.insert(key.clone(), (value.clone(), a.clock_for(key).to_string()));
    }
    for (key, value) in b.set.iter().flatten() {
        let clock = b.clock_for(key);
        if writes
            .get(key)
            .is_none_or(|(_, prev)| hlc_newer(clock, Some(prev)))
        {
            writes.insert(key.clone(), (value.clone(), clock.to_string()));
        }
    }
    let mut set = BTreeMap::new();
    let mut clocks = BTreeMap::new();
    for (key, (value, clock)) in writes {
        if clock != hlc {
            clocks.insert(key.clone(), clock);
        }
        set.insert(key, value);
    }
    let merged = RowOp {
        kind: a.kind.clone(),
        id: a.id.clone(),
        op,
        set: Some(set),
        hlc,
        clocks: (!clocks.is_empty()).then_some(clocks),
    };
    fits_op_budget(&merged).then_some(merged)
}

pub const MAX_OP_BYTES: usize = 16 * 1024;

const MAX_OPS_PER_BATCH: usize = 400;

fn fits_op_budget(op: &RowOp) -> bool {
    op_budget::surely_fits(op)
}

fn same_fields(a: &RowOp, b: &RowOp) -> bool {
    let fields = |op: &'_ RowOp| op.set.iter().flatten().map(|(key, _)| key.clone()).collect::<Vec<_>>();
    fields(a) == fields(b)
}

fn session_signal(op: &RowOp) -> (Option<&Value>, Option<&Value>) {
    let field = |name: &str| op.set.as_ref().and_then(|s| s.get(name));
    (field("status"), field("lastCompletedTurn"))
}

fn chat_gates_notifications(op: &RowOp) -> bool {
    op.op != OpKind::Update
        || op.set.as_ref().is_some_and(|s| {
            ["title", "archived", "parentChatId"]
                .iter()
                .any(|k| s.contains_key(*k))
        })
}

fn shadows(b: &RowOp, a: &RowOp) -> bool {
    let b_set = b.set.as_ref();
    a.set.iter().flatten().all(|(key, _)| {
        b_set.is_some_and(|s| s.contains_key(key))
            && hlc_newer(b.clock_for(key), Some(a.clock_for(key)))
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBatch {
    pub batch: String,
    pub ops: Vec<RowOp>,
    #[serde(default, skip_serializing)]
    pub in_flight: bool,
    /// True while the HTTPS fallback holds it ([`RegistryDoc::take_pushable_over_https`]):
    /// the socket's push stops at it instead of going on to the batches
    /// queued after it, so no later write reaches the room before it (an
    /// update overtaking the upsert that creates its row is a no-op there,
    /// and acked).
    #[serde(default, skip_serializing)]
    pub over_https: bool,
    /// The room refused it in a way a retry may yet pass (a field an older
    /// room doesn't know; [`RegistryDoc::hold_batch`]). It is still retried,
    /// but no later batch writing one of its rows is pushed, on either
    /// transport, until it is acked: an update of a row it creates would be
    /// a no-op in the room, and acked, so lost. Persisted, so a restart
    /// doesn't send them together either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateOutcome {
    Delta,
    Replaced,
    Reseeded,
}

const CURRENT_RESYNC_EPOCH: u32 = 1;

/// HTTPS can acknowledge a write before we have the room's copy of its
/// rows. Keep it visible across a failed pull and restart, but never push
/// it again or advance the read cursor past other devices' changes.
#[derive(Clone, Serialize, Deserialize)]
struct AwaitingRows {
    seq: u64,
    ops: Vec<RowOp>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedState {
    v: u32,
    #[serde(default)]
    resync_epoch: u32,
    device_id: String,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    #[serde(default)]
    local_writes: bool,
    /// The member whose view of a team's registry this is
    /// ([`RegistryDoc::guest`]); absent in a registry of one's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guest: Option<String>,
    rows: Vec<RegistryRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    awaiting_rows: Vec<AwaitingRows>,
    pending: Vec<PendingBatch>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedDelta {
    v: u32,
    resync_epoch: u32,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    local_writes: bool,
    rows: Vec<RegistryRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    awaiting_rows: Vec<AwaitingRows>,
    pending: Vec<PendingBatch>,
}

pub struct RegistryDoc {
    device_id: String,
    authoritative: HashMap<String, HashMap<String, RegistryRow>>,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    awaiting_rows: Vec<AwaitingRows>,
    pending: Vec<PendingBatch>,
    local_only: bool,
    local_writes: bool,
    generation: u64,
    cache: std::sync::Mutex<row_cache::RowCache>,
    unsaved: Option<HashSet<(String, String)>>,
    rows_parsed: std::sync::atomic::AtomicU64,
    /// Set where this is a team's registry as one of its members reads it
    /// (`registry/guest.rs`).
    guest: Option<guest::Guest>,
    /// Where writes go instead of the queue while [`Self::unqueued`] runs.
    unqueued: Option<Vec<RowOp>>,
}

impl RegistryDoc {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            authoritative: HashMap::new(),
            server_seq: 0,
            gc_floor: 0,
            clock: HlcClock::default(),
            awaiting_rows: Vec::new(),
            pending: Vec::new(),
            local_only: false,
            local_writes: false,
            generation: 0,
            cache: std::sync::Mutex::new(row_cache::RowCache::default()),
            unsaved: Some(HashSet::new()),
            rows_parsed: std::sync::atomic::AtomicU64::new(0),
            guest: None,
            unqueued: None,
        }
    }

    fn cache_mut(&mut self) -> &mut row_cache::RowCache {
        self.cache.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn touch_row(&mut self, kind: &str, id: &str) {
        self.cache_mut().touch(kind, id);
        if let Some(unsaved) = &mut self.unsaved {
            unsaved.insert((kind.to_owned(), id.to_owned()));
        }
    }

    fn touch_overlay(&mut self, kind: &str, id: &str) {
        self.cache_mut().touch(kind, id);
    }

    fn touch_ops<'a>(&mut self, ops: impl IntoIterator<Item = &'a RowOp>) {
        let keys: Vec<(String, String)> =
            ops.into_iter().map(|op| (op.kind.clone(), op.id.clone())).collect();
        for (kind, id) in keys {
            self.touch_overlay(&kind, &id);
        }
    }

    fn touch_everything(&mut self) {
        self.cache_mut().touch_all();
        self.unsaved = None;
    }

    pub fn kind_version(&self, kind: &str) -> u64 {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .version(kind)
    }

    pub fn rows_parsed(&self) -> u64 {
        self.rows_parsed.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn cursor(&self) -> u64 {
        self.server_seq
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// The queued batches that write the row `kind`/`id`.
    pub fn batches_writing(&self, kind: &str, id: &str) -> HashSet<String> {
        self.pending
            .iter()
            .filter(|batch| batch.ops.iter().any(|op| op.kind == kind && op.id == id))
            .map(|batch| batch.batch.clone())
            .collect()
    }

    pub fn pending_ops_len(&self) -> usize {
        self.pending.iter().map(|b| b.ops.len()).sum()
    }

    pub fn set_local_only(&mut self, local_only: bool) {
        if self.guest.is_some() {
            // A member's view is never the only copy: folding its queue into
            // rows the next state replaces would lose what was queued.
            if local_only {
                tracing::warn!("registry: a member's view of a team's registry is never local-only; left as it is");
            }
            return;
        }
        self.local_only = local_only;
        if local_only {
            for batch in std::mem::take(&mut self.awaiting_rows) {
                for op in &batch.ops {
                    self.fold_op(op);
                }
                self.generation += 1;
            }
            let pending = std::mem::take(&mut self.pending);
            if pending.is_empty() {
                return;
            }
            self.touch_ops(pending.iter().flat_map(|b| &b.ops));
            let ops: usize = pending.iter().map(|b| b.ops.len()).sum();
            tracing::info!(
                batches = pending.len(),
                ops,
                "registry: folded queued writes into the local-only replica"
            );
            self.generation += 1;
            self.local_writes = true;
            for batch in pending {
                for op in &batch.ops {
                    self.fold_op(op);
                }
            }
        } else if self.local_writes {
            self.local_writes = false;
            let seed: Vec<RowOp> = self
                .authoritative
                .values()
                .flat_map(|m| m.values())
                .filter(|row| self.seeds(row))
                .map(row_to_seed_op)
                .collect();
            self.enqueue_ops(seed);
        }
    }

    /// Whether this doc sends `row` back to a room that lost it. A device
    /// of a team's own writes only what it hosts and its own device row
    /// (`teamDeviceOpRefusal` at the edge): another device's chat, session
    /// or row, and the team's agents, groups and grants, are left to whose
    /// they are, also where the room has them no more.
    fn seeds(&self, row: &RegistryRow) -> bool {
        if !self.device_id.starts_with(wavex_proto::TEAM_DEVICE_PREFIX) {
            return true;
        }
        let host = || row.fields.get("deviceId").and_then(Value::as_str);
        match row.kind.as_str() {
            KIND_DEVICES => row.id == self.device_id,
            KIND_CHATS | KIND_SESSIONS | KIND_SPACES => {
                // A row deleted here says no host: it is sent back only as
                // what was this device's, by the chat it names.
                let host = host().or_else(|| {
                    (row.kind == KIND_SESSIONS)
                        .then(|| self.authoritative.get(KIND_CHATS)?.get(&row.id)?.fields.get("deviceId")?.as_str())
                        .flatten()
                });
                host == Some(self.device_id.as_str())
            }
            _ => false,
        }
    }

    fn fold_op(&mut self, op: &RowOp) {
        let row = self.authoritative.get(&op.kind).and_then(|m| m.get(&op.id));
        if let (Some(next), true) = apply_op(row, op) {
            self.put_authoritative(next);
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, DocError> {
        let rows = self
            .authoritative
            .values()
            .flat_map(|m| m.values().cloned())
            .collect();
        let state = PersistedState {
            v: 1,
            resync_epoch: CURRENT_RESYNC_EPOCH,
            device_id: self.device_id.clone(),
            server_seq: self.server_seq,
            gc_floor: self.gc_floor,
            clock: self.clock.clone(),
            local_writes: self.local_writes,
            guest: self.guest.as_ref().map(|guest| guest.member.clone()),
            rows,
            awaiting_rows: self.awaiting_rows.clone(),
            pending: self.pending.clone(),
        };
        Ok(serde_json::to_vec(&state)?)
    }

    pub fn delta_bytes(&self) -> Result<Option<Vec<u8>>, DocError> {
        let Some(unsaved) = &self.unsaved else {
            return Ok(None);
        };
        let rows = unsaved
            .iter()
            .filter_map(|(kind, id)| self.authoritative.get(kind)?.get(id).cloned())
            .collect();
        let delta = PersistedDelta {
            v: 1,
            resync_epoch: CURRENT_RESYNC_EPOCH,
            server_seq: self.server_seq,
            gc_floor: self.gc_floor,
            clock: self.clock.clone(),
            local_writes: self.local_writes,
            rows,
            awaiting_rows: self.awaiting_rows.clone(),
            pending: self.pending.clone(),
        };
        Ok(Some(serde_json::to_vec(&delta)?))
    }

    pub fn mark_saved(&mut self) {
        self.unsaved = Some(HashSet::new());
    }

    pub fn from_saved(
        base: &[u8],
        chain: &[Vec<u8>],
        tail: &[Vec<u8>],
        device_id: &str,
    ) -> Result<(Self, bool), DocError> {
        let (doc, clean) = Self::load_saved(base, chain, tail, device_id)?;
        Ok((doc.kept_as(None)?, clean))
    }

    fn load_saved(
        base: &[u8],
        chain: &[Vec<u8>],
        tail: &[Vec<u8>],
        device_id: &str,
    ) -> Result<(Self, bool), DocError> {
        let state: PersistedState = serde_json::from_slice(base)?;
        let mut doc = Self::from_state(state, device_id)?;
        let mut after_break: Vec<&Vec<u8>> = Vec::new();
        for (i, bytes) in chain.iter().enumerate() {
            match serde_json::from_slice::<PersistedDelta>(bytes) {
                Ok(delta) if delta.v == 1 => doc.apply_delta(delta),
                _ => {
                    tracing::warn!(at = i, deltas = chain.len(), "registry delta did not decode; loading up to the one before it");
                    after_break.extend(&chain[i + 1..]);
                    after_break.push(bytes);
                    break;
                }
            }
        }
        after_break.extend(tail);
        let clean = after_break.is_empty();
        if !clean {
            let mut known: HashSet<String> = doc.pending.iter().map(|b| b.batch.clone()).collect();
            for bytes in after_break {
                if let Ok(delta) = serde_json::from_slice::<PersistedDelta>(bytes) {
                    for batch in delta.pending {
                        if known.insert(batch.batch.clone()) {
                            doc.pending.push(batch);
                        }
                    }
                }
            }
        }
        doc.coalesce_loaded();
        doc.unsaved = Some(HashSet::new());
        Ok((doc, clean))
    }

    fn apply_delta(&mut self, delta: PersistedDelta) {
        self.server_seq = if delta.resync_epoch < CURRENT_RESYNC_EPOCH {
            0
        } else {
            delta.server_seq
        };
        self.gc_floor = delta.gc_floor;
        self.clock = delta.clock;
        self.local_writes = delta.local_writes;
        self.awaiting_rows = delta.awaiting_rows;
        self.pending = delta.pending;
        for row in delta.rows {
            self.put_authoritative(row);
        }
        self.cache_mut().touch_all();
    }

    pub fn from_bytes(bytes: &[u8], device_id: &str) -> Result<Self, DocError> {
        Self::load_bytes(bytes, device_id)?.kept_as(None)
    }

    fn load_bytes(bytes: &[u8], device_id: &str) -> Result<Self, DocError> {
        let state: PersistedState = serde_json::from_slice(bytes)?;
        let mut doc = Self::from_state(state, device_id)?;
        doc.coalesce_loaded();
        Ok(doc)
    }

    fn from_state(state: PersistedState, device_id: &str) -> Result<Self, DocError> {
        if state.v != 1 {
            return Err(DocError::Schema(format!(
                "unknown registry snapshot version {}",
                state.v
            )));
        }
        let mut doc = Self::new(device_id);
        if state.resync_epoch < CURRENT_RESYNC_EPOCH {
            doc.server_seq = 0;
        } else {
            doc.server_seq = state.server_seq;
        }
        doc.gc_floor = state.gc_floor;
        doc.clock = state.clock;
        doc.local_writes = state.local_writes;
        doc.guest = state.guest.map(|member| guest::Guest { member });
        doc.awaiting_rows = state.awaiting_rows;
        doc.pending = state.pending;
        for row in state.rows {
            doc.authoritative
                .entry(row.kind.clone())
                .or_default()
                .insert(row.id.clone(), row);
        }
        Ok(doc)
    }

    fn coalesce_loaded(&mut self) {
        self.fit_never_accepted();
        self.split_oversized_batches();
        let before = self.pending_ops_len();
        if self.coalesce_unsent() > 0 {
            tracing::info!(
                before,
                after = self.pending_ops_len(),
                batches = self.pending.len(),
                "registry: compacted queued writes on load"
            );
        }
    }

    fn fit_never_accepted(&mut self) {
        let mut fitted: Vec<RowOp> = Vec::new();
        for batch in &mut self.pending {
            if !batch.ops.iter().any(|op| op_budget::never_accepted(op).is_some()) {
                continue;
            }
            let mut ops = Vec::with_capacity(batch.ops.len());
            for op in std::mem::take(&mut batch.ops) {
                let Some(bytes) = op_budget::never_accepted(&op) else {
                    ops.push(op);
                    continue;
                };
                tracing::warn!(
                    kind = %op.kind,
                    id = %op.id,
                    bytes,
                    limit = MAX_OP_BYTES,
                    batch = %batch.batch,
                    "registry: fitting a queued write the room refuses as too large"
                );
                fitted.push(op.clone());
                ops.extend(
                    op_budget::fit_op(op)
                        .into_iter()
                        .filter(|piece| op_budget::never_accepted(piece).is_none()),
                );
            }
            batch.ops = ops;
        }
        if fitted.is_empty() {
            return;
        }
        self.pending.retain(|b| !b.ops.is_empty());
        self.touch_ops(&fitted);
        self.generation += 1;
    }

    fn split_oversized_batches(&mut self) {
        if !self
            .pending
            .iter()
            .any(|b| !b.in_flight && op_budget::batch_too_big(&b.ops, MAX_OPS_PER_BATCH))
        {
            return;
        }
        for b in std::mem::take(&mut self.pending) {
            if b.in_flight || !op_budget::batch_too_big(&b.ops, MAX_OPS_PER_BATCH) {
                self.pending.push(b);
                continue;
            }
            let chunks = op_budget::chunk_groups(op_budget::split_pieces(b.ops), MAX_OPS_PER_BATCH);
            tracing::warn!(
                batch = %b.batch,
                into = chunks.len(),
                "registry: splitting a queued batch too big to send"
            );
            for ops in chunks {
                let batch = format!("b-{}", self.next_hlc());
                self.pending.push(PendingBatch {
                    batch,
                    ops,
                    in_flight: false,
                    over_https: false,
                    held: b.held,
                });
            }
        }
        self.generation += 1;
    }

    pub fn reject_batch(&mut self, batch: &str, reason: &str) -> bool {
        let Some(at) = self.pending.iter().position(|b| b.batch == batch) else {
            return false;
        };
        let refused = self.pending.remove(at);
        for op in &refused.ops {
            tracing::warn!(
                kind = %op.kind,
                id = %op.id,
                batch,
                reason,
                "registry: the room refused a queued write for good; dropped"
            );
        }
        self.touch_ops(&refused.ops);
        self.generation += 1;
        true
    }


    pub fn apply_state_since(
        &mut self,
        since: u64,
        seq: u64,
        full: bool,
        gc_floor: u64,
        rows: Vec<RegistryRow>,
    ) -> Option<StateOutcome> {
        if seq >= since && seq < self.server_seq {
            return None;
        }
        Some(self.apply_state(seq, full, gc_floor, rows))
    }

    pub fn apply_state(
        &mut self,
        seq: u64,
        full: bool,
        gc_floor: u64,
        rows: Vec<RegistryRow>,
    ) -> StateOutcome {
        self.generation += 1;
        self.retire_delivered(seq);
        if !full {
            for row in rows {
                self.put_authoritative(row);
            }
            self.server_seq = seq;
            self.gc_floor = gc_floor;
            return StateOutcome::Delta;
        }
        if self.guest.is_some() {
            // What a member reads is what the room sends them: a row that is
            // no longer in it was taken from them, and is nothing of theirs
            // to send back. What they queued is not in these rows and stays.
            self.authoritative = HashMap::new();
            for row in rows {
                self.authoritative
                    .entry(row.kind.clone())
                    .or_default()
                    .insert(row.id.clone(), row);
            }
            self.touch_everything();
            self.server_seq = seq;
            self.gc_floor = gc_floor;
            return StateOutcome::Replaced;
        }
        if seq < self.server_seq {
            let seed: Vec<RowOp> = self
                .authoritative
                .values()
                .flat_map(|m| m.values())
                .filter(|row| self.seeds(row))
                .map(row_to_seed_op)
                .collect();
            for row in rows {
                self.put_authoritative(row);
            }
            self.server_seq = seq;
            self.gc_floor = gc_floor;
            if !seed.is_empty() {
                self.enqueue_ops(seed);
            }
            return StateOutcome::Reseeded;
        }
        let mut incoming: HashMap<String, HashMap<String, RegistryRow>> = HashMap::new();
        for row in rows {
            incoming
                .entry(row.kind.clone())
                .or_default()
                .insert(row.id.clone(), row);
        }
        let mut seed: Vec<RowOp> = Vec::new();
        for (kind, by_id) in &self.authoritative {
            for (id, row) in by_id {
                if !incoming.get(kind).is_some_and(|m| m.contains_key(id)) && self.seeds(row) {
                    seed.push(row_to_seed_op(row));
                }
            }
        }
        self.authoritative = incoming;
        self.touch_everything();
        self.server_seq = seq;
        self.gc_floor = gc_floor;
        if seed.is_empty() {
            StateOutcome::Replaced
        } else {
            self.enqueue_ops(seed);
            StateOutcome::Reseeded
        }
    }

    #[must_use]
    pub fn apply_rows(&mut self, seq: u64, rows: Vec<RegistryRow>) -> bool {
        // A concurrent HTTPS pull can already have passed this broadcast.
        if seq < self.server_seq {
            return true;
        }
        self.generation += 1;
        for row in rows {
            self.put_authoritative(row);
        }
        if seq > self.server_seq + 1 {
            return false;
        }
        if seq > self.server_seq {
            self.server_seq = seq;
            self.retire_delivered(seq);
        }
        true
    }

    fn retire_delivered(&mut self, seq: u64) {
        if self.awaiting_rows.is_empty() {
            return;
        }
        for batch in std::mem::take(&mut self.awaiting_rows) {
            if batch.seq <= seq {
                self.touch_ops(&batch.ops);
            } else {
                self.awaiting_rows.push(batch);
            }
        }
    }

    pub fn ack_batch(&mut self, batch: &str, seq: u64) -> bool {
        self.ack_batch_where(batch, seq, |_| true)
    }

    pub fn ack_batch_where(&mut self, batch: &str, seq: u64, accepted: impl Fn(&RowOp) -> bool) -> bool {
        let Some(at) = self.pending.iter().position(|b| b.batch == batch) else {
            return false;
        };
        let mut acked = self.pending.remove(at);
        self.touch_ops(&acked.ops);
        // The socket delivers rows before the ack. Guest views are always
        // replaced by the room, including when access has been withdrawn.
        if acked.over_https && self.guest.is_none() && seq > self.server_seq {
            acked.ops.retain(|op| {
                matches!(op.kind.as_str(), KIND_CHATS | KIND_AGENTS | KIND_AGENT_GROUPS | "skills") && accepted(op)
            });
            if !acked.ops.is_empty() {
                self.awaiting_rows.push(AwaitingRows { seq, ops: acked.ops });
            }
        }
        self.generation += 1;
        true
    }

    pub fn take_pushable(&mut self) -> Vec<PendingBatch> {
        self.take_for(false)
    }

    /// [`Self::take_pushable`] for the HTTPS fallback: marked as its own,
    /// and up to the first batch the socket still has in flight.
    pub fn take_pushable_over_https(&mut self) -> Vec<PendingBatch> {
        self.take_for(true)
    }

    fn take_for(&mut self, https: bool) -> Vec<PendingBatch> {
        let mut out = Vec::new();
        // The rows of held batches ([`PendingBatch::held`]) and of the
        // batches waiting on them: a later batch writing one waits too.
        let mut waiting: HashSet<(String, String)> = HashSet::new();
        for batch in &mut self.pending {
            let waits = !waiting.is_empty()
                && batch
                    .ops
                    .iter()
                    .any(|op| waiting.contains(&(op.kind.clone(), op.id.clone())));
            if batch.held || waits {
                waiting.extend(batch.ops.iter().map(|op| (op.kind.clone(), op.id.clone())));
            }
            if batch.in_flight {
                if batch.over_https != https {
                    break;
                }
                continue;
            }
            if waits {
                continue;
            }
            batch.in_flight = true;
            batch.over_https = https;
            out.push(batch.clone());
        }
        out
    }

    pub fn mark_disconnected(&mut self) {
        for batch in &mut self.pending {
            if !batch.over_https {
                batch.in_flight = false;
            }
        }
    }

    /// The HTTPS fallback is done with what it took: whatever it didn't
    /// retire becomes pushable again, on either transport.
    pub fn release_https(&mut self) {
        for batch in &mut self.pending {
            if batch.over_https {
                batch.in_flight = false;
                batch.over_https = false;
            }
        }
    }

    /// The room refused `batch` without saying it is for good: keep it for a
    /// retry, and hold back the later writes to its rows until it is acked
    /// ([`PendingBatch::held`]). Returns whether it was pending.
    pub fn hold_batch(&mut self, batch: &str) -> bool {
        let Some(b) = self.pending.iter_mut().find(|b| b.batch == batch) else {
            return false;
        };
        if !b.held {
            b.held = true;
            self.generation += 1;
        }
        true
    }

    /// Whether `batch` is pending and held ([`Self::hold_batch`]): its ack
    /// frees the writes waiting on it.
    pub fn is_held(&self, batch: &str) -> bool {
        self.pending.iter().any(|b| b.batch == batch && b.held)
    }

    fn put_authoritative(&mut self, row: RegistryRow) {
        self.touch_row(&row.kind, &row.id);
        self.authoritative
            .entry(row.kind.clone())
            .or_default()
            .insert(row.id.clone(), row);
    }

    fn now_ms() -> i64 {
        Utc::now().timestamp_millis()
    }

    fn next_hlc(&mut self) -> String {
        let device = self.device_id.clone();
        self.clock.next(Self::now_ms(), &device)
    }

    fn enqueue_ops(&mut self, ops: Vec<RowOp>) {
        if ops.is_empty() {
            return;
        }
        self.touch_ops(&ops);
        if self.local_only {
            self.generation += 1;
            self.local_writes = true;
            for op in &ops {
                self.fold_op(op);
            }
            return;
        }
        let groups: Vec<Vec<RowOp>> = ops.into_iter().map(op_budget::fit_op).collect();
        self.generation += 1;
        for ops in op_budget::chunk_groups(groups, MAX_OPS_PER_BATCH) {
            let batch = format!("b-{}", self.next_hlc());
            self.pending.push(PendingBatch {
                batch,
                ops,
                in_flight: false,
                over_https: false,
                held: false,
            });
        }
        self.coalesce_unsent();
    }

    fn coalesce_unsent(&mut self) -> usize {
        let start = self
            .pending
            .iter()
            .rposition(|b| b.in_flight)
            .map_or(0, |i| i + 1);
        if self.pending.len().saturating_sub(start) < 2 {
            return 0;
        }
        let tail_ops: Vec<RowOp> = self.pending[start..]
            .iter()
            .flat_map(|b| b.ops.iter().cloned())
            .collect();
        let mut tail: Vec<(String, Vec<Option<RowOp>>, bool, bool)> = self
            .pending
            .split_off(start)
            .into_iter()
            .map(|b| (b.batch, b.ops.into_iter().map(Some).collect(), false, b.held))
            .collect();
        let mut last: HashMap<(String, String), ((usize, usize), bool)> = HashMap::new();
        let mut gating_chat: HashMap<String, (usize, usize)> = HashMap::new();
        // The room judges a member's write whole: folded into one, a field it
        // refuses them (how far they read) would take down the one it takes
        // (putting the chat away). Only writes of the same fields fold.
        let guest = self.guest.is_some();
        let mut folded = 0;
        for bi in 0..tail.len() {
            for oi in 0..tail[bi].1.len() {
                let Some(op) = tail[bi].1[oi].as_ref() else {
                    continue;
                };
                let here = (bi, oi);
                let key = (op.kind.clone(), op.id.clone());
                // The team room derives a child's owner from its parent at
                // insertion. Folding a later rename into the parent's upsert
                // must never move that upsert behind this child.
                if op.kind == KIND_CHATS
                    && let Some(parent) = op.set.as_ref().and_then(|s| s.get("parentChatId")).and_then(Value::as_str)
                {
                    last.remove(&(KIND_CHATS.to_owned(), parent.to_owned()));
                }
                let prev = last
                    .get(&key)
                    .and_then(|&(at, head)| Some((at, head, tail[at.0].1[at.1].as_ref()?)));
                let session = op.kind == KIND_SESSIONS;
                let head = session
                    && prev.is_none_or(|(_, _, p)| {
                        p.op == OpKind::Delete || session_signal(p) != session_signal(op)
                    });
                let merged = prev.and_then(|(at, prev_head, prev_op)| {
                    // A held batch keeps its op and id (it is what waits on
                    // the room), so nothing merges into or out of it.
                    let single = tail[bi].1.len() == 1
                        && tail[at.0].1.len() == 1
                        && !tail[bi].3
                        && !tail[at.0].3;
                    let may_move = if session {
                        !head && !prev_head && !gating_chat.get(&op.id).is_some_and(|&c| c > at)
                    } else if op.kind == KIND_CHATS && chat_gates_notifications(prev_op) {
                        !last
                            .get(&(KIND_SESSIONS.to_string(), op.id.clone()))
                            .is_some_and(|&(s, _)| s > at)
                    } else {
                        true
                    };
                    (single && may_move && (!guest || same_fields(prev_op, op)))
                        .then(|| coalesce_ops(prev_op, op))
                        .flatten()
                        .map(|merged| (at, merged))
                });
                if let Some((at, merged)) = merged {
                    tail[at.0].1[at.1] = None;
                    tail[bi].1[oi] = Some(merged);
                    tail[bi].2 = true;
                    folded += 1;
                }
                let op = tail[bi].1[oi].as_ref().expect("op stays live");
                if op.kind == KIND_CHATS && chat_gates_notifications(op) {
                    gating_chat.insert(op.id.clone(), here);
                }
                last.insert(key, (here, head));
            }
        }
        if folded == 0 {
            self.pending
                .extend(tail.into_iter().map(|(batch, ops, _, held)| PendingBatch {
                    batch,
                    ops: ops.into_iter().flatten().collect(),
                    in_flight: false,
                    over_https: false,
                    held,
                }));
            return 0;
        }
        for (batch, ops, gained, held) in tail {
            let ops: Vec<RowOp> = ops.into_iter().flatten().collect();
            if ops.is_empty() {
                continue;
            }
            let batch = if gained {
                format!("b-{}", self.next_hlc())
            } else {
                batch
            };
            self.pending.push(PendingBatch {
                batch,
                ops,
                in_flight: false,
                over_https: false,
                held,
            });
        }
        self.touch_ops(&tail_ops);
        self.generation += 1;
        folded
    }

    /// Queues writes a caller asked for. Unlike [`Self::enqueue_ops`],
    /// which also carries what the doc itself re-sends, this is where a
    /// member's doc refuses what is not a member's to write, and where
    /// [`Self::unqueued`] takes the writes for itself.
    fn enqueue_checked(&mut self, ops: Vec<RowOp>) -> Result<(), DocError> {
        if let Some(taken) = &mut self.unqueued {
            taken.extend(ops);
            return Ok(());
        }
        if let Some(guest) = &self.guest {
            for op in &ops {
                if let Some(refusal) = self.member_op_refusal(&guest.member, op) {
                    return Err(refusal.into());
                }
            }
        }
        self.enqueue_ops(ops);
        Ok(())
    }

    fn write(
        &mut self,
        kind: &str,
        id: &str,
        op: OpKind,
        set: BTreeMap<String, Value>,
    ) -> Result<(), DocError> {
        let hlc = self.next_hlc();
        self.enqueue_checked(vec![RowOp {
            kind: kind.to_string(),
            id: id.to_string(),
            op,
            set: Some(set),
            hlc,
            clocks: None,
        }])
    }

    fn update_changed(
        &mut self,
        kind: &str,
        id: &str,
        set: BTreeMap<String, Value>,
        same: impl Fn(&str, &Value, &Value) -> bool,
    ) -> Result<(), DocError> {
        let current = self.overlay_row(kind, id);
        let set: BTreeMap<String, Value> = set
            .into_iter()
            .filter(|(key, value)| {
                let now = current
                    .as_ref()
                    .and_then(|row| row.fields.get(key))
                    .unwrap_or(&Value::Null);
                !same(key, now, value)
            })
            .collect();
        if !set.is_empty() {
            self.write(kind, id, OpKind::Update, set)?;
        }
        Ok(())
    }

    fn delete_row_ops(&mut self, keys: &[(&str, &str)]) -> Result<(), DocError> {
        let hlc = self.next_hlc();
        let ops = keys
            .iter()
            .map(|(kind, id)| RowOp {
                kind: (*kind).to_string(),
                id: (*id).to_string(),
                op: OpKind::Delete,
                set: None,
                hlc: hlc.clone(),
                clocks: None,
            })
            .collect();
        self.enqueue_checked(ops)
    }

    /// For the few writes whose signature has no error to give: says a
    /// refusal loudly, and answers whether the write was made. Only a
    /// member's doc refuses ([`Self::enqueue_checked`]), and a member has
    /// a write of its own for each thing it may say (`registry/guest.rs`).
    fn written(&self, result: Result<(), DocError>, what: &'static str) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(%error, what, "registry: a write that is not this doc's to make was dropped");
                false
            }
        }
    }

    fn pending_ops(&self) -> impl Iterator<Item = &RowOp> {
        self.awaiting_rows.iter().flat_map(|b| &b.ops).chain(self.pending.iter().flat_map(|b| &b.ops))
    }

    fn overlay_row_or_tombstone(&self, kind: &str, id: &str) -> Option<RegistryRow> {
        replay_row(
            self.authoritative.get(kind).and_then(|m| m.get(id)),
            self.pending_ops()
                .filter(|op| op.kind == kind && op.id == id),
        )
    }

    fn overlay_row(&self, kind: &str, id: &str) -> Option<RegistryRow> {
        overlay(
            self.authoritative.get(kind).and_then(|m| m.get(id)),
            self.pending_ops()
                .filter(|op| op.kind == kind && op.id == id),
        )
    }

    fn overlay_rows(&self, kind: &str) -> Vec<RegistryRow> {
        let authoritative = self.authoritative.get(kind);
        let mut ids: Vec<&str> = authoritative
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let mut ops: HashMap<&str, Vec<&RowOp>> = HashMap::new();
        for op in self.pending_ops().filter(|op| op.kind == kind) {
            let row_ops = ops.entry(op.id.as_str()).or_default();
            if row_ops.is_empty() && !authoritative.is_some_and(|m| m.contains_key(&op.id)) {
                ids.push(&op.id);
            }
            row_ops.push(op);
        }
        ids.into_iter()
            .filter_map(|id| {
                overlay(
                    authoritative.and_then(|m| m.get(id)),
                    ops.get(id).into_iter().flatten().copied(),
                )
            })
            .collect()
    }

    fn parse_row<R: serde::de::DeserializeOwned, T>(
        &self,
        kind: &str,
        row: &RegistryRow,
        convert: fn(R) -> T,
    ) -> Option<T> {
        self.rows_parsed
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let value = Value::Object(row.fields.clone().into_iter().collect());
        match serde_json::from_value::<R>(value) {
            Ok(parsed) => Some(convert(parsed)),
            Err(err) => {
                tracing::warn!(kind, row = %row.id, error = %err, "skipping malformed registry row");
                None
            }
        }
    }

    fn read_cached<R, T>(&self, kind: &str, convert: fn(R) -> T) -> Vec<T>
    where
        R: serde::de::DeserializeOwned + 'static,
        T: Clone + Send + std::fmt::Debug + 'static,
    {
        let values = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .read(
                kind,
                std::any::TypeId::of::<(R, T)>(),
                || {
                    self.overlay_rows(kind)
                        .iter()
                        .filter_map(|row| {
                            self.parse_row(kind, row, convert).map(|v| (row.id.clone(), v))
                        })
                        .collect()
                },
                |id| {
                    self.overlay_row(kind, id)
                        .and_then(|row| self.parse_row(kind, &row, convert))
                },
            );
        #[cfg(test)]
        {
            let mut fresh: Vec<String> = self
                .overlay_rows(kind)
                .iter()
                .filter_map(|row| {
                    let value = Value::Object(row.fields.clone().into_iter().collect());
                    serde_json::from_value::<R>(value)
                        .ok()
                        .map(|parsed| format!("{:?}", convert(parsed)))
                })
                .collect();
            let mut cached: Vec<String> = values.iter().map(|v| format!("{v:?}")).collect();
            fresh.sort();
            cached.sort();
            assert!(
                fresh == cached,
                "registry read cache for {kind} is stale: a mutation didn't record its rows"
            );
        }
        values
    }

    fn row_exists(&self, kind: &str, id: &str) -> bool {
        self.overlay_row(kind, id).is_some()
    }

    pub fn upsert_device(&mut self, device: &Device) -> Result<(), DocError> {
        let set = fields([
            ("id", json!(device.id)),
            ("name", json!(device.name)),
            ("platform", json!(device.platform)),
            ("lastSeenAt", opt_ms(device.last_seen_at)),
            ("createdAt", opt_ms(device.created_at)),
            ("version", opt_str(device.version.as_deref())),
            (
                "cursorSdkVersion",
                opt_str(device.cursor_sdk_version.as_deref()),
            ),
            ("cursorSdkEngineVersion", opt_str(device.version.as_deref())),
            ("capabilities", json!(device.capabilities)),
        ]);
        self.write(KIND_DEVICES, &device.id.clone(), OpKind::Upsert, set)?;
        Ok(())
    }

    pub fn rename_device(&mut self, device_id: &str, name: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.write(
            KIND_DEVICES,
            device_id,
            OpKind::Update,
            fields([("name", json!(name))]),
        )?;
        Ok(true)
    }

    /// How readily the computer is given new agents. The person's word on
    /// it, so a device's own row (`upsert_device`) never carries it.
    pub fn set_device_placement(
        &mut self,
        device_id: &str,
        placement: wavex_proto::DevicePlacement,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        let value = if placement.is_normal() { Value::Null } else { json!(placement) };
        self.write(KIND_DEVICES, device_id, OpKind::Update, fields([("placement", value)]))?;
        Ok(true)
    }

    pub fn delete_device(&mut self, device_id: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.delete_row_ops(&[(KIND_DEVICES, device_id)])?;
        Ok(true)
    }

    pub fn set_device_last_seen(
        &mut self,
        device_id: &str,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.write(
            KIND_DEVICES,
            device_id,
            OpKind::Update,
            fields([("lastSeenAt", json!(at.timestamp_millis()))]),
        )?;
        Ok(true)
    }

    pub fn device_deleted(&self, id: &str) -> bool {
        self.overlay_row_or_tombstone(KIND_DEVICES, id)
            .is_some_and(|r| r.deleted)
    }

    /// The computer each sandbox machine's row says it runs on
    /// (`parentDeviceId`), by the machine's id. `Device` doesn't carry it:
    /// only a device list that nests sandboxes reads it.
    pub fn device_parents(&self) -> HashMap<String, String> {
        self.overlay_rows(KIND_DEVICES)
            .into_iter()
            .filter_map(|row| {
                let parent = row.fields.get("parentDeviceId")?.as_str()?.trim().to_owned();
                (!parent.is_empty()).then_some((row.id, parent))
            })
            .collect()
    }

    pub fn chat_deleted(&self, chat_id: &str) -> bool {
        self.overlay_row_or_tombstone(KIND_CHATS, chat_id)
            .is_some_and(|r| r.deleted)
    }

    pub fn read_devices(&self) -> Result<Vec<Device>, DocError> {
        let mut devices: Vec<Device> = self
            .read_cached::<crate::workspace::RawDevice, Device>(KIND_DEVICES, Device::from);
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(devices)
    }

    pub fn upsert_space(&mut self, space: &Space) -> Result<(), DocError> {
        let set = fields([
            ("id", json!(space.id)),
            ("deviceId", json!(space.device_id)),
            ("path", json!(space.path)),
            ("name", opt_str(space.name.as_deref())),
            ("gitDetected", json!(space.git_detected)),
            ("gitCheckedAt", opt_ms(space.git_checked_at)),
            ("checkoutId", opt_str(space.checkout_id.as_deref())),
            ("repositoryId", opt_str(space.repository_id.as_deref())),
            ("githubRepo", opt_str(space.github_repo.as_deref())),
            ("createdAt", json!(space.created_at.timestamp_millis())),
        ]);
        let mut set = set;
        if let Some(icon) = &space.icon {
            set.insert("icon".into(), json!(icon));
        }
        self.write(KIND_SPACES, &space.id.clone(), OpKind::Upsert, set)?;
        Ok(())
    }

    pub fn space(&self, space_id: &str) -> Result<Option<Space>, DocError> {
        Ok(self.space_with_look(space_id))
    }

    pub fn read_spaces(&self) -> Result<Vec<Space>, DocError> {
        Ok(self.spaces_with_looks())
    }

    pub fn rename_space(&mut self, space_id: &str, name: Option<&str>) -> Result<bool, DocError> {
        self.write_look_field(space_id, "name", opt_str(name))
    }

    pub fn set_space_icon(&mut self, space_id: &str, icon: Option<&wavex_proto::SpaceIcon>) -> Result<bool, DocError> {
        let value = icon.map_or(Value::Null, |icon| json!(icon));
        self.write_look_field(space_id, "icon", value)
    }

    pub fn set_space_git(
        &mut self,
        space_id: &str,
        detected: bool,
        checkout_id: Option<&str>,
        repository_id: Option<&str>,
        github_repo: Option<&str>,
        checked_at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_SPACES, space_id) {
            return Ok(false);
        }
        self.write(
            KIND_SPACES,
            space_id,
            OpKind::Update,
            fields([
                ("gitDetected", json!(detected)),
                ("checkoutId", opt_str(checkout_id)),
                ("repositoryId", opt_str(repository_id)),
                ("githubRepo", opt_str(github_repo)),
                ("gitCheckedAt", json!(checked_at.timestamp_millis())),
            ]),
        )?;
        Ok(true)
    }

    pub fn delete_space(&mut self, space_id: &str) -> Result<DeletedSpace, DocError> {
        let existed = self.row_exists(KIND_SPACES, space_id);
        let chat_ids: Vec<String> = self
            .read_chats()?
            .into_iter()
            .filter(|c| c.space_id.as_deref() == Some(space_id))
            .map(|c| c.id)
            .collect();
        let mut keys: Vec<(&str, &str)> = Vec::with_capacity(chat_ids.len() * 2 + 1);
        for chat_id in &chat_ids {
            keys.push((KIND_CHATS, chat_id));
            keys.push((KIND_SESSIONS, chat_id));
        }
        keys.push((KIND_SPACES, space_id));
        self.delete_row_ops(&keys)?;
        Ok(DeletedSpace { existed, chat_ids })
    }

    pub fn upsert_chat(&mut self, chat: &Chat) -> Result<(), DocError> {
        if self.guest.is_some() {
            return self.upsert_member_chat(chat);
        }
        let config = match &chat.config {
            Some(config) => serde_json::to_value(config)?,
            None => Value::Null,
        };
        let set = fields([
            ("id", json!(chat.id)),
            ("deviceId", json!(chat.device_id)),
            ("title", opt_str(chat.title.as_deref())),
            ("archived", json!(chat.archived)),
            ("cwd", opt_str(chat.cwd.as_deref())),
            ("branch", opt_str(chat.branch.as_deref())),
            ("checkoutId", opt_str(chat.checkout_id.as_deref())),
            (
                "sourceContext",
                chat.source_context
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()?
                    .unwrap_or(Value::Null),
            ),
            ("config", config),
            (
                "lastMessagePreview",
                opt_str(chat.last_message_preview.as_deref()),
            ),
            ("lastMessageAt", opt_ms(chat.last_message_at)),
            ("createdAt", json!(chat.created_at.timestamp_millis())),
            (
                "harnessSessionId",
                opt_str(chat.harness_session_id.as_deref()),
            ),
            (
                "harnessSessionCwd",
                opt_str(chat.harness_session_cwd.as_deref()),
            ),
            (
                "harnessSessionHarness",
                opt_str(chat.harness_session_harness.as_deref()),
            ),
            ("spaceId", opt_str(chat.space_id.as_deref())),
            ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
            ("lastSeenAt", opt_ms(chat.last_seen_at)),
            (
                "roomGen",
                chat.room_gen.map(|g| json!(g)).unwrap_or(Value::Null),
            ),
            ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
            ("childKind", opt_str(chat.child_kind.map(wavex_proto::ChildKind::as_str))),
        ]);
        self.write(KIND_CHATS, &chat.id.clone(), OpKind::Upsert, set)?;
        Ok(())
    }

    pub fn claim_chat(
        &mut self,
        chat_id: &str,
        cwd: Option<&str>,
        space_id: Option<&str>,
        created_at: DateTime<Utc>,
    ) {
        let mut set = fields([
            ("id", json!(chat_id)),
            ("deviceId", json!(self.device_id())),
            ("createdAt", json!(created_at.timestamp_millis())),
        ]);
        if let Some(cwd) = cwd {
            set.insert("cwd".into(), json!(cwd));
        }
        if let Some(space_id) = space_id {
            set.insert("spaceId".into(), json!(space_id));
        }
        let claimed = self.write(KIND_CHATS, chat_id, OpKind::Upsert, set);
        self.written(claimed, "claim_chat");
    }

    pub fn set_chat_seen(&mut self, chat_id: &str, at: DateTime<Utc>) -> Result<bool, DocError> {
        let Some(row) = self.overlay_row(KIND_CHATS, chat_id) else {
            return Ok(false);
        };
        let current = row.fields.get("lastSeenAt").and_then(Value::as_i64);
        if current.is_some_and(|ms| ms >= at.timestamp_millis()) {
            return Ok(true);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("lastSeenAt", json!(at.timestamp_millis()))]),
        )?;
        Ok(true)
    }

    pub fn set_chat_sleep(
        &mut self,
        chat_id: &str,
        until: Option<DateTime<Utc>>,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([
                ("sleepUntil", json!(until.map(|t| t.timestamp_millis()))),
                ("sleptAt", json!(until.map(|_| at.timestamp_millis()))),
                ("sleepWokeAt", Value::Null),
            ]),
        )?;
        Ok(true)
    }

    pub fn wake_chat(&mut self, chat_id: &str, at: DateTime<Utc>) -> Result<bool, DocError> {
        let Some(sleep) = self.chat(chat_id)?.and_then(|c| c.sleep) else {
            return Ok(false);
        };
        if sleep.woke_at.is_some() || sleep.until <= at {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("sleepWokeAt", json!(at.timestamp_millis()))]),
        )?;
        Ok(true)
    }

    pub fn chat(&self, chat_id: &str) -> Result<Option<Chat>, DocError> {
        Ok(self
            .overlay_row(KIND_CHATS, chat_id)
            .and_then(|row| row_to::<crate::workspace::RawChat>(&row))
            .map(Chat::from))
    }

    /// The name the edge wrote beside a team chat's member (`memberName`),
    /// when it wrote one. Read only: like `memberId`, it is the edge's to say.
    pub fn chat_member_name(&self, chat_id: &str) -> Option<String> {
        let row = self.overlay_row(KIND_CHATS, chat_id)?;
        row.fields.get("memberName")?.as_str().map(str::to_owned)
    }

    pub fn chat_parent_recorded(&self, chat_id: &str) -> bool {
        self.overlay_row(KIND_CHATS, chat_id)
            .is_some_and(|row| row.clocks.contains_key("parentChatId"))
    }

    pub fn read_chats(&self) -> Result<Vec<Chat>, DocError> {
        let mut chats: Vec<Chat> = self
            .read_cached::<crate::workspace::RawChat, Chat>(KIND_CHATS, Chat::from);
        chats.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(chats)
    }

    pub fn rename_chat(&mut self, chat_id: &str, title: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("title", json!(title))]),
        )?;
        Ok(true)
    }

    pub fn set_chat_archived(&mut self, chat_id: &str, archived: bool) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("archived", json!(archived))]),
        )?;
        Ok(true)
    }

    pub fn set_chat_activity(
        &mut self,
        chat_id: &str,
        last_message_at: Option<i64>,
        created_at: Option<i64>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        let mut set = BTreeMap::new();
        if let Some(ms) = last_message_at {
            set.insert("lastMessageAt".to_string(), json!(ms));
        }
        if let Some(ms) = created_at {
            set.insert("createdAt".to_string(), json!(ms));
        }
        if !set.is_empty() {
            self.write(KIND_CHATS, chat_id, OpKind::Update, set)?;
        }
        Ok(true)
    }

    /// Publish routing and its checkout in one registry operation. Leave
    /// concurrently edited settings, title, read markers and project intact.
    pub fn move_chat(&mut self, chat_id: &str, from: &str, to: &str, cwd: &str,
                     branch: &str, checkout: &str) -> Result<bool, DocError> {
        let Some(chat) = self.chat(chat_id)? else { return Ok(false); };
        if chat.device_id == to {
            return Ok(chat.cwd.as_deref() == Some(cwd) && chat.checkout_id.as_deref() == Some(checkout));
        }
        if chat.device_id != from || chat.agent_id.is_some() || chat.member_id.is_some() || self.guest.is_some() {
            return Ok(false);
        }
        self.write(KIND_CHATS, chat_id, OpKind::Update, fields([
            ("deviceId", json!(to)), ("cwd", json!(cwd)), ("branch", json!(branch)),
            ("checkoutId", json!(checkout)), ("sourceContext", Value::Null),
            ("harnessSessionId", json!("")), ("harnessSessionCwd", json!(cwd)),
            ("harnessSessionHarness", Value::Null),
        ]))?;
        Ok(true)
    }

    pub fn set_chat_host(&mut self, chat_id: &str, device_id: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("deviceId", json!(device_id))]),
        )?;
        Ok(true)
    }

    pub fn set_chat_room_gen(&mut self, chat_id: &str, room_gen: u32) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("roomGen", json!(room_gen))]),
            same_value,
        )?;
        Ok(true)
    }

    pub fn set_chat_branch(&mut self, chat_id: &str, branch: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("branch", json!(branch))]),
            same_value,
        )?;
        Ok(true)
    }

    pub fn set_chat_source_context(
        &mut self,
        chat_id: &str,
        context: &wavex_proto::ConversationSourceContext,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([
                ("sourceContext", serde_json::to_value(context)?),
                ("branch", json!(context.branch)),
                ("checkoutId", json!(context.checkout_id)),
            ]),
            |key, now, next| {
                if key != "sourceContext" {
                    return now == next;
                }
                let observed = |value: &Value| {
                    let mut value = value.clone();
                    if let Some(map) = value.as_object_mut() {
                        map.remove("observedAt");
                    }
                    value
                };
                observed(now) == observed(next)
            },
        )?;
        Ok(true)
    }

    pub fn set_chat_cwd(&mut self, chat_id: &str, cwd: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(KIND_CHATS, chat_id, fields([("cwd", json!(cwd))]), same_value)?;
        Ok(true)
    }

    pub fn set_chat_checkout(
        &mut self,
        chat_id: &str,
        checkout_id: &str,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("checkoutId", json!(checkout_id))]),
            same_value,
        )?;
        Ok(true)
    }

    pub fn set_chat_config(
        &mut self,
        chat_id: &str,
        config: &ChatConfig,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        let value = serde_json::to_value(config)?;
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("config", value)]),
        )?;
        Ok(true)
    }

    pub fn set_chat_harness_session(
        &mut self,
        chat_id: &str,
        session_id: &str,
        cwd: &str,
        harness: Option<&str>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([
                ("harnessSessionId", json!(session_id)),
                ("harnessSessionCwd", json!(cwd)),
                ("harnessSessionHarness", opt_str(harness)),
            ]),
            same_value,
        )?;
        Ok(true)
    }

    pub fn set_chat_last_message(
        &mut self,
        chat_id: &str,
        preview: &str,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([
                ("lastMessagePreview", json!(preview)),
                ("lastMessageAt", json!(at.timestamp_millis())),
            ]),
        )?;
        Ok(true)
    }

    pub fn delete_chat(&mut self, chat_id: &str) -> Result<bool, DocError> {
        let existed = self.row_exists(KIND_CHATS, chat_id);
        if self.guest.is_some() {
            // A member deletes the chat's row and no more: its session is
            // the hosting device's to write.
            if existed {
                self.delete_row_ops(&[(KIND_CHATS, chat_id)])?;
            }
            return Ok(existed);
        }
        // A chat this device hosts has a session only where this device
        // wrote one: none here is none at all, and a team's room refuses a
        // device's delete of a row that isn't there (`registry-runner.ts`).
        let own = self.chat(chat_id)?.is_some_and(|chat| chat.device_id == self.device_id);
        if own && !self.row_exists(KIND_SESSIONS, chat_id) {
            self.delete_row_ops(&[(KIND_CHATS, chat_id)])?;
        } else {
            self.delete_row_ops(&[(KIND_CHATS, chat_id), (KIND_SESSIONS, chat_id)])?;
        }
        Ok(existed)
    }

    pub fn upsert_session(&mut self, session: &Session) -> Result<(), DocError> {
        let set = fields([
            ("chatId", json!(session.chat_id)),
            ("deviceId", json!(session.device_id)),
            ("status", serde_json::to_value(session.status)?),
            ("lastCompletedTurn", json!(session.last_completed_turn)),
            ("lastTurnOutcome", json!(session.last_turn_outcome)),
            (
                "terminalActivity",
                serde_json::to_value(&session.terminal_activity)?,
            ),
            ("startedAt", opt_ms(session.started_at)),
            ("updatedAt", json!(session.updated_at.timestamp_millis())),
            ("runningSubagents", json!(session.running_subagents)),
            (
                "backgroundTasks",
                serde_json::to_value(synced_background_tasks(&session.background_tasks))?,
            ),
            (
                "waiting",
                serde_json::to_value(session.waiting.as_ref().map(synced_waiting))?,
            ),
            ("blockedOnWait", json!(session.blocked_on_wait)),
        ]);
        self.write(KIND_SESSIONS, &session.chat_id.clone(), OpKind::Upsert, set)?;
        Ok(())
    }

    pub fn read_sessions(&self) -> Result<Vec<Session>, DocError> {
        let mut sessions: Vec<Session> = self
            .read_cached::<crate::workspace::RawSession, Session>(KIND_SESSIONS, Session::from);
        sessions.sort_by(|a, b| a.chat_id.cmp(&b.chat_id));
        Ok(sessions)
    }

    pub fn sidebar_preferences(&self) -> Option<SidebarPreferences> {
        self.sidebar_pins_initialized().then(|| SidebarPreferences {
            sections: self.sidebar_sections(),
            pinned_session_ids: self
                .ordered_sidebar_pins()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        })
    }

    pub fn reconcile_sidebar_pins(&mut self, authoritative: bool) -> Result<bool, DocError> {
        if !authoritative {
            return Ok(false);
        }
        let chats = self.read_chats()?;
        self.reconcile_sidebar_pins_with(authoritative, chats.iter().map(|c| c.id.as_str()))
    }

    pub fn reconcile_sidebar_pins_with<'a>(
        &mut self,
        authoritative: bool,
        chat_ids: impl Iterator<Item = &'a str>,
    ) -> Result<bool, DocError> {
        if !authoritative {
            return Ok(false);
        }
        let initialized = self.sidebar_pins_initialized();
        self.initialize_sidebar_pins()?;
        let known: std::collections::HashSet<String> = chat_ids.map(str::to_owned).collect();
        let removed: Vec<_> = self
            .ordered_sidebar_pins()
            .into_iter()
            .filter(|(id, _)| !known.contains(id))
            .collect();
        for (id, _) in &removed {
            self.change_sidebar_pin(&wavex_proto::SidebarPinChange::Unpin {
                session_id: id.clone(),
            })?;
        }
        Ok(!initialized || !removed.is_empty())
    }

    pub fn read_all(&self) -> Result<WorkspaceState, DocError> {
        Ok(WorkspaceState {
            devices: self.read_devices()?,
            spaces: self.read_spaces()?,
            chats: self.read_chats()?,
            sessions: self.read_sessions()?,
        })
    }

    pub fn seed_from_workspace(&mut self, state: &WorkspaceState) -> Result<usize, DocError> {
        let mut ops: Vec<RowOp> = Vec::new();
        let mut seed = |kind: &str, id: &str, ms: i64, set: BTreeMap<String, Value>| {
            ops.push(RowOp {
                kind: kind.to_string(),
                id: id.to_string(),
                op: OpKind::Upsert,
                set: Some(set),
                hlc: encode_hlc(ms.max(1), 0, "migration"),
                clocks: None,
            });
        };
        for device in &state.devices {
            let ms = newest(&[device.last_seen_at, device.created_at]);
            seed(
                KIND_DEVICES,
                &device.id,
                ms,
                fields([
                    ("id", json!(device.id)),
                    ("name", json!(device.name)),
                    ("platform", json!(device.platform)),
                    ("lastSeenAt", opt_ms(device.last_seen_at)),
                    ("createdAt", opt_ms(device.created_at)),
                    ("version", opt_str(device.version.as_deref())),
                    (
                        "cursorSdkVersion",
                        opt_str(device.cursor_sdk_version.as_deref()),
                    ),
                    ("cursorSdkEngineVersion", opt_str(device.version.as_deref())),
                    ("capabilities", json!(device.capabilities)),
                ]),
            );
        }
        for space in &state.spaces {
            let ms = newest(&[space.git_checked_at, Some(space.created_at)]);
            seed(
                KIND_SPACES,
                &space.id,
                ms,
                fields([
                    ("id", json!(space.id)),
                    ("deviceId", json!(space.device_id)),
                    ("path", json!(space.path)),
                    ("name", opt_str(space.name.as_deref())),
                    ("gitDetected", json!(space.git_detected)),
                    ("gitCheckedAt", opt_ms(space.git_checked_at)),
                    ("checkoutId", opt_str(space.checkout_id.as_deref())),
                    ("repositoryId", opt_str(space.repository_id.as_deref())),
                    ("githubRepo", opt_str(space.github_repo.as_deref())),
                    ("createdAt", json!(space.created_at.timestamp_millis())),
                ]),
            );
        }
        for chat in &state.chats {
            let ms = newest(&[
                chat.last_message_at,
                chat.last_seen_at,
                Some(chat.created_at),
            ]);
            let config = match &chat.config {
                Some(config) => serde_json::to_value(config)?,
                None => Value::Null,
            };
            seed(
                KIND_CHATS,
                &chat.id,
                ms,
                fields([
                    ("id", json!(chat.id)),
                    ("deviceId", json!(chat.device_id)),
                    ("title", opt_str(chat.title.as_deref())),
                    ("archived", json!(chat.archived)),
                    ("cwd", opt_str(chat.cwd.as_deref())),
                    ("branch", opt_str(chat.branch.as_deref())),
                    ("checkoutId", opt_str(chat.checkout_id.as_deref())),
                    ("config", config),
                    (
                        "lastMessagePreview",
                        opt_str(chat.last_message_preview.as_deref()),
                    ),
                    ("lastMessageAt", opt_ms(chat.last_message_at)),
                    ("createdAt", json!(chat.created_at.timestamp_millis())),
                    (
                        "harnessSessionId",
                        opt_str(chat.harness_session_id.as_deref()),
                    ),
                    (
                        "harnessSessionCwd",
                        opt_str(chat.harness_session_cwd.as_deref()),
                    ),
                    (
                        "harnessSessionHarness",
                        opt_str(chat.harness_session_harness.as_deref()),
                    ),
                    ("spaceId", opt_str(chat.space_id.as_deref())),
                    ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
                    ("lastSeenAt", opt_ms(chat.last_seen_at)),
                    ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
                    ("childKind", opt_str(chat.child_kind.map(wavex_proto::ChildKind::as_str))),
                ]),
            );
        }
        for session in &state.sessions {
            let ms = newest(&[Some(session.updated_at), session.started_at]);
            seed(
                KIND_SESSIONS,
                &session.chat_id,
                ms,
                fields([
                    ("chatId", json!(session.chat_id)),
                    ("deviceId", json!(session.device_id)),
                    ("status", serde_json::to_value(session.status)?),
                    ("lastCompletedTurn", json!(session.last_completed_turn)),
                    ("lastTurnOutcome", json!(session.last_turn_outcome)),
                    (
                        "terminalActivity",
                        serde_json::to_value(&session.terminal_activity)?,
                    ),
                    ("startedAt", opt_ms(session.started_at)),
                    ("updatedAt", json!(session.updated_at.timestamp_millis())),
                    ("runningSubagents", json!(session.running_subagents)),
                ]),
            );
        }
        let count = ops.len();
        for chunk in ops.chunks(400) {
            self.enqueue_checked(chunk.to_vec())?;
        }
        Ok(count)
    }
}

fn overlay<'a>(
    base: Option<&RegistryRow>,
    ops: impl IntoIterator<Item = &'a RowOp>,
) -> Option<RegistryRow> {
    replay_row(base, ops).filter(|r| !r.deleted)
}

fn replay_row<'a>(
    base: Option<&RegistryRow>,
    ops: impl IntoIterator<Item = &'a RowOp>,
) -> Option<RegistryRow> {
    let mut row = base.cloned();
    for op in ops {
        let (next, _) = apply_op(row.as_ref(), op);
        if let Some(next) = next {
            row = Some(next);
        }
    }
    row
}


pub const SYNCED_TASK_COMMAND_BYTES: usize = 512;
pub const SYNCED_TASK_DESCRIPTION_BYTES: usize = 256;

fn synced_background_tasks(tasks: &[wavex_proto::BackgroundTask]) -> Vec<wavex_proto::BackgroundTask> {
    tasks
        .iter()
        .map(|task| {
            let mut task = task.clone();
            task.description = task
                .description
                .filter(|d| *d != task.command)
                .map(|d| op_budget::cut_str(&d, SYNCED_TASK_DESCRIPTION_BYTES));
            task.command = op_budget::cut_str(&task.command, SYNCED_TASK_COMMAND_BYTES);
            task
        })
        .collect()
}

pub const SYNCED_WAITING_LABEL_BYTES: usize = SYNCED_TASK_COMMAND_BYTES;

fn synced_waiting(waiting: &wavex_proto::SessionWaiting) -> wavex_proto::SessionWaiting {
    let mut waiting = waiting.clone();
    for on in &mut waiting.on {
        on.label = op_budget::cut_str(&on.label, SYNCED_WAITING_LABEL_BYTES);
    }
    waiting
}

fn fields<const N: usize>(entries: [(&str, Value); N]) -> BTreeMap<String, Value> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn same_value(_key: &str, now: &Value, next: &Value) -> bool {
    now == next
}

fn opt_str(value: Option<&str>) -> Value {
    match value {
        Some(v) => json!(v),
        None => Value::Null,
    }
}

fn opt_ms(value: Option<DateTime<Utc>>) -> Value {
    match value {
        Some(at) => json!(at.timestamp_millis()),
        None => Value::Null,
    }
}

fn newest(candidates: &[Option<DateTime<Utc>>]) -> i64 {
    candidates
        .iter()
        .flatten()
        .map(|at| at.timestamp_millis())
        .max()
        .unwrap_or(1)
}

fn row_to<T: serde::de::DeserializeOwned>(row: &RegistryRow) -> Option<T> {
    let value = Value::Object(row.fields.clone().into_iter().collect());
    match serde_json::from_value::<T>(value) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            tracing::warn!(kind = %row.kind, row = %row.id, error = %err, "skipping malformed registry row");
            None
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod team_tests;
