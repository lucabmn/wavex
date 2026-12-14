//! What a team's device clears up after the team deleted something.
//!
//! A member deletes their own chat, and the room deletes that row alone:
//! what the agent started from it lives on in rows this device hosts and
//! nobody else may delete. An admin deletes an agent, and its members'
//! chats with it stay as rows of this device's. Both are this device's to
//! clear, and it does: every chat it hosts that was started from a deleted
//! chat, or that is a deleted agent's, goes, the deepest first; and the
//! deleted agent's folder is put aside, never deleted. A confirmed change
//! of home retires only the former home's folder. Its chats stay.
//!
//! Only a tombstone says something was deleted. A row that is merely not
//! there (not synced yet, or told of no more) changes nothing.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use wavex_proto::{Chat, SessionStatus};

use super::data_folder::{agent_folder_ids, put_deleted_agent_aside, put_moved_agent_aside};
use crate::doc_host::DocHost;
use crate::workspace_host::WorkspaceHost;

/// How long the registry is let settle before a pass: one deletion comes
/// as several changes.
const SETTLE: Duration = Duration::from_millis(250);

/// The chats this device hosts that go: the deleted agents' and what was
/// started from a deleted chat, each after the chats started from it.
pub(crate) fn doomed_chats(
    chats: &[Chat],
    device_id: &str,
    chat_deleted: impl Fn(&str) -> bool,
    agent_deleted: impl Fn(&str) -> bool,
) -> Vec<String> {
    let hosted: Vec<&Chat> = chats.iter().filter(|chat| chat.device_id == device_id).collect();
    let parents: HashMap<&str, &str> =
        chats.iter().filter_map(|chat| Some((chat.id.as_str(), chat.parent_chat_id.as_deref()?))).collect();
    let mut doomed: HashSet<&str> = HashSet::new();
    loop {
        let before = doomed.len();
        for chat in &hosted {
            if doomed.contains(chat.id.as_str()) {
                continue;
            }
            let agents_gone = chat.agent_id.as_deref().is_some_and(&agent_deleted);
            let parent_gone = chat
                .parent_chat_id
                .as_deref()
                .is_some_and(|parent| doomed.contains(parent) || chat_deleted(parent));
            if agents_gone || parent_gone {
                doomed.insert(chat.id.as_str());
            }
        }
        if doomed.len() == before {
            break;
        }
    }
    // The deepest first: a chat goes after what was started from it.
    let depth = |id: &str| {
        let mut at = id;
        let mut depth = 0usize;
        while let Some(parent) = parents.get(at).filter(|parent| doomed.contains(**parent)) {
            depth += 1;
            at = parent;
            if depth > doomed.len() {
                break;
            }
        }
        depth
    };
    let mut ordered: Vec<&str> = doomed.iter().copied().collect();
    ordered.sort_by(|a, b| depth(b).cmp(&depth(a)).then_with(|| a.cmp(b)));
    ordered.into_iter().map(str::to_owned).collect()
}

/// Returns whether a former home is waiting for work to stop.
fn clear_up(workspace: &WorkspaceHost, doc_host: &DocHost, data_dir: &std::path::Path, org: &str) -> bool {
    if !workspace.registry_synced() {
        return false;
    }
    let Ok(chats) = workspace.read_chats() else { return false };
    let doomed = doomed_chats(
        &chats,
        workspace.device_id(),
        |chat| workspace.chat_deleted(chat),
        |agent| workspace.agent_deleted(agent),
    );
    for chat in doomed {
        match workspace.delete_chat(&chat) {
            Ok(_) => {
                doc_host.purge_chat(&chat);
                tracing::info!(chat = %chat, "team device: a chat the team deleted the reason for is deleted");
            }
            Err(error) => tracing::warn!(chat = %chat, %error, "team device: a chat left over wasn't deleted"),
        }
    }
    // A turn started before the assignment changed may still be using
    // files here, including through a child chat or a background task.
    let mut waiting = false;
    for agent in agent_folder_ids(data_dir) {
        let result = if workspace.agent_deleted(&agent) {
            put_deleted_agent_aside(data_dir, org, &agent)
        } else {
            let Some(result) = workspace.with_other_team_home(&agent, |doc| {
                let sessions = doc.read_sessions()?;
                if sessions.iter().any(|session| {
                    session.device_id == workspace.device_id()
                        && (matches!(session.activity_status(), SessionStatus::Working | SessionStatus::AwaitingInput)
                            || session.running_subagents > 0
                            || !session.background_tasks.is_empty())
                }) {
                    waiting = true;
                    return Ok(None);
                }
                put_moved_agent_aside(data_dir, org, &agent)
            }) else { continue };
            result
        };
        match result {
            Ok(Some(to)) => tracing::info!(agent = %agent, to = %to.display(), "team device: an agent's folder is put aside"),
            Ok(None) => {}
            Err(error) => tracing::warn!(agent = %agent, %error, "team device: an agent's folder wasn't put aside"),
        }
    }
    waiting
}

/// Clears up on a team's device now and whenever its chats or agents
/// change, for as long as the workspace lives. Nothing on a person's device.
pub(crate) fn spawn(workspace: WorkspaceHost, doc_host: DocHost, data_dir: PathBuf) {
    let Some(team) = workspace.team_device() else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let org = team.org().to_owned();
    let mut changes = workspace.watch_team_cleanup();
    let mut sessions = workspace.watch_session_rows();
    let (workspace, doc_host) = (workspace.downgrade(), doc_host.downgrade());
    runtime.spawn(async move {
        loop {
            tokio::time::sleep(SETTLE).await;
            changes.borrow_and_update();
            sessions.borrow_and_update();
            let (Some(workspace), Some(doc_host)) = (workspace.upgrade(), doc_host.upgrade()) else { return };
            let (dir, team) = (data_dir.clone(), org.clone());
            let waiting = tokio::task::spawn_blocking(move || clear_up(&workspace, &doc_host, &dir, &team))
                .await
                .unwrap_or(false);
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                changed = sessions.changed(), if waiting => if changed.is_err() { return },
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, device: &str, parent: Option<&str>, agent: Option<&str>) -> Chat {
        let mut chat: Chat = serde_json::from_value(serde_json::json!({
            "id": id, "deviceId": device, "archived": false, "createdAt": chrono::Utc::now(),
        }))
        .expect("chat fixture");
        chat.parent_chat_id = parent.map(str::to_owned);
        chat.agent_id = agent.map(str::to_owned);
        chat
    }

    #[test]
    fn what_was_started_from_a_deleted_chat_goes_deepest_first_and_nothing_else() {
        let chats = [
            // The member's own chat is gone: its row a tombstone, not listed.
            chat("kid", "tdev-1", Some("gone"), None),
            chat("grandkid", "tdev-1", Some("kid"), None),
            chat("great", "tdev-1", Some("grandkid"), None),
            chat("kept", "tdev-1", None, Some("research")),
            chat("kept-kid", "tdev-1", Some("kept"), None),
            // Started from a chat merely not here: nothing says it went.
            chat("unsure", "tdev-1", Some("missing"), None),
            // Another device's: not this one's to delete.
            chat("theirs", "tdev-2", Some("gone"), None),
        ];
        let doomed = doomed_chats(&chats, "tdev-1", |id| id == "gone", |_| false);
        assert_eq!(doomed, ["great", "grandkid", "kid"]);
    }

    #[test]
    fn a_deleted_agents_chats_go_with_what_was_started_from_them() {
        let chats = [
            chat("alice", "tdev-1", None, Some("research")),
            chat("alice-kid", "tdev-1", Some("alice"), None),
            chat("bob", "tdev-1", None, Some("finance")),
            chat("elsewhere", "tdev-2", None, Some("research")),
        ];
        let doomed = doomed_chats(&chats, "tdev-1", |_| false, |agent| agent == "research");
        assert_eq!(doomed, ["alice-kid", "alice"]);
        assert!(doomed_chats(&chats, "tdev-1", |_| false, |_| false).is_empty());
    }
}
