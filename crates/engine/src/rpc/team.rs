//! The person's team over RPC (`crate::team_member`): what the team shows
//! them, what they ask of it, and what is asked of a chat that is a team's.
//!
//! A team's chat is unknown to the person's own registry, and every
//! ordinary handler would take it for a new chat of theirs. So each call
//! that names such a chat is weighed here first ([`EngineRpc::team_chat`]):
//! reading it and writing a message to it go on to the ordinary handlers,
//! which reach its room through the chat rooms' host; what a member says of
//! the chat itself goes to the team's registry; and everything that needs
//! the folder, the terminal or the session of the machine the chat runs on
//! is refused in so many words.

use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use wavex_proto::TeamState;
use wavex_proto::team::GrantLevel;
use wavex_rpc::{RpcError, RpcReply, methods, parse_params};

use super::{EngineRpc, watch_stream};
use crate::team_member::{TeamError, TeamMember};

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::WATCH_TEAM
            | methods::GET_TEAM
            | methods::REFRESH_TEAM
            | methods::START_TEAM_CHAT
            | methods::SAVE_TEAM_AGENT
            | methods::SET_TEAM_AGENT_ARCHIVED
            | methods::DELETE_TEAM_AGENT
            | methods::SAVE_TEAM_AGENT_GROUP
            | methods::DELETE_TEAM_AGENT_GROUP
            | methods::SET_TEAM_AGENT_GRANT
            | methods::ADD_TEAM_DEVICE
            | methods::REMOVE_TEAM_DEVICE
            | methods::ASK_TEAM_DEVICE
            | methods::LIST_TEAM_MEMBERS
            | methods::SET_TEAM_CONSENT
    )
}

/// What a team's chat was asked, once weighed.
pub(super) enum TeamChatCall {
    /// Not a team's chat, or a call the ordinary handlers answer for one:
    /// go on with these params.
    Pass(Value),
    Answered(Result<RpcReply, RpcError>),
}

fn failed(error: TeamError) -> RpcError {
    RpcError::Failed(error.to_string())
}

const NOT_A_PERSON: &str = "Only the person reaches their team: not an agent, and not a machine";
const AGENTS_CHAT: &str = "A chat the agent started is read, not written to";
use crate::doc_host::ARCHIVED_AGENTS_CHAT;
const NO_RIGHT_CHAT: &str =
    "You need the right to use this agent to write in this chat: a team admin gives it";
const HOMELESS_AGENTS_CHAT: &str =
    "The team's device this chat runs on isn't available anymore: nothing would answer, so nothing is written to it";

/// Why nothing is written into `chat`, in words, or nothing where the
/// person writes into it.
fn unwritten(chat: &wavex_proto::TeamChat) -> Option<&'static str> {
    use wavex_proto::TeamChatReadOnly as Why;
    match chat.read_only_reason {
        Some(Why::AgentArchived) => Some(ARCHIVED_AGENTS_CHAT),
        Some(Why::AgentHomeless) => Some(HOMELESS_AGENTS_CHAT),
        Some(Why::NoRight) => Some(NO_RIGHT_CHAT),
        Some(Why::StartedByAgent) => Some(AGENTS_CHAT),
        None if chat.read_only => Some(AGENTS_CHAT),
        None => None,
    }
}
const NO_FILES: &str = "Files can't be sent to a team's agent yet";
const NO_RUNS: &str = "A team's chat takes messages: where it runs, and with what, is the team's to say";
const NOT_SHOWN: &str = "The team doesn't show you this chat anymore";
const SENT_STAYS: &str = "A message waiting in a team's chat can't be changed or taken back from here: it is with the team's device";

fn not_here(method: &str) -> RpcError {
    RpcError::Failed(format!(
        "{method} isn't available in a team's chat: it runs on the team's device, and its files, terminal and commands aren't reached from here"
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartChat {
    agent_id: String,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveAgent {
    agent_id: String,
    #[serde(default)]
    agent: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentArchived {
    agent_id: String,
    archived: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentId {
    agent_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveGroup {
    group_id: String,
    #[serde(default)]
    group: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupId {
    group_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Grant {
    agent_id: String,
    member_id: String,
    #[serde(default)]
    level: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AddDevice {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceId {
    device_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AskDevice {
    device_id: String,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Consent {
    agent_id: String,
    consent: bool,
    /// The apps the person was shown when they said yes: their yes is for
    /// these. Left out, it is for what the agent may read now.
    #[serde(default)]
    apps: Option<Vec<String>>,
}

/// What `Mutate` says of a chat that a member may say of a team's.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum ChatMutation {
    #[serde(rename_all = "camelCase")]
    RenameChat { chat_id: String, title: String },
    #[serde(rename_all = "camelCase")]
    SetChatArchived { chat_id: String, archived: bool },
    #[serde(rename_all = "camelCase")]
    MarkChatSeen {
        chat_id: String,
        #[serde(default)]
        at: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    SetChatSleep {
        chat_id: String,
        #[serde(default)]
        until: Option<i64>,
    },
    #[serde(rename_all = "camelCase")]
    DeleteChat { chat_id: String },
}

fn time(ms: i64, what: &str) -> Result<DateTime<Utc>, RpcError> {
    DateTime::<Utc>::from_timestamp_millis(ms).ok_or_else(|| RpcError::BadParams(format!("{what} is no time")))
}

impl EngineRpc {
    fn team_seat(&self) -> Result<&TeamMember, RpcError> {
        self.team.as_ref().ok_or_else(|| failed(TeamError::NoTeam))
    }

    pub(super) async fn team_call(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        if !wavex_rpc::caller().is_person() {
            return Err(RpcError::Failed(NOT_A_PERSON.into()));
        }
        match method {
            methods::WATCH_TEAM => Ok(RpcReply::Stream(match &self.team {
                Some(team) => watch_stream(team.watch()),
                // No team is kept here, and none will be while this engine runs.
                None => futures::stream::once(async { json!(TeamState::default()) })
                    .chain(futures::stream::pending())
                    .boxed(),
            })),
            methods::GET_TEAM => {
                RpcReply::value(&self.team.as_ref().map(TeamMember::state).unwrap_or_default())
            }
            methods::REFRESH_TEAM => {
                if let Some(team) = &self.team {
                    team.refresh();
                }
                RpcReply::value(&json!({}))
            }
            methods::START_TEAM_CHAT => {
                let p: StartChat = parse_params(params)?;
                let chat_id = self.team_seat()?.start_chat(&p.agent_id, p.title.as_deref()).await.map_err(failed)?;
                RpcReply::value(&json!({ "chatId": chat_id }))
            }
            methods::SAVE_TEAM_AGENT => {
                let p: SaveAgent = parse_params(params)?;
                let agent = self.team_seat()?.save_agent(&p.agent_id, &p.agent).await.map_err(failed)?;
                RpcReply::value(&json!({ "agent": agent }))
            }
            methods::SET_TEAM_AGENT_ARCHIVED => {
                let p: AgentArchived = parse_params(params)?;
                self.team_seat()?.set_agent_archived(&p.agent_id, p.archived).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            methods::DELETE_TEAM_AGENT => {
                let p: AgentId = parse_params(params)?;
                self.team_seat()?.delete_agent(&p.agent_id).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            methods::SAVE_TEAM_AGENT_GROUP => {
                let p: SaveGroup = parse_params(params)?;
                let group = self.team_seat()?.save_agent_group(&p.group_id, &p.group).await.map_err(failed)?;
                RpcReply::value(&json!({ "group": group }))
            }
            methods::DELETE_TEAM_AGENT_GROUP => {
                let p: GroupId = parse_params(params)?;
                self.team_seat()?.delete_agent_group(&p.group_id).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            methods::SET_TEAM_AGENT_GRANT => {
                let p: Grant = parse_params(params)?;
                let level = match p.level.as_deref() {
                    None => None,
                    Some(level) => Some(
                        GrantLevel::parse(level)
                            .ok_or_else(|| RpcError::BadParams("level is see, use, manage or null".into()))?,
                    ),
                };
                self.team_seat()?.set_agent_grant(&p.agent_id, &p.member_id, level).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            methods::ADD_TEAM_DEVICE => {
                let p: AddDevice = if params.is_null() { AddDevice::default() } else { parse_params(params)? };
                RpcReply::value(&self.team_seat()?.add_device(p.name.as_deref()).await.map_err(failed)?)
            }
            methods::REMOVE_TEAM_DEVICE => {
                let p: DeviceId = parse_params(params)?;
                self.team_seat()?.remove_device(&p.device_id).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            methods::ASK_TEAM_DEVICE => {
                let p: AskDevice = parse_params(params)?;
                let result = self.team_seat()?.ask_device(&p.device_id, &p.method, p.params).await.map_err(failed)?;
                RpcReply::value(&json!({ "result": result }))
            }
            methods::LIST_TEAM_MEMBERS => {
                RpcReply::value(&json!({ "members": self.team_seat()?.members().await.map_err(failed)? }))
            }
            methods::SET_TEAM_CONSENT => {
                let p: Consent = parse_params(params)?;
                self.team_seat()?.set_consent_for(&p.agent_id, p.consent, p.apps.as_deref()).await.map_err(failed)?;
                RpcReply::value(&json!({}))
            }
            _ => Err(RpcError::UnknownMethod(method.to_owned())),
        }
    }

    /// Weighs a call that names a chat: one of a team's is answered here,
    /// passed on for the handlers that only read and write its room, or
    /// refused. Everything else passes untouched.
    pub(super) async fn team_chat(&self, method: &str, mut params: Value) -> TeamChatCall {
        let Some(team) = &self.team else {
            return TeamChatCall::Pass(params);
        };
        // A change that names one of the team's agents would be made in the
        // person's own registry, as an agent of theirs by that id.
        if method == methods::MUTATE
            && let Some(agent) = params.get("agentId").and_then(Value::as_str)
            && team.state().agent(agent).is_some()
            && self.workspace.agent(agent).is_none()
        {
            let op = params.get("op").and_then(Value::as_str).unwrap_or_default();
            return TeamChatCall::Answered(Err(RpcError::Failed(format!(
                "{op} names one of the team's agents, and nothing of a team's is kept among your own: its agents are changed with the team's calls, and a chat with one is started with StartTeamChat"
            ))));
        }
        // FetchToolBlob reads only blobRef. Check the same chat as the
        // reader, even if the request also carries an unrelated chatId.
        let named = if method == methods::FETCH_TOOL_BLOB {
            params["blobRef"].as_str().and_then(|blob| blob.split_once('/')).map(|(chat, _)| chat)
        } else {
            params.get("chatId").and_then(Value::as_str)
        }.map(str::to_owned);
        let Some(chat_id) = named.filter(|chat| team.knows(chat)) else {
            return TeamChatCall::Pass(params);
        };
        // The person's own registry is asked first, as everywhere: a chat
        // it has is theirs, whatever was once kept here.
        if matches!(self.workspace.chat(&chat_id), Ok(Some(_))) {
            return TeamChatCall::Pass(params);
        }
        let refuse = |why: &str| TeamChatCall::Answered(Err(RpcError::Failed(why.to_owned())));
        if !wavex_rpc::caller().is_person() {
            return refuse(NOT_A_PERSON);
        }
        let state = team.state();
        let Some(chat) = state.chat(&chat_id) else {
            return match &state.access {
                wavex_proto::TeamAccess::ClosedOut { reason } => refuse(reason),
                _ => refuse(NOT_SHOWN),
            };
        };
        // Never passed on to the machine the chat runs on: a member has no
        // way into a team's device, and its room is reached from here.
        if let Some(object) = params.as_object_mut() {
            object.remove("targetDeviceId");
        }
        match method {
            methods::WATCH_DOC_MESSAGES
            | methods::WATCH_QUEUE
            | methods::WATCH_WAITING_MESSAGES
            | methods::FOCUS_CHAT
            | methods::RETRY_DELIVERY
            | methods::FETCH_TOOL_BLOB => TeamChatCall::Pass(params),
            methods::QUEUE_MESSAGE => {
                if let Some(why) = unwritten(chat) {
                    return refuse(why);
                }
                // What the room refused of the last write is told now, in
                // the room's words, and nothing is written on top of it.
                if let Some(said) = self.doc_host.take_room_refusal(&chat_id) {
                    return refuse(&said);
                }
                let has = |key: &str| params.get(key).and_then(Value::as_array).is_some_and(|list| !list.is_empty());
                if has("attachments") || has("transfers") {
                    return refuse(NO_FILES);
                }
                // What it runs with is the team's agent's, never the member's.
                if let Some(object) = params.as_object_mut() {
                    object.remove("config");
                }
                TeamChatCall::Pass(params)
            }
            methods::QUEUE_COMMAND => {
                if let Some(why) = unwritten(chat) {
                    return refuse(why);
                }
                if let Some(said) = self.doc_host.take_room_refusal(&chat_id) {
                    return refuse(&said);
                }
                let kind = params.pointer("/command/kind").and_then(Value::as_str).unwrap_or_default();
                if !matches!(kind, "interrupt" | "respondInput") {
                    return refuse(NO_RUNS);
                }
                if params.get("transfers").and_then(Value::as_array).is_some_and(|list| !list.is_empty()) {
                    return refuse(NO_FILES);
                }
                TeamChatCall::Pass(params)
            }
            // The waiting messages are the host's to change, and a member has
            // no way to ask it.
            methods::UPDATE_QUEUED_MESSAGE
            | methods::BEGIN_QUEUED_MESSAGE_EDIT
            | methods::RENEW_QUEUED_MESSAGE_EDIT
            | methods::FINISH_QUEUED_MESSAGE_EDIT
            | methods::MOVE_QUEUED_MESSAGE
            | methods::REMOVE_QUEUED_MESSAGE
            | methods::SEND_QUEUED_MESSAGE_NOW
            | methods::STEER_QUEUED_MESSAGE_NOW => refuse(SENT_STAYS),
            methods::MUTATE => TeamChatCall::Answered(self.team_chat_mutation(team, params).await),
            _ => TeamChatCall::Answered(Err(not_here(method))),
        }
    }

    async fn team_chat_mutation(&self, team: &TeamMember, params: Value) -> Result<RpcReply, RpcError> {
        let op = params.get("op").and_then(Value::as_str).unwrap_or_default().to_owned();
        let Ok(mutation) = serde_json::from_value::<ChatMutation>(params) else {
            return Err(RpcError::Failed(format!(
                "{op} isn't a member's to say of a team's chat: its folder, its model and where it runs are the team's"
            )));
        };
        match mutation {
            ChatMutation::RenameChat { chat_id, title } => team.rename_chat(&chat_id, &title).await,
            ChatMutation::SetChatArchived { chat_id, archived } => team.set_chat_archived(&chat_id, archived).await,
            ChatMutation::MarkChatSeen { chat_id, at } => {
                let at = match at {
                    Some(ms) => time(ms, "at")?,
                    None => Utc::now(),
                };
                team.mark_chat_seen(&chat_id, at)
            }
            ChatMutation::SetChatSleep { chat_id, until } => {
                let until = until.map(|ms| time(ms, "until")).transpose()?;
                team.set_chat_sleep(&chat_id, until).await
            }
            ChatMutation::DeleteChat { chat_id } => team.delete_chat(&chat_id).await,
        }
        .map_err(failed)?;
        RpcReply::value(&json!({ "ok": true }))
    }
}
