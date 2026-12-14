//! Sandbox machines: a microVM one of the person's computers runs for an
//! agent (`AgentPlace::Sandbox`). To the rest of Wavex it is a device of its
//! own, a child of the computer that runs it. The edge lets one in under
//! `edge/src/runner-authority.ts`, which holds the same id rule.

use serde::{Deserialize, Serialize};

/// How a sandbox's device id starts. The edge tells a sandbox from a Cloud
/// machine and from a computer by it, so no other device may be named so.
pub const SANDBOX_DEVICE_PREFIX: &str = "sbx-";

/// What a sandbox's device row says it is (`kind`).
pub const SANDBOX_DEVICE_KIND: &str = "sandbox";

/// A device that runs sandboxes for the agents at home on it, and lists
/// them under itself.
pub const SANDBOX_CAPABILITY: &str = "sandbox-device-v1";

/// The longest a sandbox's id is after its prefix.
const MAX_SANDBOX_ID_TAIL: usize = 100;

pub fn is_sandbox_device(device_id: &str) -> bool {
    device_id.starts_with(SANDBOX_DEVICE_PREFIX)
}

/// How the id of a person's own server starts: a computer with no screen to
/// sign in on, added by a short code from a device that is signed in
/// (`edge/src/servers.ts`).
pub const SERVER_DEVICE_PREFIX: &str = "srv-";

/// The most a server's name holds.
pub const MAX_SERVER_NAME_CHARS: usize = 64;

/// Whether `device_id` names a server the person added with a code.
pub fn is_server_device(device_id: &str) -> bool {
    device_id.strip_prefix(SERVER_DEVICE_PREFIX).is_some_and(|tail| {
        !tail.is_empty() && tail.len() <= 100 && tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// One of the person's servers, as the edge keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the server traded its code and holds a key. Until then it
    /// is only expected.
    #[serde(default)]
    pub enrolled: bool,
    /// Milliseconds since the epoch.
    #[serde(default)]
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrolled_at: Option<i64>,
}

/// A server just added: its record, and the code it is let in with. The
/// code is shown once, is good once and runs out at `expires_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedServer {
    #[serde(flatten)]
    pub server: Server,
    /// As the person types it on the server: `ABCD-EFGH`.
    pub code: String,
    /// Milliseconds since the epoch.
    pub expires_at: i64,
}

/// How the id of a team's own device starts (`edge/src/team.ts`).
pub const TEAM_DEVICE_PREFIX: &str = "tdev-";

/// A computer that is let in by a key of its own instead of a sign-in: a
/// person's server, or a team's device. It is a computer like any other in
/// what it runs, and uses the logins found on it.
pub fn is_enrolled_computer(device_id: &str) -> bool {
    device_id.starts_with(SERVER_DEVICE_PREFIX) || device_id.starts_with(TEAM_DEVICE_PREFIX)
}

/// Whether the edge would enroll a sandbox under `device_id`.
pub fn valid_sandbox_device_id(device_id: &str) -> bool {
    device_id.strip_prefix(SANDBOX_DEVICE_PREFIX).is_some_and(|tail| {
        !tail.is_empty()
            && tail.len() <= MAX_SANDBOX_ID_TAIL
            && tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// A sandbox's id made from `unique` (a UUID); `None` when that wouldn't be
/// one. A sandbox made anew is a new device with a new id.
pub fn sandbox_device_id(unique: &str) -> Option<String> {
    let id = format!("{SANDBOX_DEVICE_PREFIX}{unique}");
    valid_sandbox_device_id(&id).then_some(id)
}

/// Where a sandbox machine stands, as the computer that runs it keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SandboxState {
    /// Being made: asked for at the edge, not yet started.
    Creating,
    Running,
    /// Stopped with its disk kept: by the person, or because its agent is
    /// archived.
    Stopped,
    /// It couldn't be made or started; `error` says why, and the person
    /// tries again.
    Failed,
}

/// One sandbox machine, as its computer keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sandbox {
    pub device_id: String,
    /// The agent it was made for. A machine has one agent for its whole
    /// life.
    pub agent_id: String,
    pub state: SandboxState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When it was made, in epoch milliseconds.
    pub created_at: i64,
}

/// The sandboxes one computer runs (`WatchSandboxes`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxesState {
    /// Why this computer can't run one now, in words for the person;
    /// absent when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    #[serde(default)]
    pub sandboxes: Vec<Sandbox>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_is_kept_and_sent_in_camel_case() {
        let kept = Sandbox {
            device_id: "sbx-1".into(),
            agent_id: "research".into(),
            state: SandboxState::Failed,
            error: Some("Turn on virtualization".into()),
            created_at: 5,
        };
        let sent = serde_json::to_value(SandboxesState { unavailable: None, sandboxes: vec![kept.clone()] }).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({ "sandboxes": [{
                "deviceId": "sbx-1", "agentId": "research", "state": "failed",
                "error": "Turn on virtualization", "createdAt": 5,
            }] })
        );
        assert_eq!(serde_json::from_value::<SandboxesState>(sent).unwrap().sandboxes, [kept]);
        assert_eq!(serde_json::from_str::<SandboxesState>("{}").unwrap(), SandboxesState::default());
    }

    #[test]
    fn a_server_is_told_by_its_id_and_read_as_the_edge_sends_it() {
        // The edge's own rule (`SERVER_DEVICE_ID_RE`): the prefix, then letters, digits and dashes.
        for id in ["srv-1", "srv-Ab3-x", &format!("srv-{}", "a".repeat(100))] {
            assert!(is_server_device(id), "{id}");
        }
        for id in ["srv-", "srv", "desk", "sbx-1", "tdev-1", "srv-a_b", "srv-a/b", "srv-ä", &format!("srv-{}", "a".repeat(101))] {
            assert!(!is_server_device(id), "{id}");
        }

        // One still expected has no name and no key yet; what the edge says beside (`addedBy`) is passed over.
        let expected: Server =
            serde_json::from_value(serde_json::json!({ "deviceId": "srv-1", "addedBy": "user_a", "enrolled": false, "createdAt": 3 }))
                .unwrap();
        assert_eq!(expected, Server { device_id: "srv-1".into(), name: None, enrolled: false, created_at: 3, enrolled_at: None });
        // One just added comes with its code beside the same fields, and goes on that way.
        let sent = serde_json::json!({
            "deviceId": "srv-2", "name": "build box", "enrolled": false, "createdAt": 4,
            "code": "ABCD-EFGH", "expiresAt": 600_004,
        });
        let added: AddedServer = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!((added.server.name.as_deref(), added.code.as_str(), added.expires_at), (Some("build box"), "ABCD-EFGH", 600_004));
        assert_eq!(serde_json::to_value(&added).unwrap(), sent);
    }

    #[test]
    fn a_sandbox_is_told_by_its_id() {
        assert!(is_sandbox_device("sbx-1") && !is_sandbox_device("cloud-1") && !is_sandbox_device("desk"));
        assert!(is_enrolled_computer("srv-1") && is_enrolled_computer("tdev-1"));
        assert!(!is_enrolled_computer("sbx-1") && !is_enrolled_computer("cloud-1") && !is_enrolled_computer("desk"));
        assert!(!crate::is_cloud_device("sbx-1", "linux"));
    }

    #[test]
    fn an_id_is_one_the_edge_enrolls() {
        for id in ["sbx-1", "sbx-0b6d7c1e-2f0a-4c55-9d1b-7a3e5f0c9d21", &format!("sbx-{}", "a".repeat(100))] {
            assert!(valid_sandbox_device_id(id), "{id}");
        }
        for id in ["sbx-", "sbx", "desk", "cloud-1", "sbx-a_b", "sbx-a b", "sbx-ä", &format!("sbx-{}", "a".repeat(101))] {
            assert!(!valid_sandbox_device_id(id), "{id}");
        }
        assert_eq!(sandbox_device_id("abc-1").as_deref(), Some("sbx-abc-1"));
        assert_eq!(sandbox_device_id("not an id"), None);
    }
}
