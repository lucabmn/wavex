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

const PREVIEW_LABEL_PREFIX: &str = "box-";
const PREVIEW_LABEL_ID: usize = 12;

fn preview_label_id(device_id: &str) -> Option<String> {
    let tail = device_id.strip_prefix(SANDBOX_DEVICE_PREFIX).filter(|_| valid_sandbox_device_id(device_id))?;
    let id: String = tail.chars().filter(char::is_ascii_alphanumeric).take(PREVIEW_LABEL_ID).collect();
    (!id.is_empty()).then(|| id.to_ascii_lowercase())
}

/// What a sandbox's previews are named by on the person's computers
/// (`box-0b6d7c1e2f0a.project.localhost`). No other device is given such a
/// name, so the address alone says that a sandbox is behind it.
pub fn sandbox_preview_label(device_id: &str) -> Option<String> {
    preview_label_id(device_id).map(|id| format!("{PREVIEW_LABEL_PREFIX}{id}"))
}

/// Whether a preview's device label is one only a sandbox gets.
pub fn is_sandbox_preview_label(label: &str) -> bool {
    label.starts_with(PREVIEW_LABEL_PREFIX)
}

/// Whether `label` is `device_id`'s. A number after it keeps two apart whose
/// ids begin alike.
pub fn sandbox_has_preview_label(device_id: &str, label: &str) -> bool {
    sandbox_preview_label(device_id).is_some_and(|own| {
        label.strip_prefix(own.as_str()).is_some_and(|rest| {
            rest.is_empty()
                || rest.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    #[serde(default)]
    pub provider: BoxProvider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<BoxStep>,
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
            agent_id: Some("research".into()), chat_id: None, space_id: None, provider: BoxProvider::Local, step: None,
            state: SandboxState::Failed,
            error: Some("Turn on virtualization".into()),
            created_at: 5,
        };
        let sent = serde_json::to_value(SandboxesState { unavailable: None, sandboxes: vec![kept.clone()] }).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({ "sandboxes": [{
                "deviceId": "sbx-1", "agentId": "research", "provider":"local", "state": "failed",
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
    fn a_sandboxs_previews_carry_a_name_no_other_device_has() {
        let id = "sbx-0B6d7c1e-2f0a-4c55-9d1b-7a3e5f0c9d21";
        assert_eq!(sandbox_preview_label(id).as_deref(), Some("box-0b6d7c1e2f0a"));
        for label in ["box-0b6d7c1e2f0a", "box-0b6d7c1e2f0a-2"] {
            assert!(is_sandbox_preview_label(label) && sandbox_has_preview_label(id, label), "{label}");
        }
        for label in ["box-0b6d7c1e2f0b", "box-0b6d7c1e2f0a-", "box-0b6d7c1e2f0a-x", "box-0b6d7c1e2f0a2", "box"] {
            assert!(!sandbox_has_preview_label(id, label), "{label}");
        }
        for id in ["desk", "sbx-", "sbx-../x", "cloud-1"] {
            assert_eq!(sandbox_preview_label(id), None, "{id}");
        }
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

pub const BOXES_CAPABILITY: &str = "boxes-v1";

/// Passes the person's other devices on to the ports of the Boxes it keeps.
pub const BOX_RELAY_CAPABILITY: &str = "box-relay-v1";

pub fn is_chat_machine(id: &str) -> bool {
    id.starts_with(crate::CLOUD_DEVICE_PREFIX) || is_sandbox_device(id)
}

pub mod box_methods {
    pub const WATCH_BOXES: &str = "WatchBoxes";
    pub const LIST_BOXES: &str = "ListBoxes";
    pub const BOX_ACTION: &str = "BoxAction";
    pub const COPY_BOX_BRANCH: &str = "CopyBoxBranch";
    pub const PREPARE_BOXES: &str = "PrepareBoxes";
    pub const SET_BOX_SETTINGS: &str = "SetBoxSettings";
    pub const SET_CUBICLE_TOKEN: &str = "SetCubicleToken";
    pub const REMOVE_CUBICLE_TOKEN: &str = "RemoveCubicleToken";
    pub const ALL: &[&str] = &[WATCH_BOXES, LIST_BOXES, BOX_ACTION, COPY_BOX_BRANCH, PREPARE_BOXES,
        SET_BOX_SETTINGS, SET_CUBICLE_TOKEN, REMOVE_CUBICLE_TOKEN];
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxProvider {
    #[default]
    Local,
    Cubicle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxStep { Runtime, Template, Machine, Project, Engine }

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBox {
    pub provider: BoxProvider,
    pub carry_changes: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxSettings {
    pub cpus: usize,
    pub memory_mb: u64,
    pub idle_minutes: u32,
    pub carry_env_files: bool,
    pub carry_logins_to_cubicle: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxesState {
    /// Which workspace's these are, as an opaque word: a computer keeps apart
    /// what it holds for the Boxes of each, and a list from one says nothing
    /// of another's.
    #[serde(default)]
    pub scope: String,
    pub local: LocalBoxes,
    pub cubicle: CubicleState,
    pub settings: BoxSettings,
    pub boxes: Vec<Sandbox>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBoxes {
    pub max_cpus: usize,
    pub max_memory_mb: u64,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub prepared: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preparing: Option<BoxProgress>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoxProgress {
    pub step: BoxStep,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct CubicleState {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
