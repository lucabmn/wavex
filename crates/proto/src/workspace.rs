use serde::{Deserialize, Serialize};

pub mod capabilities {
    pub const CHAT_MOVE_V1: &str = "chat-move-v1";
    pub const COMPOSER_REFERENCES_V1: &str = "composer-references-v1";
    pub const MESSAGE_QUEUE_V1: &str = "message-queue-v1";
    pub const MESSAGE_QUEUE_ACTIONS_V1: &str = "message-queue-actions-v1";
    pub const MESSAGE_QUEUE_ATTACHMENTS_V1: &str = "message-queue-attachments-v1";
    pub const MESSAGE_QUEUE_CLEAN_ATTACHMENT_TEXT_V1: &str =
        "message-queue-clean-attachment-text-v1";
    pub const MESSAGE_QUEUE_EDIT_LEASE_V1: &str = "message-queue-edit-lease-v1";
    pub const HARNESS_UPDATES_V1: &str = "harness-updates-v1";
    pub const PROJECTLESS_SCRATCH_V1: &str = "projectless-scratch-v1";
    pub const SIDEBAR_SECTION_ORDER_V1: &str = "sidebar-section-order-v1";
    pub const DESKTOP_NOTIFICATIONS_V1: &str = "desktop-notifications-v1";
    pub const PROVIDER_SWITCH_V1: &str = "provider-switch-v1";
    pub const BACKGROUND_TASKS_V1: &str = "background-tasks-v1";
    pub const ZGX_INTERFACE_V1: &str = "zgx-interface-v1";
    pub const UPDATE_ABILITY_V1: &str = "update-ability-v1";
    pub const ATTACHMENT_STORE_V1: &str = "attachment-store-v1";

    pub const ASYNC_DELEGATION_V1: &str = "async-delegation-v1";

    /// Persistent agents (`crate::agents`): a device that advertises it runs
    /// them, and an agent is only ever at home on one that does.
    pub const AGENTS_V1: &str = crate::agents::AGENTS_CAPABILITY;
    /// Advertised only by a personal engine that can manage Cloud agents.
    pub const CLOUD_AGENTS_V1: &str = "cloud-agents-v1";

    /// Routines (`crate::routines`): a device that keeps and fires the
    /// routines of the agents that run on it.
    pub const ROUTINES_V1: &str = crate::routines::ROUTINES_CAPABILITY;
    pub const ROUTINES_V2: &str = "routines-v2";

    /// The project device prepares fresh worktrees before the chat starts.
    pub const WORKTREE_ENVIRONMENT_V1: &str = "worktree-environment-v1";

    /// Requests to change agents (`crate::agent_requests`): a device that
    /// takes them from its agents and applies the ones the person approves.
    pub const AGENT_REQUESTS_V1: &str = crate::agent_requests::AGENT_REQUESTS_CAPABILITY;
    /// Personal holders can verify a revision when answering an agent or MCP request.
    pub const REQUEST_REVIEW_V1: &str = "request-review-v1";

    /// Integrations (`crate::integrations`): a device that lists and connects
    /// the person's accounts in other services and runs their tools.
    pub const INTEGRATIONS_V1: &str = crate::integrations::INTEGRATIONS_CAPABILITY;

    /// Voice calls for one agent or one chat (`crate::voice::remote`): a
    /// device that answers `PrepareVoiceTargetV1`.
    pub const VOICE_TARGET_V1: &str = crate::voice::remote::TARGET_CAPABILITY;

    /// Sandbox machines (`crate::sandbox`). Not in `CURRENT` yet: a device
    /// advertises it once it can run one.
    pub const SANDBOX_DEVICE_V1: &str = crate::sandbox::SANDBOX_CAPABILITY;

    /// A team's agents (`crate::team`). Not in `CURRENT`: an engine says it
    /// where it holds: one that is a team's device, in its own device row,
    /// and one that keeps the team of the person's organization beside
    /// their own registry (`crate::team_state`), there and in `EngineInfo`.
    pub const TEAM_AGENTS_V1: &str = crate::team::TEAM_AGENTS_CAPABILITY;

    /// Opens its loopback ports to the person's other devices
    /// (`WatchDevicePort`).
    pub const DEVICE_PORTS_V1: &str = "device-ports-v1";
    pub const CHAT_GOALS_V1: &str = "chat-goals-v1";
    pub const CHAT_COMPARE_V1: &str = "chat-compare-v1";
    pub const CHAT_LIMITS_V1: &str = "chat-limits-v1";
    pub const USAGE_HUBS_SHARE_V1: &str = "usage-hubs-share-v1";

    /// Device-hosted pull request care and agent reviews.
    pub const PR_GUIDE_V1: &str = "pr-guide-v1";
    pub const PR_CARE_V1: &str = "pr-care-v1";
    pub const CHAT_REWIND_V1: &str = "chat-rewind-v1";

    #[test]
    fn current_advertises_pr_care() {
        assert!(current().iter().any(|name| name == "pr-care-v1"));
        assert!(current().iter().any(|name| name == "pr-guide-v1"));
    }

    pub const CURRENT: &[&str] = &[
        CHAT_MOVE_V1,
        COMPOSER_REFERENCES_V1,
        MESSAGE_QUEUE_V1,
        MESSAGE_QUEUE_ACTIONS_V1,
        MESSAGE_QUEUE_ATTACHMENTS_V1,
        MESSAGE_QUEUE_CLEAN_ATTACHMENT_TEXT_V1,
        MESSAGE_QUEUE_EDIT_LEASE_V1,
        HARNESS_UPDATES_V1,
        PROJECTLESS_SCRATCH_V1,
        SIDEBAR_SECTION_ORDER_V1,
        PROVIDER_SWITCH_V1,
        BACKGROUND_TASKS_V1,
        ZGX_INTERFACE_V1,
        UPDATE_ABILITY_V1,
        ATTACHMENT_STORE_V1,
        crate::voice::remote::CAPABILITY,
        AGENTS_V1,
        ROUTINES_V1,
        ROUTINES_V2,
        WORKTREE_ENVIRONMENT_V1,
        PR_CARE_V1,
        CHAT_REWIND_V1,
        PR_GUIDE_V1,
        AGENT_REQUESTS_V1,
        INTEGRATIONS_V1,
        VOICE_TARGET_V1,
        DEVICE_PORTS_V1,
        CHAT_GOALS_V1,
        CHAT_COMPARE_V1,
        CHAT_LIMITS_V1,
        USAGE_HUBS_SHARE_V1,
    ];

    pub fn current() -> Vec<String> {
        CURRENT.iter().map(|value| (*value).to_string()).collect()
    }
}

pub const KEEP_CHATS_LOCAL_FILE: &str = "keep-chats-local";

pub fn keeps_chats_local(data_dir: &std::path::Path) -> bool {
    data_dir.join(KEEP_CHATS_LOCAL_FILE).exists()
}

pub fn set_keep_chats_local(data_dir: &std::path::Path, on: bool) -> std::io::Result<()> {
    let marker = data_dir.join(KEEP_CHATS_LOCAL_FILE);
    if on {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(marker, b"")
    } else {
        match std::fs::remove_file(marker) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceScope {
    Local,
    Synced,
    Development,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub device_id: String,
    pub workspace_scope: WorkspaceScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_sdk_version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

impl EngineInfo {
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|value| value == capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_scope_uses_wire_safe_names() {
        for (scope, encoded) in [
            (WorkspaceScope::Local, "\"local\""),
            (WorkspaceScope::Synced, "\"synced\""),
            (WorkspaceScope::Development, "\"development\""),
        ] {
            assert_eq!(serde_json::to_string(&scope).unwrap(), encoded);
            assert_eq!(
                serde_json::from_str::<WorkspaceScope>(encoded).unwrap(),
                scope
            );
        }
    }

    #[test]
    fn engine_info_uses_camel_case_fields() {
        let info = EngineInfo {
            device_id: "device-1".into(),
            workspace_scope: WorkspaceScope::Local,
            cursor_sdk_version: Some("1.0.31".into()),
            capabilities: capabilities::current(),
            build: None,
        };
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::json!({
                "deviceId": "device-1",
                "workspaceScope": "local",
                "cursorSdkVersion": "1.0.31",
                "capabilities": [
                    "chat-move-v1",
                    "composer-references-v1",
                    "message-queue-v1",
                    "message-queue-actions-v1",
                    "message-queue-attachments-v1",
                    "message-queue-clean-attachment-text-v1",
                    "message-queue-edit-lease-v1",
                    "harness-updates-v1",
                    "projectless-scratch-v1",
                    "sidebar-section-order-v1",
                    "provider-switch-v1",
                    "background-tasks-v1",
                    "zgx-interface-v1",
                    "update-ability-v1",
                    "attachment-store-v1",
                    "voice-client-media-v1",
                    "agents-v1",
                    "routines-v1",
                    "routines-v2",
                    "worktree-environment-v1",
                    "pr-care-v1",
                    "chat-rewind-v1",
                    "pr-guide-v1",
                    "agent-requests-v1",
                    "integrations-v1",
                    "voice-target-v1",
                    "device-ports-v1",
                    "chat-goals-v1",
                    "chat-compare-v1",
                    "chat-limits-v1",
                    "usage-hubs-share-v1"
                ],
            })
        );
    }

    #[test]
    fn old_engine_info_defaults_to_no_capabilities() {
        let info: EngineInfo = serde_json::from_value(serde_json::json!({
            "deviceId": "old",
            "workspaceScope": "synced"
        }))
        .unwrap();
        assert!(info.capabilities.is_empty());
        assert!(info.cursor_sdk_version.is_none());
        assert!(!info.supports(capabilities::MESSAGE_QUEUE_V1));
        assert!(!info.supports(capabilities::COMPOSER_REFERENCES_V1));
    }
}
