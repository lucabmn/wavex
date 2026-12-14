use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::{AccessMode, Chat, ChildKind, DelegatedStatus, DelegatedTask, DelegatedTaskView, DelegationMode};
use wavex_rpc::methods;

use super::{Delivered, ToolDef, Tools};
use crate::wavex::{Delegation, short};

pub(super) const TASK_STATUS: &str = "task_status";
pub(super) const CANCEL_TASK: &str = "cancel_task";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Async,
    Wait,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Wake {
    #[default]
    Each,
    All,
}

impl Wake {
    fn wire(self) -> wavex_proto::CompletionWake {
        match self {
            Wake::Each => wavex_proto::CompletionWake::Always,
            Wake::All => wavex_proto::CompletionWake::SettledOnly,
        }
    }
}

#[derive(Deserialize, Default)]
pub(super) struct TaskStatusArgs {
    task: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct CancelTaskArgs {
    task: String,
}

pub(super) struct Started {
    task_id: String,
}

impl Started {
    pub(super) fn describe(&self, result: &mut Value, wait: bool) {
        result["taskId"] = json!(self.task_id);
        if !wait {
            result["status"] = json!("running");
            result["note"] = json!(
                "Running in the background. Carry on, or end your turn: this chat then reads as waiting, and you're woken with the result. Don't poll or wait for it."
            );
        }
    }
}

pub(super) fn inherited_access(ceiling: AccessMode, modes: &[AccessMode]) -> AccessMode {
    if ceiling.is_full_access() {
        return ceiling;
    }
    let rank = |mode: &AccessMode| AccessMode::WITH_AUTO.iter().position(|m| m == mode).unwrap_or(0);
    modes
        .iter()
        .filter(|mode| rank(mode) <= rank(&ceiling))
        .max_by_key(|mode| rank(mode))
        .copied()
        .unwrap_or(ceiling)
}

const CREATE_CHAT: &str = "Delegate the full prompt to any connected provider on this or another of your devices. For background work, continue or end your turn (shown as waiting). Wavex wakes you with results. Don't poll. Use mode wait only for short blocking tasks. For parallel work use create_chats. Use kind chat only if needed or requested. Children cannot create chats. If a personal agent omits parent, the requesting chat is parent even for kind chat. A child without its own agentId can request changes only for the agent in its parent chain and gains no routine permissions. Without project, device or cwd, use your folder. The host validates catalogs.";
const CREATE_CHATS: &str = "Run create_chat requests with prompts in parallel. If a personal agent omits parent, the requesting chat is parent even for kind chat. Background tasks wake you individually. Set wake to all on each for one wake after all finish. End your turn when idle. Results and errors follow request order. No rollback.";
const SEND_MESSAGE: &str = "Send work or corrections attributed to your chat. Idle children start a turn. Busy ones read at the next step. async (default) returns immediately and wakes you with the result. wait blocks for a reply. queue holds delivery until the child's turn ends. Other chats require peer=true.";
const SEND_MESSAGES: &str = "Message children in parallel using send_message arguments. Results and errors follow request order. No rollback. Never batch dependent messages to the same chat.";
const WAIT_FOR_TURN: &str = "Wait for completed, awaitingInput, interrupted, errored or timedOut. For children, wait only if the person asked. Otherwise end your turn and their results wake you. Answer native pendingInput via respond_to_input. Handle terminalActivity input in its terminal. Stale or offline activity is not completion.";

const WAIT_ON_BACKGROUND: &str = "Track your tools' background commands (tests, builds) by ID. After your turn, the chat shows waiting until completion wakes you. Never track dev servers or file watchers. Delegated chats already wake you and their task IDs are invalid here. waiting=false unmarks a task.";

pub(super) fn adapt(tools: &mut Vec<ToolDef>, delegation: Delegation) {
    if delegation == Delegation::Off {
        return;
    }
    let parent = delegation == Delegation::Parent;
    let wake = json!({ "type": "string", "enum": ["each", "all"], "default": "each", "description": "Wake on each result (including others ready then), or once all tasks started this turn settle." });
    let peer = json!({ "type": "boolean", "default": false, "description": "For non-child chats, set only if the person asked, you're replying to that chat, or there's no other way." });
    for tool in tools.iter_mut() {
        let properties = match tool.name {
            "create_chats" | "send_messages" => &mut tool.input_schema["properties"]["requests"]["items"]["properties"],
            _ => &mut tool.input_schema["properties"],
        };
        match tool.name {
            "create_chat" | "create_chats" if parent => {
                properties["mode"] = json!({ "type": "string", "enum": ["async", "wait"], "default": "async", "description": "For subagents with a prompt, async returns taskId now and wakes you on reply. wait blocks for the first reply." });
                properties["wake"] = wake.clone();
                if let Some(properties) = properties.as_object_mut() {
                    properties.remove("wait");
                }
                tool.description = if tool.name == "create_chat" { CREATE_CHAT } else { CREATE_CHATS };
            }
            "send_message" | "send_messages" => {
                properties["peer"] = peer.clone();
                if parent {
                    properties["mode"] = json!({ "type": "string", "enum": ["async", "wait", "run", "steer", "queue"], "default": "async" });
                    properties["wake"] = wake.clone();
                    if let Some(properties) = properties.as_object_mut() {
                        properties.remove("wait");
                    }
                    tool.description = if tool.name == "send_message" { SEND_MESSAGE } else { SEND_MESSAGES };
                }
            }
            "interrupt_chat" | "respond_to_input" | "archive_chat" => properties["peer"] = peer.clone(),
            "wait_for_turn" if parent => tool.description = WAIT_FOR_TURN,
            super::WAIT_ON_BACKGROUND if parent => tool.description = WAIT_ON_BACKGROUND,
            _ => {}
        }
    }
    if parent {
        tools.push(ToolDef {
            name: TASK_STATUS,
            description: "Delegated tasks with child chat, device, current reachability, agent and status (queued, running, awaitingInput, completed, failed, cancelled). Results wake you automatically.",
            input_schema: json!({ "type": "object", "properties": {
                "task": { "type": "string", "description": "One task's id. Omit for all, newest first." }
            } }),
        });
        tools.push(ToolDef {
            name: CANCEL_TASK,
            description: "Cancel a task you delegated. The child's turn stops and its result won't wake you.",
            input_schema: json!({ "type": "object", "properties": {
                "task": { "type": "string", "description": "The task's id." }
            }, "required": ["task"] }),
        });
    }
}

impl Tools {
    fn origin_chat(&self) -> Option<&str> {
        self.wavex.origin().chat_id.as_deref()
    }

    pub(super) fn is_delegate(&self, chat: &Chat) -> bool {
        self.delegation() == Delegation::Parent
            && chat.parent_chat_id.is_some()
            && chat.parent_chat_id.as_deref() == self.origin_chat()
            && chat.child_kind == Some(ChildKind::Subagent)
    }

    pub(super) async fn ensure_within_reach(&self, chat: &Chat, peer: bool) -> anyhow::Result<()> {
        if peer || self.delegation() == Delegation::Off {
            return Ok(());
        }
        let Some(origin) = self.origin_chat() else {
            return Ok(());
        };
        if chat.id == origin || chat.parent_chat_id.as_deref() == Some(origin) {
            return Ok(());
        }
        if self.delegation() == Delegation::Child
            && self
                .wavex
                .resolve_chat(origin)
                .await
                .ok()
                .and_then(|own| own.parent_chat_id)
                .is_some_and(|parent| parent == chat.id)
        {
            anyhow::bail!(
                "That chat delegated this work to you, and your final reply goes back to it by itself: put your result there and end your turn. Set peer: true only if it must hear something before you can finish."
            );
        }
        anyhow::bail!(
            "{} isn't your child chat. Work with the chats you created (create_chat starts one). Set peer: true only if the person asked you to act on it, you're answering a message it sent you, or there is no other way.",
            chat.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(short(&chat.id)),
        )
    }

    pub(super) async fn delegate(
        &self,
        chat: &Chat,
        message_id: &str,
        wait: bool,
        wake: Wake,
        title: Option<&str>,
    ) -> anyhow::Result<Option<Started>> {
        if !self.is_delegate(chat) {
            return Ok(None);
        }
        let task: DelegatedTask = serde_json::from_value(
            self.wavex
                .call(
                    methods::REGISTER_DELEGATED_TASK,
                    json!({
                        "chatId": self.origin_chat(),
                        "childChatId": chat.id,
                        "messageId": message_id,
                        "mode": if wait { DelegationMode::Wait } else { DelegationMode::Async },
                        "completionWake": wake.wire(),
                        "title": title,
                    }),
                )
                .await?,
        )?;
        Ok(Some(Started { task_id: task.task_id }))
    }

    pub(super) async fn note_handed(&self, index: usize, chat: &str, title: Option<&str>, message: bool) {
        let Some(origin) = self.origin_chat() else { return };
        if let Err(error) = self
            .wavex
            .call(
                methods::NOTE_HANDED,
                json!({
                    "chatId": origin, "index": index, "handedChatId": chat,
                    "title": title.map(str::trim).filter(|t| !t.is_empty()), "message": message,
                }),
            )
            .await
        {
            tracing::debug!(%error, "the engine wasn't told which chat a call made");
        }
    }

    async fn update_task(&self, task_id: &str, action: &str, status: Option<DelegatedStatus>) -> anyhow::Result<bool> {
        let reply = self
            .wavex
            .call(
                methods::UPDATE_DELEGATED_TASK,
                json!({ "chatId": self.origin_chat(), "taskId": task_id, "action": action, "status": status }),
            )
            .await?;
        Ok(reply["ok"] == true)
    }

    pub(super) async fn sent_or_discard(
        &self,
        task: Option<&Started>,
        sent: anyhow::Result<Delivered>,
    ) -> anyhow::Result<Delivered> {
        if let (Err(_), Some(task)) = (&sent, task)
            && let Err(error) = self.update_task(&task.task_id, "discard", None).await
        {
            tracing::warn!(%error, "a task whose message wasn't sent couldn't be discarded");
        }
        sent
    }

    pub(super) async fn after_wait(&self, task: &Started, turn: Option<&Value>, result: &mut Value) {
        let updated = match turn.and_then(settled) {
            Some(status) => self.update_task(&task.task_id, "acknowledge", Some(status)).await,
            None => {
                result["note"] = json!(
                    "Not finished: it goes on in the background, and you're woken with the result once it is."
                );
                self.update_task(&task.task_id, "async", None).await
            }
        };
        if let Err(error) = updated {
            tracing::warn!(%error, "a delegated task couldn't be updated");
        }
    }

    pub(super) async fn acknowledge_turn(&self, chat: &Chat, turn: &Value) {
        let Some(status) = settled(turn).filter(|_| self.is_delegate(chat)) else {
            return;
        };
        let Ok(tasks) = self.delegated().await else {
            return;
        };
        for task in tasks.iter().filter(|t| t.task.child_chat_id == chat.id && t.task.holds_parent()) {
            if let Err(error) = self.update_task(&task.task.task_id, "acknowledge", Some(status)).await {
                tracing::warn!(%error, "a delegated task couldn't be updated");
            }
        }
    }

    async fn delegated(&self) -> anyhow::Result<Vec<DelegatedTaskView>> {
        Ok(serde_json::from_value(
            self.wavex
                .call(methods::LIST_DELEGATED_TASKS, json!({ "chatId": self.origin_chat() }))
                .await?,
        )?)
    }

    pub(super) async fn task_status(&self, args: TaskStatusArgs) -> anyhow::Result<Value> {
        let mut tasks = self.delegated().await?;
        if let Some(id) = args.task.as_deref() {
            tasks.retain(|t| t.task.task_id == id);
            anyhow::ensure!(!tasks.is_empty(), "no task {id:?} of this chat");
        }
        tasks.reverse();
        Ok(json!({
            "tasks": tasks.iter().map(|t| json!({
                "taskId": t.task.task_id,
                "chatId": t.task.child_chat_id,
                "deviceId": t.task.target_device_id,
                "title": t.task.title,
                "harness": t.task.harness,
                "model": t.task.model,
                "status": t.task.status,
                "mode": t.task.mode,
                "delivery": t.task.delivery_state,
                "stopped": t.cohort == wavex_proto::CohortDisposition::Stopped,
                "unreachable": t.unreachable,
                "startedAt": t.task.created_at,
                "settledAt": t.task.settled_at,
            })).collect::<Vec<_>>()
        }))
    }

    pub(super) async fn cancel_task(&self, args: CancelTaskArgs) -> anyhow::Result<Value> {
        anyhow::ensure!(
            self.update_task(&args.task, "cancel", None).await?,
            "no task {:?} of this chat",
            args.task
        );
        Ok(json!({ "taskId": args.task, "status": "cancelled" }))
    }
}

fn settled(turn: &Value) -> Option<DelegatedStatus> {
    match turn["outcome"].as_str()? {
        "completed" => Some(DelegatedStatus::Completed),
        "errored" => Some(DelegatedStatus::Failed),
        "interrupted" => Some(DelegatedStatus::Cancelled),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_access_steps_down_to_what_the_agent_has() {
        use AccessMode::*;
        assert_eq!(inherited_access(FullAccess, &[Supervised]), FullAccess);
        assert_eq!(inherited_access(Auto, &[Supervised, AutoAcceptEdits, FullAccess]), AutoAcceptEdits);
        assert_eq!(inherited_access(Auto, &[Supervised, Auto, FullAccess]), Auto);
        assert_eq!(inherited_access(AutoAcceptEdits, &[Supervised, FullAccess]), Supervised);
        assert_eq!(inherited_access(Supervised, &[FullAccess]), Supervised);
        assert_eq!(inherited_access(Supervised, &[]), Supervised);
    }
}
