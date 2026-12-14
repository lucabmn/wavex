//! What the registry says of a team's device and of its members' threads
//! (see [`crate::team_device`]).

use std::collections::{HashMap, HashSet};

use crate::team_device::{MemberThread, TeamDevice, clean_member_name};

use super::*;

/// How far up a chat's parents a member's own chat is looked for: as far as
/// the edge looks.
const MAX_PARENTS: usize = 16;

/// Reads chat rows as a team's device does. A chat the room stamped as a
/// member's is kept in the stored room under the team's routes, the only
/// one that member reaches, so it is read as at least that generation
/// whatever its row says. An edge from before it said so leaves the field
/// empty, which reads as the room before it: this device would then make a
/// room of its own for the chat instead of joining the one its member
/// already wrote to. On a person's device every row is left as it is.
pub(super) fn read_member_rooms(config: &WorkspaceHostConfig, chats: &mut [Chat]) {
    use wavex_proto::relay_gen::STORED_ROOM_GEN;
    if TeamDevice::of(&config.device_id, &config.org_id, &config.user_id).is_none() {
        return;
    }
    for chat in chats.iter_mut().filter(|chat| chat.member_id.is_some()) {
        if chat.room_gen.unwrap_or(1) < STORED_ROOM_GEN {
            chat.room_gen = Some(STORED_ROOM_GEN);
        }
    }
}

impl WorkspaceHost {
    /// Whom this engine is signed in as: the person, or on a team's device
    /// the team (`team-{org}`).
    pub fn owner(&self) -> &str {
        &self.inner.config.user_id
    }

    /// The team this engine is a device of; `None` on a person's device.
    pub fn team_device(&self) -> Option<TeamDevice> {
        let config = &self.inner.config;
        TeamDevice::of(&config.device_id, &config.org_id, &config.user_id)
    }

    /// Only the root names the member and agent. A new child may still
    /// lack a stamp, but the stamps along the way must agree.
    pub fn member_thread(&self, chat_id: &str) -> Option<MemberThread> {
        self.thread_at(chat_id, None)
    }

    /// Running a chat or acting for it requires the whole chain here.
    pub(crate) fn hosted_member_thread(&self, chat_id: &str) -> Option<MemberThread> {
        self.thread_at(chat_id, Some(self.device_id()))
    }

    fn thread_at(&self, chat_id: &str, host: Option<&str>) -> Option<MemberThread> {
        self.read(|doc| {
            let mut next = chat_id.to_owned();
            let mut stamped = None;
            for _ in 0..=MAX_PARENTS {
                let chat = doc.chat(&next).ok().flatten()?;
                if host.is_some_and(|id| chat.device_id != id) {
                    return None;
                }
                if let Some(ref member) = chat.member_id {
                    if stamped.as_ref().is_some_and(|below| below != member) {
                        return None;
                    }
                    stamped = Some(member.clone());
                }
                if let Some(parent) = chat.parent_chat_id {
                    next = parent;
                    continue;
                }
                let member_id = chat.member_id?;
                let agent_id = chat.agent_id?;
                if !wavex_proto::team::is_member_id(&member_id) {
                    return None;
                }
                let member_name = doc.chat_member_name(&chat.id).as_deref().and_then(clean_member_name);
                return Some(MemberThread { root_chat_id: chat.id, agent_id, member_id, member_name });
            }
            None
        })
    }

    /// Every chat of the thread whose member's own chat is `root`: that
    /// chat, and what was started from it.
    pub fn member_thread_chats(&self, root: &str) -> HashSet<String> {
        let chats = self.read_chats().unwrap_or_default();
        let parents: HashMap<&str, &str> = chats
            .iter()
            .filter_map(|chat| Some((chat.id.as_str(), chat.parent_chat_id.as_deref()?)))
            .collect();
        chats
            .iter()
            .filter(|chat| {
                let mut at = chat.id.as_str();
                for _ in 0..=MAX_PARENTS {
                    if at == root {
                        return true;
                    }
                    match parents.get(at) {
                        Some(parent) => at = parent,
                        None => return false,
                    }
                }
                false
            })
            .filter(|chat| self.hosted_member_thread(&chat.id).is_some_and(|thread| thread.root_chat_id == root))
            .map(|chat| chat.id.clone())
            .collect()
    }
}

#[cfg(test)]
impl WorkspaceHost {
    /// Rows as the team's room sends them: what a team admin and the
    /// members wrote, which this device only ever reads.
    pub(crate) fn rows_from_room(&self, rows: Vec<(&str, &str, serde_json::Value)>) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let rows = rows
            .into_iter()
            .map(|(kind, id, fields)| {
                let fields: std::collections::BTreeMap<String, serde_json::Value> =
                    serde_json::from_value(fields).expect("a row's fields");
                wavex_doc::RegistryRow {
                    kind: kind.into(),
                    id: id.into(),
                    seq: 1,
                    deleted: false,
                    del_hlc: None,
                    clocks: fields.keys().map(|key| (key.clone(), "0000000005000-000000-edge".to_owned())).collect(),
                    fields,
                }
            })
            .collect();
        let _ = lock(&self.inner.reg).apply_rows(SEQ.fetch_add(1, Ordering::Relaxed), rows);
        self.inner.publish();
    }

    /// The writes about chats that wait to be sent to the room: each one's
    /// row and what it sets there.
    pub(crate) fn queued_chat_writes(&self) -> Vec<(String, serde_json::Map<String, serde_json::Value>)> {
        let bytes = self.read(|doc| doc.to_bytes()).expect("the registry as kept");
        let state: serde_json::Value = serde_json::from_slice(&bytes).expect("the registry as kept");
        let batches = state["pending"].as_array().cloned().unwrap_or_default();
        batches
            .iter()
            .flat_map(|batch| batch["ops"].as_array().cloned().unwrap_or_default())
            .filter(|op| op["kind"] == "chats")
            .map(|op| (op["id"].as_str().unwrap_or_default().to_owned(), op["set"].as_object().cloned().unwrap_or_default()))
            .collect()
    }

    /// How many writes wait to be sent to the room.
    pub(crate) fn queued_ops(&self) -> usize {
        self.read(|doc| doc.pending_ops_len())
    }
}
