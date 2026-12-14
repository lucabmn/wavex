//! A team's registry as one of its members keeps it.
//!
//! The team's devices own that registry and keep it whole. A member is a
//! guest: the room sends them the agents they were granted and their own
//! chats with those, always as a full state, and takes from them their own
//! chats alone (`edge/src/registry-member.ts`). So a guest's doc differs
//! from an owner's in two ways. A full state replaces what it holds: a row
//! that is no longer in it was taken from the member, and is not theirs to
//! send back. And it makes only the writes a member may make; any other is
//! an error to who asked for it, before it is queued.
//!
//! What an admin, or who keeps an agent, changes beyond that is never
//! queued here: it goes over HTTPS, where the edge asks what they are each
//! time ([`RegistryDoc::unqueued`]).

use wavex_proto::team;

use super::*;

/// All a member says about a chat of theirs: what it is called, whether it
/// is put away, how far they have read, and when to show it again
/// (`MEMBER_CHAT_FIELDS` at the edge). The one place this side names them:
/// a write of any other field of a chat is refused here.
pub const MEMBER_CHAT_FIELDS: &[&str] = &["title", "archived", "lastSeenAt", "sleepUntil", "sleptAt", "sleepWokeAt"];

/// What a new chat says besides, once: which it is, with which agent, and
/// where that agent runs (`NEW_CHAT_FIELDS` at the edge). The edge also
/// takes `memberId` there where it is the member's own; it is not among
/// these, because the room writes whose a chat is and nothing here does.
pub const NEW_MEMBER_CHAT_FIELDS: &[&str] = &["id", "agentId", "deviceId", "createdAt"];

/// All a member says about a chat started from theirs: how far they have
/// read it (`STARTED_CHAT_FIELDS` at the edge). What it is called and
/// whether it is put away are its host's.
const STARTED_MEMBER_CHAT_FIELDS: &[&str] = &["lastSeenAt"];

/// Why a member's doc didn't make a write. Worded as the edge words its own
/// refusal of the same write (`memberOpRefusal`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuestRefusal {
    #[error("kind {0} is not writable by a member")]
    Kind(String),
    #[error("a member does not set a chat's {0}")]
    ChatField(String),
    #[error("another member's chat")]
    NotOwnChat,
    #[error("no chat of this member's")]
    NoChat,
    #[error("a member cannot revive a deleted chat")]
    DeletedChat,
    #[error("a chat of that id is already there")]
    ChatExists,
    #[error("a team chat is with one of the team's agents")]
    NoAgent,
    #[error("this member was not given that agent to use")]
    NotGranted,
    #[error("a team chat runs where its agent does")]
    NotAgentsHost,
    #[error("a chat's id is its row's")]
    ChatId,
    /// A chat the team's device started from the member's own: theirs to
    /// read and to mark as read, and no more (`STARTED_CHAT_REFUSAL`).
    #[error("a chat started inside another is its host's")]
    StartedChat,
}

pub(super) struct Guest {
    pub(super) member: String,
}

fn text<'a>(row: &'a RegistryRow, field: &str) -> Option<&'a str> {
    row.fields.get(field).and_then(Value::as_str).filter(|value| !value.is_empty())
}

/// Where an agent's chats run: the machine its turns run on, or its home.
fn agent_host(agent: &RegistryRow) -> Option<&str> {
    text(agent, "runDeviceId").or_else(|| text(agent, "homeDeviceId"))
}

impl RegistryDoc {
    /// A team's registry as `member_id` reads it, empty until the room's
    /// first state.
    pub fn guest(device_id: impl Into<String>, member_id: impl Into<String>) -> Self {
        let mut doc = Self::new(device_id);
        doc.guest = Some(Guest { member: member_id.into() });
        doc
    }

    /// [`Self::from_bytes`] for a member's view. A snapshot opens only as
    /// what it was saved as, and a member's only for that member: opened as
    /// an owner's it would send the member's view back as its own rows, and
    /// an owner's opened as a member's would drop what the room lacks.
    pub fn guest_from_bytes(bytes: &[u8], device_id: &str, member_id: &str) -> Result<Self, DocError> {
        Self::load_bytes(bytes, device_id)?.kept_as(Some(member_id))
    }

    /// [`Self::from_saved`] for a member's view ([`Self::guest_from_bytes`]).
    pub fn guest_from_saved(
        base: &[u8],
        chain: &[Vec<u8>],
        tail: &[Vec<u8>],
        device_id: &str,
        member_id: &str,
    ) -> Result<(Self, bool), DocError> {
        let (doc, clean) = Self::load_saved(base, chain, tail, device_id)?;
        Ok((doc.kept_as(Some(member_id))?, clean))
    }

    pub(super) fn kept_as(self, member: Option<&str>) -> Result<Self, DocError> {
        let kept = self.guest.as_ref().map(|guest| guest.member.as_str());
        let wrong = match (kept, member) {
            (None, None) => return Ok(self),
            (Some(kept), Some(asked)) if kept == asked => return Ok(self),
            (Some(_), None) => "a member's view of a team's registry can't be opened as a registry of one's own",
            (None, Some(_)) => "a registry of one's own can't be opened as a member's view of a team's",
            (Some(_), Some(_)) => "this view of a team's registry was kept for another member",
        };
        Err(DocError::Schema(wrong.into()))
    }

    pub fn is_guest(&self) -> bool {
        self.guest.is_some()
    }

    /// The member whose view of a team's registry this is.
    pub fn guest_member(&self) -> Option<&str> {
        self.guest.as_ref().map(|guest| guest.member.as_str())
    }

    pub(super) fn live_agent_row(&self, agent_id: &str) -> Option<RegistryRow> {
        self.overlay_row(KIND_AGENTS, agent_id)
            .filter(|agent| agent.fields.get("archived") != Some(&Value::Bool(true)))
    }

    /// A member's new chat with one of the team's agents, on the device the
    /// agent runs on. The room says whose it is when it takes the write, so
    /// the chat reads as no one's (`Chat::member_id`) until it comes back.
    pub fn start_member_chat(
        &mut self,
        chat_id: &str,
        agent_id: &str,
        title: Option<&str>,
        created_at: DateTime<Utc>,
    ) -> Result<(), DocError> {
        if self.guest.is_none() {
            return Err(DocError::Schema(
                "only a member's view of a team's registry starts a member's chat".into(),
            ));
        }
        if self.overlay_row(KIND_CHATS, chat_id).is_some() {
            return Err(GuestRefusal::ChatExists.into());
        }
        let host = self
            .live_agent_row(agent_id)
            .as_ref()
            .and_then(agent_host)
            .map(str::to_owned);
        let mut set = fields([
            ("id", json!(chat_id)),
            ("agentId", json!(agent_id)),
            ("createdAt", json!(created_at.timestamp_millis().max(0))),
        ]);
        // With no agent to ask, where it runs stays unsaid and the write is
        // refused for that.
        if let Some(host) = host {
            set.insert("deviceId".into(), json!(host));
        }
        if let Some(title) = title {
            set.insert("title".into(), json!(title));
        }
        self.write(KIND_CHATS, chat_id, OpKind::Upsert, set)
    }

    /// [`Self::upsert_chat`] as a member's doc makes it: of the chat as
    /// given, only what a member says of one. Where it works and how it is
    /// configured (`cwd`, `config` and the rest of the row) are left out,
    /// whatever `chat` holds: the room refuses a new chat that names them.
    /// A new chat also says its agent and device, once, and holds nothing
    /// to clear, so what `chat` leaves empty is left out too.
    pub(super) fn upsert_member_chat(&mut self, chat: &Chat) -> Result<(), DocError> {
        let mut set = fields([
            ("title", opt_str(chat.title.as_deref())),
            ("archived", json!(chat.archived)),
            ("lastSeenAt", opt_ms(chat.last_seen_at)),
        ]);
        // Of a chat started from theirs, how far they have read it.
        if self.started_chat(&chat.id) {
            set.retain(|key, _| STARTED_MEMBER_CHAT_FIELDS.contains(&key.as_str()));
        }
        if self.overlay_row(KIND_CHATS, &chat.id).is_none() {
            set.retain(|_, value| !value.is_null());
            set.insert("id".into(), json!(chat.id));
            set.insert("deviceId".into(), json!(chat.device_id));
            set.insert("createdAt".into(), json!(chat.created_at.timestamp_millis().max(0)));
            if let Some(agent_id) = &chat.agent_id {
                set.insert("agentId".into(), json!(agent_id));
            }
        }
        self.write(KIND_CHATS, &chat.id, OpKind::Upsert, set)
    }

    /// Why this member's doc doesn't make `op`, or nothing where it may:
    /// what the edge would refuse a member (`memberOpRefusal`), and stricter
    /// in that a field no member sets is refused even unchanged, since this
    /// doc never sends a row whole.
    pub(super) fn member_op_refusal(&self, member: &str, op: &RowOp) -> Option<GuestRefusal> {
        if op.kind != KIND_CHATS {
            return Some(GuestRefusal::Kind(op.kind.clone()));
        }
        let before = self.overlay_row_or_tombstone(KIND_CHATS, &op.id);
        if !before.as_ref().is_some_and(|row| !row.deleted) {
            return match op.op {
                OpKind::Delete | OpKind::Update => Some(GuestRefusal::NoChat),
                OpKind::Upsert if before.is_some() => Some(GuestRefusal::DeletedChat),
                OpKind::Upsert => self.new_member_chat_refusal(member, op),
            };
        }
        // Theirs where the room said so. A chat the room hasn't sent yet is
        // here only by this doc's own queued start, and is theirs for that.
        let kept = self
            .authoritative
            .get(KIND_CHATS)
            .and_then(|rows| rows.get(&op.id))
            .filter(|row| !row.deleted);
        if !kept.is_none_or(|row| text(row, "memberId") == Some(member)) {
            return Some(GuestRefusal::NotOwnChat);
        }
        // What the team's device started from theirs is theirs to read, and
        // to mark as read: renaming it, putting it away and deleting it are
        // its host's.
        let started = kept.is_some_and(|row| text(row, "parentChatId").is_some());
        match op.op {
            OpKind::Delete if started => Some(GuestRefusal::StartedChat),
            OpKind::Delete => None,
            OpKind::Upsert | OpKind::Update if started => {
                unsaid_chat_field(op, &[STARTED_MEMBER_CHAT_FIELDS]).map(|_| GuestRefusal::StartedChat)
            }
            OpKind::Upsert | OpKind::Update => unsaid_chat_field(op, &[MEMBER_CHAT_FIELDS]),
        }
    }

    /// Whether the room has this chat as one started from another.
    fn started_chat(&self, chat_id: &str) -> bool {
        self.authoritative
            .get(KIND_CHATS)
            .and_then(|rows| rows.get(chat_id))
            .is_some_and(|row| !row.deleted && text(row, "parentChatId").is_some())
    }

    fn new_member_chat_refusal(&self, member: &str, op: &RowOp) -> Option<GuestRefusal> {
        if let Some(refusal) = unsaid_chat_field(op, &[NEW_MEMBER_CHAT_FIELDS, MEMBER_CHAT_FIELDS]) {
            return Some(refusal);
        }
        let said = |key: &str| {
            op.set
                .as_ref()
                .and_then(|set| set.get(key))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        };
        if said("id").is_some_and(|id| id != op.id) {
            return Some(GuestRefusal::ChatId);
        }
        let Some((agent_id, agent)) =
            said("agentId").and_then(|id| Some((id, self.live_agent_row(id)?)))
        else {
            return Some(GuestRefusal::NoAgent);
        };
        if !team::may_use(self.member_level(agent_id, member)) {
            return Some(GuestRefusal::NotGranted);
        }
        if said("deviceId").is_none() || said("deviceId") != agent_host(&agent) {
            return Some(GuestRefusal::NotAgentsHost);
        }
        None
    }

    /// Runs `write` with what it writes handed back instead of queued, as
    /// batches ready to send; nothing of it shows in this doc until the
    /// room sends it. For what a team's admin, or who keeps an agent,
    /// changes in the team's registry (its agents, groups and grants): those
    /// go over HTTPS, where the edge asks what the caller is each time, so
    /// a member's doc makes them here although it queues none of them. One
    /// change at a time: a write in `write` doesn't see the one before it.
    pub fn unqueued<T>(&mut self, write: impl FnOnce(&mut Self) -> T) -> (T, Vec<PendingBatch>) {
        let outer = self.unqueued.replace(Vec::new());
        let result = write(self);
        let ops = std::mem::replace(&mut self.unqueued, outer).unwrap_or_default();
        let groups: Vec<Vec<RowOp>> = ops.into_iter().map(op_budget::fit_op).collect();
        let batches = op_budget::chunk_groups(groups, MAX_OPS_PER_BATCH)
            .into_iter()
            .map(|ops| PendingBatch {
                batch: format!("b-{}", self.next_hlc()),
                ops,
                in_flight: false,
                over_https: false,
                held: false,
            })
            .collect();
        (result, batches)
    }
}

/// The first field `op` sets that none of `allowed` names.
fn unsaid_chat_field(op: &RowOp, allowed: &[&[&str]]) -> Option<GuestRefusal> {
    op.set
        .iter()
        .flatten()
        .map(|(key, _)| key)
        .find(|key| !allowed.iter().any(|fields| fields.contains(&key.as_str())))
        .map(|key| GuestRefusal::ChatField(key.clone()))
}
