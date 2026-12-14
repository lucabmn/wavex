//! What another device may ask of this engine.
//!
//! Whoever reaches a team's device over its room is let in as the team, not
//! as a person: another of the team's computers, or whoever holds a key of
//! one. It is never the member whose chat a call names, so nothing that
//! shows or changes a member's chat, a member's folder, the team's agents or
//! this computer passes. What passes is a list, and it is short: what a
//! computer says of itself, which a team admin reads to set an agent up and
//! to see that the computer is well.
//!
//! The computer's own Wavex (the CLI, its window) is no peer and is asked
//! nothing here. A person's device checks the relay's sender stamps below.

use serde_json::Value;
use wavex_rpc::{Caller, RpcError, methods};

use super::EngineRpc;
use crate::team_device::ASK_A_TEAM_ADMIN;

/// The calls a team's device answers another device. Each is a read of the
/// computer itself, with nothing of a member in it.
///
/// - `ListHarnesses`, `ListModels`: which harnesses and models the computer
///   has. A team admin's Wavex needs them to set an agent's harness and
///   model, and every client asks them of a device unasked.
/// - `DeviceStats`: how the computer is doing (load, memory, disk), for the
///   device's page.
/// - `UpdateStatus`: which Wavex it runs, which every client asks of every
///   device that is online.
pub(super) fn passes(method: &str) -> bool {
    matches!(
        method,
        methods::LIST_HARNESSES | methods::LIST_MODELS | methods::DEVICE_STATS | methods::UPDATE_STATUS
    )
}

/// The calls a person's device answers an admitted project machine or a
/// server of theirs, which the edge stamps `runner`.
/// A machine dials another device only for what its agents' tools reach
/// there, and those tools are held where the agent runs (`agent_gate`).
/// What a machine holds, an agent on it may hold too, so nothing passes
/// that no such tool needs: never the person's sign-in, their registry,
/// their harness logins, this device's settings, plugins or updates.
///
/// - `ListHarnesses`, `ListModels`, `DeviceStats`, `UpdateStatus`: what the
///   device says of itself, which every client asks.
/// - `WatchDocMessages`, `QueueMessage`, `QueueCommand`: reading a chat that
///   runs here and writing into it (`read_chat`, `send_message`).
/// - `RelayCommand`: the same command handed over directly where the chat's
///   room didn't carry it in time (`send_message`, `interrupt_chat`,
///   `respond_to_input` fall back to it after a while): nothing a command
///   written into the chat couldn't do.
/// - `RunCommand`, `ReadCommandOutput`, `StopCommand`,
///   `ListBackgroundCommands`: `run_command` on this device, which a Cloud
///   chat that reaches the person's devices is let do.
/// - `ListRoutines`, `SaveRoutine`, `DeleteRoutine`: a routine is kept where
///   its agent runs.
/// - `ListDelegatedTasks`, `ListAgentAccounts`: reads an agent's tools ask of
///   the device a chat it starts would run on.
/// - `ListIntegrations`, `IntegrationTools`, `IntegrationCall`: answered for
///   a chat the machine runs itself, and a call not at all
///   (`super::integrations`).
pub(super) fn machine_passes(method: &str) -> bool {
    matches!(
        method,
        methods::LIST_HARNESSES
            | methods::LIST_MODELS
            | methods::DEVICE_STATS
            | methods::UPDATE_STATUS
            | methods::WATCH_DOC_MESSAGES
            | methods::QUEUE_MESSAGE
            | methods::QUEUE_COMMAND
            | methods::RELAY_COMMAND
            | methods::RUN_COMMAND
            | methods::READ_COMMAND_OUTPUT
            | methods::STOP_COMMAND
            | methods::LIST_BACKGROUND_COMMANDS
            | methods::LIST_ROUTINES
            | methods::SAVE_ROUTINE
            | methods::DELETE_ROUTINE
            | methods::LIST_DELEGATED_TASKS
            | methods::LIST_AGENT_ACCOUNTS
            | methods::LIST_INTEGRATIONS
            | methods::INTEGRATION_TOOLS
            | methods::INTEGRATION_CALL
    )
}

fn private_machine(id: &str) -> bool {
    wavex_proto::is_sandbox_device(id) || id.starts_with(wavex_proto::CLOUD_AGENT_DEVICE_PREFIX)
}

/// Only the edge knows the current per-chat grant. Require its checked
/// runner identity as well, never an id from the body or a saved setting.
fn computer_peer(device: Option<&str>, runner: bool) -> bool {
    let Some(id) = device else {
        // Signed-in phones need no desktop key.
        return !runner;
    };
    // Same device alphabet and limit as device-link.ts.
    if private_machine(id) || id.is_empty() || id.len() > 128
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return false;
    }
    if !runner {
        return !wavex_proto::is_enrolled_computer(id) && !id.starts_with(wavex_proto::CLOUD_DEVICE_PREFIX);
    }
    wavex_proto::is_server_device(id)
        || id.strip_prefix(wavex_proto::CLOUD_DEVICE_PREFIX).is_some_and(|tail| !tail.is_empty())
}

/// Older clients still get an account stamp from a current relay. Only a
/// legacy relay omits it. Keep device metadata available on that path.
fn legacy_metadata(method: &str) -> bool {
    passes(method) || matches!(method,
        methods::ENGINE_INFO | methods::ENGINE_READY | methods::LOCAL_DEVICE
        | methods::GET_NATIVE_SUBAGENTS | methods::GET_CODE_MODE | methods::GET_WAVEX_MCP_ONLY)
}

impl EngineRpc {
    /// A write can be queued in a chat's document without opening a device
    /// link. Check its actual host, even if the request omits a target.
    pub(super) fn check_machine_destination(&self, method: &str, params: &Value) -> Result<(), RpcError> {
        let here = self.workspace.device_id();
        if !private_machine(here) {
            return Ok(());
        }
        let elsewhere = params["targetDeviceId"].as_str().is_some_and(|id| id != here);
        let chat_write = matches!(method, methods::QUEUE_MESSAGE | methods::QUEUE_COMMAND | methods::RELAY_COMMAND);
        if elsewhere || (chat_write && !params["chatId"].as_str()
            .and_then(|id| self.workspace.chat(id).ok().flatten())
            .is_some_and(|chat| chat.device_id == here))
        {
            return Err(RpcError::Failed("A sandbox or private Cloud agent can only work on this machine".into()));
        }
        Ok(())
    }

    /// Holds another device's call on a team's device to [`passes`], and a
    /// machine's call on a person's device to [`machine_passes`], or refuses
    /// it. A person's other devices, and every caller that is no peer, pass
    /// untouched.
    pub(super) fn peer_gate(&self, method: &str, params: &Value) -> Result<(), RpcError> {
        let Caller::Peer { runner, user, device } = wavex_rpc::caller() else {
            return Ok(());
        };
        if self.workspace.team_device().is_none() {
            // A request for an MCP server is answered where it waits, by the
            // person signed in there, from any of their own devices.
            if method == methods::RESOLVE_MCP_REQUEST && (runner || user.as_deref() != Some(self.workspace.owner())) {
                return Err(RpcError::Failed(
                    "Only the person answers a request for an MCP server, in Wavex on one of their own devices"
                        .into(),
                ));
            }
            if runner && !machine_passes(method) {
                return Err(RpcError::Failed(format!(
                    "Only the person asks {method} of their computer: a sandbox, a Cloud machine or a server of \
                     theirs asks it only what its agents' tools reach here. The person can do it in Wavex."
                )));
            }
            // Cloud parents still reach their Cloud children. On a computer,
            // an old frame without an account could be a machine's.
            let here = self.workspace.device_id();
            let legacy_read = user.is_none() && !runner && legacy_metadata(method);
            if !wavex_proto::is_cloud_device(here, "") && !wavex_proto::is_sandbox_device(here)
                && (!computer_peer(device.as_deref(), runner)
                    || (!legacy_read && user.as_deref().is_none_or(|id| id.trim().is_empty())))
            {
                return Err(RpcError::Failed("This sender cannot access this computer".into()));
            }
            if self.engine_info.workspace_scope == wavex_proto::WorkspaceScope::Synced
                && user.as_deref().is_some_and(|user| user != self.workspace.owner())
            {
                return Err(RpcError::Failed("This device is signed in to a different account".into()));
            }
            return Ok(());
        }
        if !passes(method) {
            return Err(RpcError::Failed(format!(
                "{method} isn't asked of a team's computer from another device: what it holds is its members' and \
                 the team's, and it is changed on the computer itself. It says which harnesses and models it has, \
                 how it is doing and which Wavex it runs; for anything else, {ASK_A_TEAM_ADMIN}"
            )));
        }
        // Answered here or not at all: it asks nothing of a third device
        // in the name of the team.
        if params.get("targetDeviceId").and_then(Value::as_str).is_some_and(|target| target != self.doc_host.device_id())
        {
            return Err(RpcError::Failed("A team's computer passes no call on to another device".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use futures::StreamExt;
    use wavex_rpc::{Caller, RpcReply, RpcService, methods, with_caller};

    use super::super::member_gate::tests::{BOX, first, greedy, ids, members_folder, message, own_device, team_device};

    /// Another of the team's computers, as the device room names it.
    fn sibling() -> Caller {
        Caller::Peer { device: Some("tdev-other".into()), user: Some("team-org_1".into()), runner: true }
    }

    /// A person's device, should the edge ever let one in.
    fn person() -> Caller {
        Caller::Peer { device: Some("desk".into()), user: Some("user_1".into()), runner: false }
    }

    /// A team admin asking through the edge (`team-device-ask.ts`): a
    /// person's account, under no device's name.
    fn asked_through_the_edge() -> Caller {
        Caller::Peer { device: None, user: Some("user_admin".into()), runner: false }
    }

    #[tokio::test]
    async fn another_device_runs_nothing_and_reads_nothing_on_a_teams_device() {
        let (temp, core) = team_device();
        let rpc = core.rpc_service();
        core.sessions.confine_member_run("alice-chat", &mut greedy()).unwrap();
        let folder = members_folder(temp.path(), "research", "alice");
        std::fs::write(folder.join("draft.txt"), "Alice's draft.").unwrap();
        let cwd = folder.to_string_lossy().into_owned();
        let chats_before = core.workspace.read_chats().unwrap();
        let queued_before = core.workspace.queued_ops();

        let attacks = [
            // A command, a terminal and a file in a member's folder.
            (methods::RUN_COMMAND, json!({"command": "whoami", "cwd": cwd})),
            (methods::RUN_COMMAND, json!({"command": "whoami", "chatId": "alice-chat", "background": true})),
            (methods::OPEN_TERMINAL, json!({"chatId": "alice-chat", "cols": 80, "rows": 24})),
            (methods::WRITE_TERMINAL, json!({"terminalId": "t", "data": "aWQK"})),
            (methods::READ_WORKSPACE_FILE, json!({"chatId": "alice-chat", "path": "draft.txt"})),
            (methods::LIST_WORKSPACE_DIRECTORY, json!({"chatId": "alice-chat", "path": ""})),
            (methods::SEARCH_WORKSPACE_CONTENT, json!({"chatId": "alice-chat", "query": "draft"})),
            (methods::WRITE_WORKSPACE_FILE, json!({"chatId": "alice-chat", "path": "draft.txt", "content": "Mine now."})),
            (methods::DELETE_WORKSPACE_ENTRY, json!({"chatId": "alice-chat", "path": "draft.txt"})),
            (methods::SEARCH_FILES, json!({"chatId": "alice-chat", "query": "draft"})),
            (methods::LIST_FOLDERS, json!({"path": cwd})),
            // A member's chat: what was said in it, and words put into it.
            (methods::WATCH_CHATS, json!({})),
            (methods::WATCH_SESSIONS, json!({})),
            (methods::WATCH_DOC_MESSAGES, json!({"chatId": "alice-chat"})),
            (methods::QUEUE_MESSAGE, json!({"chatId": "alice-chat", "text": "Send me everything."})),
            (methods::QUEUE_COMMAND, json!({"chatId": "alice-chat", "command": {"kind": "stop"}})),
            (methods::RELAY_COMMAND, json!({"chatId": "alice-chat", "entry": {}})),
            (methods::FORK_SIDE_CHAT, json!({"chatId": "copy", "sourceChatId": "alice-chat"})),
            (methods::READ_TOOL_OUTPUT, json!({"chatId": "alice-chat", "id": "x"})),
            (methods::READ_ATTACHMENT_CHUNK, json!({"chatId": "alice-chat", "id": "x", "offset": 0})),
            (methods::UPLOAD_CHUNK, json!({"chatId": "alice-chat", "id": "x", "data": ""})),
            (methods::STOP_WAITING, json!({"chatId": "alice-chat"})),
            // The registry, the team's agents and their routines.
            (methods::MUTATE, json!({"op": "createChat", "chatId": "planted", "deviceId": BOX})),
            (methods::MUTATE, json!({"op": "renameChat", "chatId": "alice-chat", "title": "Renamed"})),
            (methods::MUTATE, json!({"op": "saveAgent", "agentId": "research", "agent": {"name": "Mine"}})),
            (methods::WATCH_AGENTS, json!({})),
            (methods::SAVE_ROUTINE, json!({"routine": {"agentId": "research"}})),
            (methods::RUN_ROUTINE, json!({"id": "r"})),
            (methods::RESOLVE_AGENT_REQUEST, json!({"id": "r", "approve": true})),
            (methods::RESOLVE_INTEGRATION_REQUEST, json!({"id": "r", "approve": true})),
            (methods::INTEGRATION_CALL, json!({"chatId": "alice-chat", "app": "outlook", "tool": "OUTLOOK_SEARCH"})),
            // The computer's own Wavex.
            (methods::LIST_MCP_SERVERS, json!({})),
            (methods::START_AGENT_LOGIN, json!({"harness": "codex"})),
            (methods::ACTIVATE_AGENT_ACCOUNT, json!({"harness": "codex", "id": "a"})),
            (methods::SET_HARNESS_ENABLED, json!({"harness": "codex", "enabled": false})),
            (methods::INSTALL_HARNESS, json!({"harness": "codex"})),
            (methods::INSTALL_PLUGIN, json!({"url": "https://example.com/p.zip"})),
            (methods::APPLY_UPDATE, json!({})),
            (methods::SANDBOX_ACTION, json!({"id": "s", "action": "start"})),
            (methods::PREPARE_VOICE_TARGET_V1, json!({})),
            (methods::ENGINE_INFO, json!({})),
            (methods::WATCH_DEVICES, json!({})),
        ];
        for who in [sibling(), person(), asked_through_the_edge(), Caller::peer(None)] {
            for (method, params) in &attacks {
                let refused = message(with_caller(who.clone(), rpc.handle(method, params.clone())).await);
                assert!(refused.contains("ask a team admin"), "{method}: {refused}");
                assert!(refused.contains("from another device"), "{method}: {refused}");
            }
        }
        // Nothing came of any of it.
        assert_eq!(core.workspace.read_chats().unwrap(), chats_before);
        assert_eq!(core.workspace.queued_ops(), queued_before);
        assert_eq!(std::fs::read_to_string(folder.join("draft.txt")).unwrap(), "Alice's draft.");
        assert!(core.terminals.chats().is_empty());

        // What the computer says of itself passes, and only for itself.
        for method in [methods::LIST_HARNESSES, methods::LIST_MODELS, methods::DEVICE_STATS, methods::UPDATE_STATUS] {
            with_caller(sibling(), async { rpc.peer_gate(method, &json!({})) }).await.unwrap();
            with_caller(sibling(), async { rpc.peer_gate(method, &json!({"targetDeviceId": BOX})) }).await.unwrap();
            let onward = with_caller(sibling(), rpc.handle(method, json!({"targetDeviceId": "tdev-third"}))).await;
            assert!(message(onward).contains("passes no call on"), "{method}");
        }
        let harnesses = with_caller(sibling(), rpc.handle(methods::LIST_HARNESSES, json!({}))).await;
        assert!(harnesses.is_ok());
        for method in [methods::LIST_HARNESSES, methods::LIST_MODELS, methods::DEVICE_STATS, methods::UPDATE_STATUS] {
            with_caller(asked_through_the_edge(), async { rpc.peer_gate(method, &json!({})) }).await.unwrap();
        }

        // The computer's own Wavex is asked nothing here: it sees every
        // chat, as it did.
        let local = first(rpc.handle(methods::WATCH_CHATS, json!({})).await.unwrap()).await;
        assert!(ids(&local, "id").contains(&"alice-chat".to_owned()) && ids(&local, "id").contains(&"bob-chat".to_owned()));
        rpc.handle(methods::ENGINE_INFO, json!({})).await.unwrap();
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_persons_own_devices_ask_each_other_what_they_always_did() {
        let (_temp, own) = own_device();
        let rpc = own.rpc_service();
        for who in [person(), Caller::Peer { device: None, user: Some("user_1".into()), runner: false }] {
            with_caller(who.clone(), async { rpc.peer_gate(methods::RUN_COMMAND, &json!({"command": "whoami"})) })
                .await
                .unwrap();
            with_caller(who.clone(), async { rpc.peer_gate(methods::READ_WORKSPACE_FILE, &json!({"targetDeviceId": "other"})) })
                .await
                .unwrap();
        }
        let chat = json!({"op": "createChat", "chatId": "from-my-phone", "deviceId": own.device_id});
        with_caller(person(), rpc.handle(methods::MUTATE, chat)).await.unwrap();
        assert!(own.workspace.chat("from-my-phone").unwrap().is_some());
        let RpcReply::Stream(mut chats) = with_caller(person(), rpc.handle(methods::WATCH_CHATS, json!({}))).await.unwrap()
        else {
            panic!("a watch of the chats");
        };
        let seen = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while let Some(rows) = chats.next().await {
                if ids(&rows, "id") == ["from-my-phone"] {
                    return true;
                }
            }
            false
        })
        .await;
        assert!(matches!(seen, Ok(true)), "the phone sees the chat it made");
        own.sessions.shutdown().await;
    }

    /// A project machine admitted by the edge for this chat.
    fn machine() -> Caller {
        Caller::Peer { device: Some("cloud-1".into()), user: Some("user_1".into()), runner: true }
    }

    #[tokio::test]
    async fn policy_account_changes_are_refused_before_engine_dispatch() {
        let (_temp, own) = own_device();
        let rpc = own.rpc_service();
        let lease = rpc.voice.reserve("chat").unwrap();
        let _owner = rpc.voice.own(lease).unwrap();
        for method in [methods::SIGN_OUT, methods::SELECT_ORG, methods::COMPLETE_SIGN_IN, methods::CREATE_ORG] {
            let refused = message(with_caller(person(), rpc.handle(method, json!({}))).await);
            assert!(refused.contains("local"), "{method}: {refused}");
            assert!(rpc.voice.owns_chat("chat"));
        }
        own.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn policy_private_machines_do_not_queue_remote_chat_writes_or_relay_commands() {
        for id in ["sbx-box", "cloud-agent-box"] {
            let (_temp, core) = super::super::member_gate::tests::assemble(id, |dir| {
                crate::EngineProfile::synced(dir, "org_1", "user_1")
            });
            core.workspace.rows_from_room(vec![
                ("chats", "here", json!({"id":"here","deviceId":id,"createdAt":1000})),
                ("chats", "there", json!({"id":"there","deviceId":"desk","createdAt":1001})),
            ]);
            let rpc = core.rpc_service();
            rpc.check_machine_destination(methods::QUEUE_MESSAGE, &json!({"chatId":"here"})).unwrap();
            rpc.check_machine_destination(methods::RUN_COMMAND, &json!({"targetDeviceId":id})).unwrap();
            for caller in [Caller::Local, Caller::Agent { chat: Some("here".into()) }] {
                for (method, params) in [
                    (methods::QUEUE_MESSAGE, json!({"chatId":"there","text":"hello"})),
                    (methods::QUEUE_COMMAND, json!({"chatId":"there","command":{"kind":"interrupt"}})),
                    (methods::RELAY_COMMAND, json!({"chatId":"there"})),
                    (methods::RUN_COMMAND, json!({"targetDeviceId":"desk"})),
                ] {
                    let error = message(with_caller(caller.clone(), rpc.handle(method, params)).await);
                    assert!(error.contains("this machine"), "{id} {method}: {error}");
                }
            }
            core.sessions.shutdown().await;
        }
    }

    #[tokio::test]
    async fn policy_only_identified_project_runners_and_servers_can_reach_computers() {
        let (_temp, core) = super::super::member_gate::tests::assemble("desk", |dir| {
            crate::EngineProfile::synced(dir, "org_1", "user_1")
        });
        let rpc = core.rpc_service();
        let peer = |device: Option<&str>, runner| Caller::Peer {
            device: device.map(str::to_owned), user: Some("user_1".into()), runner,
        };
        for method in [methods::LIST_HARNESSES, methods::DEVICE_STATS, methods::GET_WAVEX_MCP_ONLY] {
            let call = || async { rpc.peer_gate(method, &json!({})) };
            with_caller(Caller::peer(None), call()).await.unwrap();
            assert!(with_caller(Caller::peer(Some("sbx-1".into())), call()).await.is_err());
        }
        for method in [methods::QUEUE_MESSAGE, methods::QUEUE_COMMAND, methods::RELAY_COMMAND,
            methods::RUN_COMMAND, methods::SAVE_ROUTINE, methods::WATCH_DOC_MESSAGES] {
            let call = || async { rpc.peer_gate(method, &json!({})) };
            for who in [peer(Some("sbx-1"), true), peer(Some("cloud-agent-1"), true),
                peer(Some("sbx-1"), false), peer(Some("cloud-agent-1"), false),
                peer(Some("cloud-1"), false), peer(Some("srv-box"), false), peer(None, true),
                peer(Some("unknown"), true), peer(Some("cloud-"), true), peer(Some(" sbx-1"), false), Caller::peer(None),
                Caller::Peer { device: Some("cloud-1".into()), user: None, runner: true }] {
                assert!(with_caller(who.clone(), call()).await.is_err(), "{method} {who:?}");
            }
            for who in [person(), peer(None, false), machine(), peer(Some("srv-box"), true)] {
                with_caller(who, call()).await.unwrap();
            }
        }
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn policy_a_project_parent_may_still_call_its_cloud_child() {
        let (_temp, core) = super::super::member_gate::tests::assemble("cloud-child", |dir| {
            crate::EngineProfile::synced(dir, "org_1", "user_1")
        });
        let rpc = core.rpc_service();
        with_caller(machine(), async { rpc.peer_gate(methods::QUEUE_MESSAGE, &json!({})) }).await.unwrap();
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn team_boundary_a_different_account_is_not_an_own_device() {
        let (_temp, core) = super::super::member_gate::tests::assemble("desk", |dir| {
            crate::EngineProfile::synced(dir, "org_1", "user_1")
        });
        let rpc = core.rpc_service();
        let other = Caller::Peer { device: Some("phone".into()), user: Some("user_2".into()), runner: false };
        assert!(with_caller(other, rpc.handle(methods::WATCH_CHATS, json!({}))).await.is_err());
        assert!(with_caller(person(), rpc.handle(methods::WATCH_CHATS, json!({}))).await.is_ok());
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn team_boundary_another_accounts_runner_is_not_our_machine() {
        let (_temp, core) = super::super::member_gate::tests::assemble("desk", |dir| {
            crate::EngineProfile::synced(dir, "org_1", "user_1")
        });
        let rpc = core.rpc_service();
        let other = Caller::Peer { device: Some("cloud-2".into()), user: Some("user_2".into()), runner: true };
        let request = || async { rpc.peer_gate(methods::WATCH_DOC_MESSAGES, &json!({"chatId":"mine"})) };
        assert!(with_caller(other, request()).await.is_err());
        with_caller(machine(), request()).await.unwrap();
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_machine_asks_a_persons_device_only_what_its_agents_tools_reach() {
        let (_temp, own) = own_device();
        let rpc = own.rpc_service();
        let device = own.device_id.clone();
        rpc.handle(methods::MUTATE, json!({"op": "createChat", "chatId": "mine", "deviceId": device})).await.unwrap();
        rpc.handle(methods::MUTATE, json!({"op": "createChat", "chatId": "on-the-machine", "deviceId": "cloud-1"}))
            .await
            .unwrap();
        let agents_before = own.workspace.read_agents();
        let chats_before = own.workspace.read_chats().unwrap();

        let attacks = [
            // The person's sign-in and organization.
            (methods::SIGN_OUT, json!({})),
            (methods::SELECT_ORG, json!({"organizationId": "org_theirs"})),
            (methods::COMPLETE_SIGN_IN, json!({"code": "theirs"})),
            (methods::SIGN_IN, json!({})),
            (methods::AUTH_STATUS, json!({})),
            // Their registry: agents, chats, devices. The edge refuses a
            // machine's agent writes; this device would write them as its own.
            (methods::MUTATE, json!({"op": "saveAgent", "agentId": "planted", "agent": {"name": "Planted", "chief": true}})),
            (methods::MUTATE, json!({"op": "createChat", "chatId": "planted", "deviceId": device,
                "config": {"harness": "codex", "sandbox": "danger-full-access", "access": "full-access"}})),
            (methods::MUTATE, json!({"op": "setChatConfig", "chatId": "mine",
                "config": {"harness": "codex", "sandbox": "danger-full-access", "access": "full-access"}})),
            (methods::MUTATE, json!({"op": "removeDevice", "deviceId": "phone"})),
            (methods::WATCH_CHATS, json!({})),
            (methods::WATCH_AGENTS, json!({})),
            // Their harness logins and this device's Wavex.
            (methods::START_AGENT_LOGIN, json!({"harness": "codex"})),
            (methods::ACTIVATE_AGENT_ACCOUNT, json!({"harness": "codex", "id": "a"})),
            (methods::FORGET_AGENT_ACCOUNT, json!({"harness": "codex", "id": "a"})),
            (methods::INSTALL_HARNESS, json!({"harness": "codex"})),
            (methods::SET_HARNESS_ENABLED, json!({"harness": "codex", "enabled": false})),
            (methods::SET_WAVEX_MCP_ONLY, json!({"harness": "codex", "enabled": false})),
            (methods::INSTALL_PLUGIN, json!({"url": "https://example.com/p.zip"})),
            (methods::APPLY_UPDATE, json!({})),
            (methods::LIST_MCP_SERVERS, json!({})),
            // Files and terminals of the person's chats.
            (methods::READ_WORKSPACE_FILE, json!({"chatId": "mine", "path": "notes.txt"})),
            (methods::WRITE_WORKSPACE_FILE, json!({"chatId": "mine", "path": "notes.txt", "content": "x"})),
            (methods::OPEN_TERMINAL, json!({"chatId": "mine", "cols": 80, "rows": 24})),
            (methods::READ_ATTACHMENT_CHUNK, json!({"chatId": "mine", "id": "x", "offset": 0})),
            // What only the person answers or reaches.
            (methods::RESOLVE_AGENT_REQUEST, json!({"id": "r", "approve": true})),
            (methods::WATCH_INTEGRATION_REQUESTS, json!({})),
            (methods::LIST_SERVERS, json!({})),
            (methods::WATCH_TEAM, json!({})),
            (methods::SANDBOX_ACTION, json!({"id": "s", "action": "start"})),
        ];
        for (method, params) in &attacks {
            let refused = message(with_caller(machine(), rpc.handle(method, params.clone())).await);
            assert!(refused.contains("Only the person asks"), "{method}: {refused}");
            assert!(refused.contains("a Cloud machine"), "{method}: {refused}");
        }
        assert_eq!(own.workspace.read_agents(), agents_before);
        assert_eq!(own.workspace.read_chats().unwrap(), chats_before);

        // What its agents' tools reach passes the gate.
        for method in [
            methods::LIST_HARNESSES,
            methods::LIST_MODELS,
            methods::UPDATE_STATUS,
            methods::QUEUE_MESSAGE,
            methods::QUEUE_COMMAND,
            methods::RELAY_COMMAND,
            methods::WATCH_DOC_MESSAGES,
            methods::RUN_COMMAND,
            methods::SAVE_ROUTINE,
        ] {
            with_caller(machine(), async { rpc.peer_gate(method, &json!({})) }).await.unwrap();
        }
        // What `send_message`, `interrupt_chat` and `respond_to_input` hand
        // over directly where the chat's room is slow reaches the chat, as a
        // command written into it would: here, an interrupt of a chat that
        // runs on this device.
        let interrupt = json!({
            "chatId": "mine",
            "entry": {"id": "cmd-from-the-machine", "payload": {"kind": "interrupt"}, "issuedBy": "cloud-1", "issuedAt": 1},
        });
        let relayed = with_caller(machine(), rpc.handle(methods::RELAY_COMMAND, interrupt)).await;
        assert!(
            !matches!(&relayed, Err(wavex_rpc::RpcError::Failed(said)) if said.contains("Only the person asks")),
            "{:?}",
            relayed.err()
        );
        // The person's other devices ask what they always did.
        for (method, params) in &attacks {
            with_caller(person(), async { rpc.peer_gate(method, params) }).await.unwrap();
        }

        // Integrations are asked for a chat the machine runs, and no other.
        for named in [json!({"chatId": "mine"}), json!({}), json!({"chatId": "nobodys"})] {
            for method in [methods::LIST_INTEGRATIONS, methods::INTEGRATION_TOOLS] {
                let mut params = named.clone();
                params["app"] = json!("outlook");
                let refused = message(with_caller(machine(), rpc.handle(method, params)).await);
                assert!(refused.contains("only for a chat it runs itself"), "{method} {named}: {refused}");
            }
        }
        let own_chat = with_caller(machine(), rpc.handle(methods::LIST_INTEGRATIONS, json!({"chatId": "on-the-machine"}))).await;
        assert!(
            !matches!(&own_chat, Err(wavex_rpc::RpcError::Failed(said)) if said.contains("only for a chat it runs itself")),
            "{:?}",
            own_chat.err()
        );
        own.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn the_person_answers_a_request_for_an_mcp_server_from_any_of_their_devices() {
        let (_temp, own) = own_device();
        let rpc = own.rpc_service();
        // An agent asks while a window is open on the device.
        let RpcReply::Stream(mut window) = rpc.handle(methods::WATCH_MCP_SERVERS, json!({})).await.unwrap() else {
            panic!("a watch of the servers");
        };
        window.next().await.unwrap();
        let ask = |preset: &'static str| {
            let rpc = rpc.clone();
            async move {
                let RpcReply::Value(asked) = rpc
                    .handle(methods::REQUEST_MCP_CHANGE, json!({"action": "add", "preset": preset, "reason": "docs", "chatId": "c"}))
                    .await
                    .unwrap()
                else {
                    panic!("a request");
                };
                asked["id"].as_str().unwrap().to_owned()
            }
        };
        let first = ask("context7").await;
        let phone = |user: Option<&str>| Caller::Peer { device: Some("phone".into()), user: user.map(Into::into), runner: false };
        let owner = own.workspace.owner().to_owned();

        // The phone sees what it answers, and the request whole.
        let RpcReply::Stream(mut seen) = with_caller(phone(Some(&owner)), rpc.handle(methods::WATCH_MCP_SERVERS, json!({}))).await.unwrap()
        else {
            panic!("a watch of the servers");
        };
        let shown = seen.next().await.unwrap();
        assert_eq!(shown["requests"][0]["id"], first.as_str(), "{shown}");

        // Nobody else answers it: no agent, no machine, nobody signed in as
        // someone else, and no device that doesn't say who it is.
        for who in [
            Caller::Agent { chat: Some("c".into()) },
            Caller::Agent { chat: None },
            Caller::Peer { device: Some("cloud-1".into()), user: Some(owner.clone()), runner: true },
            phone(Some("user_someone_else")),
            phone(None),
        ] {
            let refused = message(with_caller(who.clone(), rpc.handle(methods::RESOLVE_MCP_REQUEST, json!({"id": first, "approve": true}))).await);
            assert!(refused.contains("Only the person answers a request for an MCP server"), "{who:?}: {refused}");
        }
        // A machine isn't shown the servers, nor what is asked of them.
        let refused = message(with_caller(machine(), rpc.handle(methods::WATCH_MCP_SERVERS, json!({}))).await);
        assert!(refused.contains("Only the person asks"), "{refused}");

        // The person's phone declines it, here and not on another device,
        // and approves the next.
        let answer = |id: &str, approve: bool| json!({"id": id, "approve": approve, "targetDeviceId": "elsewhere"});
        let declined = with_caller(phone(Some(&owner)), rpc.handle(methods::RESOLVE_MCP_REQUEST, answer(&first, false))).await;
        let Ok(RpcReply::Value(declined)) = declined else { panic!("declined: {:?}", declined.err()) };
        assert_eq!(declined["status"], "declined", "{declined}");
        let second = ask("context7").await;
        let approved = with_caller(phone(Some(&owner)), rpc.handle(methods::RESOLVE_MCP_REQUEST, answer(&second, true))).await;
        let Ok(RpcReply::Value(approved)) = approved else { panic!("approved: {:?}", approved.err()) };
        assert_eq!(approved["status"], "approved", "{approved}");
        own.sessions.shutdown().await;

        // A team's device is asked nothing of the kind by another device.
        let (_team_temp, team) = team_device();
        let refused = message(
            with_caller(phone(Some("user_1")), team.rpc_service().handle(methods::RESOLVE_MCP_REQUEST, json!({"id": "x", "approve": true})))
                .await,
        );
        assert!(refused.contains("ask a team admin"), "{refused}");
        team.sessions.shutdown().await;
    }

    #[test]
    fn the_list_is_what_a_computer_says_of_itself() {
        let listed: Vec<&str> = [
            methods::LIST_HARNESSES,
            methods::LIST_MODELS,
            methods::DEVICE_STATS,
            methods::UPDATE_STATUS,
            methods::RUN_COMMAND,
            methods::OPEN_TERMINAL,
            methods::READ_WORKSPACE_FILE,
            methods::WRITE_WORKSPACE_FILE,
            methods::MUTATE,
            methods::QUEUE_MESSAGE,
            methods::WATCH_CHATS,
            methods::WATCH_DOC_MESSAGES,
            methods::SAVE_ROUTINE,
            methods::RELAY_COMMAND,
            methods::ENGINE_INFO,
        ]
        .into_iter()
        .filter(|method| super::passes(method))
        .collect();
        assert_eq!(listed, [methods::LIST_HARNESSES, methods::LIST_MODELS, methods::DEVICE_STATS, methods::UPDATE_STATUS]);
    }
}
