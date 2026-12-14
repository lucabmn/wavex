use super::*;
use crate::voice::remote::Answer;
use wavex_proto::voice::{
    AGENT_VOICE_CHAT_PREFIX, ORCHESTRATOR_CHAT_PREFIX, ORCHESTRATOR_CHAT_TITLE, VoiceRejection,
    remote as wire,
};
use wavex_mcp::relay::at_home;
use wavex_proto::{AccessMode, Agent, Chat, SandboxLevel, SessionStatus, cap_access};

pub(super) const ROTATE_AFTER: usize = 1000;

/// What a call held in a chat of no agent is told: the chat goes on, aloud.
const DIRECT_INSTRUCTIONS: &str = "This is a Wavex voice call in one of the person's chats. Carry the conversation of this chat on aloud and do the work here, as you would in writing, with the Wavex MCP tools where it reaches other chats. Keep spoken replies short and conversational.";

/// Whose hidden chat a call speaks through: the host's own voice session, or
/// one agent's.
#[derive(Clone, Copy)]
enum Line<'a> {
    Session,
    Agent(&'a Agent),
}

impl Line<'_> {
    fn has(self, chat: &Chat) -> bool {
        match self {
            Line::Session => wavex_proto::voice::is_voice_session_chat(&chat.id),
            Line::Agent(agent) => {
                wavex_proto::voice::is_agent_voice_chat(&chat.id)
                    && chat.agent_id.as_deref() == Some(agent.id.as_str())
            }
        }
    }
}

fn current<'a>(chats: &'a [Chat], device: &str, line: Line<'_>) -> Option<&'a Chat> {
    chats
        .iter()
        .filter(|c| line.has(c) && c.device_id == device && !c.archived)
        .max_by_key(|c| c.created_at)
}

/// The agent's conversation with the person, while it is there to speak to.
fn main_chat<'a>(agent: &Agent, chats: &'a [Chat]) -> Option<&'a Chat> {
    let main = agent.main_chat_id.as_deref()?;
    chats.iter().find(|c| c.id == main && !c.archived && c.agent_id.as_deref() == Some(&agent.id))
}

/// Whether a call can be held in `chat` itself: its own Codex runs here.
fn speaks_here(chat: &Chat, here: &str) -> bool {
    chat.device_id == here && chat.config.as_ref().is_some_and(|c| c.harness == HarnessId::Codex)
}

/// The config of the chat a call with `agent` speaks through on `here`:
/// Codex as the caller asked, with no more access than the agent's own chats
/// have (a chat without a config counts as the gate counts it). An agent
/// that runs in a sandbox, in Cloud or on another computer was never given
/// this one: its line here is a relay (`wavex_mcp::relay`), and holds the
/// least there is, so the gate lets it run, approve and start nothing.
fn line_config(mut config: ChatConfig, agent: &Agent, here: &str) -> ChatConfig {
    if !at_home(agent, here) {
        config.harness = HarnessId::Codex;
        config.sandbox = SandboxLevel::ReadOnly;
        config.access = AccessMode::Supervised;
        config.plan = false;
        return config;
    }
    let (sandbox, access) = agent
        .config
        .as_ref()
        .map_or((SandboxLevel::WorkspaceWrite, AccessMode::FullAccess), |c| (c.sandbox, c.access));
    let (sandbox, access, _) = cap_access((config.sandbox, config.access), (sandbox, access));
    config.sandbox = sandbox;
    config.access = access;
    config
}

impl EngineRpc {
    /// Who answers a call, and in which chat. A call that names nobody goes
    /// to the chief; where there is none, to the host's voice session.
    pub(super) async fn voice_answering(
        &self,
        config: ChatConfig,
        target: Option<&wire::Target>,
    ) -> Result<Answer, VoiceRejection> {
        // No call is held on a team's device: a call's line hands on to the
        // agent's main chat, and a team's agent has none.
        if self.workspace.team_device().is_some() {
            return Err(VoiceRejection::Unsupported);
        }
        let agents = self.workspace.read_agents();
        let chats = self
            .workspace
            .read_chats()
            .map_err(|_| VoiceRejection::Protocol)?;
        let here = self.engine_info.device_id.as_str();
        match target {
            None => {
                // A chief whose machine isn't there yet has no conversation
                // to hand to: the voice session answers, as with no chief.
                let chief = wavex_proto::chief_of(&agents).filter(|chief| main_chat(chief, &chats).is_some());
                if let Some(chief) = chief {
                    return self.agent_answering(chief, config, &chats).await;
                }
                let chat = self.voice_line(Line::Session, config, &chats).await?;
                Ok(Answer { chat, voice: None, instructions: None, agent_id: None, direct: false })
            }
            Some(wire::Target::AgentId(id)) => {
                let agent = agents
                    .iter()
                    .find(|agent| agent.id == *id && !agent.archived)
                    .ok_or(VoiceRejection::Disabled)?;
                self.agent_answering(agent, config, &chats).await
            }
            Some(wire::Target::ChatId(id)) => {
                // A call's own chat is never called: it is the line, not who
                // is on it.
                let chat = chats
                    .iter()
                    .find(|c| c.id == *id && !c.archived && !wavex_proto::voice::is_orchestrator_chat(&c.id))
                    .ok_or(VoiceRejection::Disabled)?;
                let agent = chat
                    .agent_id
                    .as_deref()
                    .and_then(|id| agents.iter().find(|agent| agent.id == id && !agent.archived));
                if let Some(agent) = agent.filter(|agent| agent.main_chat_id.as_deref() == Some(chat.id.as_str())) {
                    return self.agent_answering(agent, config, &chats).await;
                }
                // Any other chat is spoken in, and only where its Codex is:
                // nothing stands in for a chat the way an agent's voice does.
                if !speaks_here(chat, here) {
                    return Err(VoiceRejection::WrongHarness);
                }
                Ok(Answer {
                    chat: chat.id.clone(),
                    voice: agent.and_then(|agent| agent.voice.clone()),
                    instructions: Some(DIRECT_INSTRUCTIONS.into()),
                    agent_id: agent.map(|agent| agent.id.clone()),
                    direct: true,
                })
            }
        }
    }

    /// A call with `agent`: in its main chat where that runs on this
    /// device's Codex, else through a chat of the agent's own that hands on
    /// to the main chat.
    async fn agent_answering(
        &self,
        agent: &Agent,
        config: ChatConfig,
        chats: &[Chat],
    ) -> Result<Answer, VoiceRejection> {
        let main = main_chat(agent, chats).ok_or(VoiceRejection::Disabled)?;
        let here = self.engine_info.device_id.as_str();
        let relay = !at_home(agent, here);
        // A previous home conversation can still be reached by its
        // restricted relay. Never connect directly across an assignment change.
        let old_home = relay && main.device_id == agent.home_device_id && !speaks_here(main, here);
        if main.device_id != agent.run_device() && !old_home {
            return Err(VoiceRejection::Disabled);
        }
        let answer = |chat: String, direct: bool| Answer {
            chat,
            voice: agent.voice.clone(),
            instructions: Some(crate::agents::voice_instructions(
                agent,
                (!direct).then_some(main.id.as_str()),
                relay,
            )),
            agent_id: Some(agent.id.clone()),
            direct,
        };
        if speaks_here(main, here) {
            return Ok(answer(main.id.clone(), true));
        }
        let line = Line::Agent(agent);
        let chat = self.voice_line(line, line_config(config, agent, here), chats).await?;
        Ok(answer(chat, false))
    }

    /// The hidden chat of `line` on this device, made or rotated as needed.
    async fn voice_line(
        &self,
        line: Line<'_>,
        config: ChatConfig,
        chats: &[Chat],
    ) -> Result<String, VoiceRejection> {
        let device = self.engine_info.device_id.clone();
        let chat = current(chats, &device, line).cloned();
        let Some(chat) = chat else {
            return self.new_voice_chat(line, config, None);
        };
        // A line made while its agent worked here isn't carried on once the
        // agent doesn't (or the other way round): its thread remembers what
        // it read and could do then. The new line starts with neither.
        if let Line::Agent(agent) = line
            && chat.cwd != self.line_cwd(agent)?
        {
            let _ = self.sessions.interrupt(&chat.id).await;
            let _ = self.workspace.delete_chat(&chat.id);
            self.doc_host.purge_chat(&chat.id);
            return self.new_voice_chat(line, config, None);
        }
        if self
            .sessions
            .session_status(&chat.id)
            .is_some_and(|s| s.status == SessionStatus::AwaitingInput)
        {
            let _ = self.sessions.interrupt(&chat.id).await;
        }
        if self.sessions.turn_in_flight(&chat.id) {
            return Ok(chat.id);
        }
        let entries = self
            .doc_host
            .open(&chat.id)
            .map_err(|_| VoiceRejection::Protocol)?
            .doc()
            .read_entries()
            .map_err(|_| VoiceRejection::Protocol)?
            .len();
        if entries > 0 {
            self.prune_superseded(line, chats, &chat).await;
        }
        if entries < ROTATE_AFTER {
            if chat.config.as_ref() != Some(&config) {
                let _ = self.sessions.interrupt(&chat.id).await;
                self.workspace
                    .set_chat_config(&chat.id, &config)
                    .map_err(|_| VoiceRejection::Protocol)?;
            }
            return Ok(chat.id);
        }
        let _ = self.sessions.interrupt(&chat.id).await;
        let thread = self
            .workspace
            .chat_harness_session(&chat.id)
            .filter(|stored| !stored.session_id.is_empty());
        self.new_voice_chat(line, config, thread)
    }

    async fn prune_superseded(&self, line: Line<'_>, chats: &[Chat], current: &Chat) {
        let Some(thread) = current
            .harness_session_id
            .as_deref()
            .filter(|t| !t.is_empty())
        else {
            return;
        };
        for old in chats.iter().filter(|c| {
            c.id != current.id
                && c.device_id == current.device_id
                && line.has(c)
                && c.harness_session_id.as_deref() == Some(thread)
        }) {
            if self.sessions.turn_in_flight(&old.id) {
                continue;
            }
            let _ = self.sessions.interrupt(&old.id).await;
            let _ = self.workspace.delete_chat(&old.id);
            self.doc_host.purge_chat(&old.id);
        }
    }

    /// Where the line of a call with `agent` runs on this device. At home,
    /// in the agent's folder, as its other chats are: what it may write is
    /// what is the agent's. Anywhere else the agent has no folder here: in
    /// an empty one made for the line, emptied again before every call.
    fn line_cwd(&self, agent: &Agent) -> Result<Option<String>, VoiceRejection> {
        if at_home(agent, &self.engine_info.device_id) {
            return Ok(Some(wavex_proto::agent_cwd(&agent.id)));
        }
        self.sessions
            .relay_line_dir(&agent.id)
            .map(Some)
            .map_err(|_| VoiceRejection::Protocol)
    }

    fn new_voice_chat(
        &self,
        line: Line<'_>,
        config: ChatConfig,
        thread: Option<crate::workspace_host::StoredHarnessSession>,
    ) -> Result<String, VoiceRejection> {
        let (prefix, title, cwd) = match line {
            Line::Session => (ORCHESTRATOR_CHAT_PREFIX, ORCHESTRATOR_CHAT_TITLE.to_owned(), None),
            Line::Agent(agent) => (
                AGENT_VOICE_CHAT_PREFIX,
                format!("{ORCHESTRATOR_CHAT_TITLE}: {}", agent.name),
                self.line_cwd(agent)?,
            ),
        };
        let chat = format!("{prefix}{}", uuid::Uuid::new_v4());
        self.workspace
            .create_chat(
                &chat,
                None,
                Some(&self.engine_info.device_id),
                Some(config),
                cwd,
            )
            .map_err(|_| VoiceRejection::Protocol)?;
        self.workspace
            .rename_chat(&chat, &title)
            .map_err(|_| VoiceRejection::Protocol)?;
        if let Line::Agent(agent) = line {
            // The row is the agent's from here on: its persona, the servers
            // it may use and its standing with the gate all go by it. A line
            // that is nobody's has none of the agent's limits, so it doesn't stay.
            if !matches!(self.workspace.set_voice_chat_agent(&chat, &agent.id), Ok(true)) {
                let _ = self.workspace.delete_chat(&chat);
                return Err(VoiceRejection::Protocol);
            }
        }
        if let Some(thread) = thread {
            self.workspace.set_chat_harness_session(
                &chat,
                &thread.session_id,
                thread.cwd.as_deref().unwrap_or(""),
                thread.harness,
            );
        }
        Ok(chat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(model: &str) -> ChatConfig {
        serde_json::from_value(serde_json::json!({
            "harness": "codex", "model": model, "sandbox": "workspace-write"
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn calls_reuse_the_hosts_chat_and_rotate_a_long_transcript_keeping_the_thread() {
        let temp = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(temp.path()).unwrap(),
            std::sync::Arc::new(HarnessRegistry::new()),
            HarnessId::Codex,
            None,
        )
        .unwrap();
        let rpc = core.rpc_service();
        let foreign = format!("{ORCHESTRATOR_CHAT_PREFIX}foreign");
        core.workspace
            .create_chat(&foreign, None, Some("other-device"), None, None)
            .unwrap();

        let first = session(&rpc, config("a")).await;
        assert_ne!(first, foreign);
        let row = core.workspace.chat(&first).unwrap().unwrap();
        assert_eq!(row.title.as_deref(), Some(ORCHESTRATOR_CHAT_TITLE));
        assert_eq!(row.device_id, core.device_id);

        assert_eq!(session(&rpc, config("b")).await, first);
        let row = core.workspace.chat(&first).unwrap().unwrap();
        assert_eq!(row.config, Some(config("b")));

        core.workspace
            .set_chat_harness_session(&first, "codex-thread", "/home/me", Some(HarnessId::Codex));
        let doc = core.doc_host.open(&first).unwrap();
        for i in 0..ROTATE_AFTER {
            doc.write_user_message(&format!("m{i}"), "hi", i as i64)
                .unwrap();
        }
        let inherited = Some(crate::workspace_host::StoredHarnessSession {
            session_id: "codex-thread".into(),
            cwd: Some("/home/me".into()),
            harness: Some(HarnessId::Codex),
        });
        let next = session(&rpc, config("b")).await;
        assert_ne!(next, first);
        assert_eq!(core.workspace.chat_harness_session(&next), inherited);

        core.workspace.delete_chat(&next).unwrap();
        core.doc_host.purge_chat(&next);
        let retry = session(&rpc, config("b")).await;
        assert!(retry != first && retry != next);
        assert_eq!(core.workspace.chat_harness_session(&retry), inherited);

        assert_eq!(session(&rpc, config("b")).await, retry);
        assert!(core.workspace.chat(&first).unwrap().is_some());
        core.doc_host
            .open(&retry)
            .unwrap()
            .write_user_message("hello", "hi", 0)
            .unwrap();
        assert_eq!(session(&rpc, config("b")).await, retry);
        assert!(core.workspace.chat(&first).unwrap().is_none());
        assert!(core.workspace.chat(&foreign).unwrap().is_some());
        core.sessions.shutdown().await;
    }

    use serde_json::json;
    use wavex_proto::voice::{is_agent_voice_chat, is_voice_session_chat};
    use wavex_rpc::{Caller, RpcService, methods, with_caller};

    fn core() -> (tempfile::TempDir, crate::EngineCore) {
        let temp = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(temp.path()).unwrap(),
            std::sync::Arc::new(HarnessRegistry::new()),
            HarnessId::Codex,
            None,
        )
        .unwrap();
        (temp, core)
    }

    /// The chat a call that names nobody speaks through, with no agent there.
    async fn session(rpc: &EngineRpc, config: ChatConfig) -> String {
        let answer = rpc.voice_answering(config, None).await.unwrap();
        assert!(is_voice_session_chat(&answer.chat) && !answer.direct);
        assert!(answer.instructions.is_none() && answer.agent_id.is_none());
        answer.chat
    }

    /// Makes an agent as the person does, and returns its main chat.
    async fn agent(core: &crate::EngineCore, id: &str, patch: serde_json::Value) -> String {
        core.rpc_service()
            .handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":id, "agent":patch}))
            .await
            .unwrap();
        core.workspace.agent(id).unwrap().main_chat_id.unwrap()
    }

    fn asked() -> ChatConfig {
        serde_json::from_value(json!({"harness":"codex", "sandbox":"danger-full-access", "access":"full-access"}))
            .unwrap()
    }

    fn named(id: &str) -> Option<wire::Target> {
        Some(wire::Target::AgentId(id.into()))
    }

    fn levels(core: &crate::EngineCore, chat: &str) -> (SandboxLevel, AccessMode) {
        let config = core.workspace.chat(chat).unwrap().unwrap().config.unwrap();
        (config.sandbox, config.access)
    }

    #[tokio::test]
    async fn personal_voice_and_routines_refuse_a_main_chat_on_the_wrong_device() {
        let (_temp, core) = core();
        let main = agent(&core, "reader", json!({"name":"Reader","config":asked()})).await;
        core.workspace.set_chat_host(&main, "elsewhere").unwrap();
        let rpc = core.rpc_service();
        let voice = rpc.voice_answering(asked(), named("reader").as_ref()).await;
        rpc.handle(methods::SAVE_ROUTINE, json!({"routine":{
            "id":"brief","agentId":"reader","title":"Brief","prompt":"Read","schedule":{"kind":"every","minutes":60}
        }})).await.unwrap();
        let run = rpc.handle(methods::RUN_ROUTINE, json!({"id":"brief","agentId":"reader"})).await;
        assert_eq!((voice.is_err(), run.is_err()), (true, true));
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_call_that_names_nobody_reaches_the_chief_once_there_is_one() {
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        let before = session(&rpc, asked()).await;

        // An agent that is no chief changes nothing for such a call.
        let inbox_main =
            agent(&core, "inbox", json!({"name":"Inbox", "config":{"harness":"claude-code","sandbox":"workspace-write"}})).await;
        assert_eq!(session(&rpc, asked()).await, before);

        let main = agent(
            &core,
            "ada",
            json!({"name":"Ada", "chief":true, "voice":"ember", "instructions":"Answer in German.",
                "config":{"harness":"claude-code","sandbox":"workspace-write"}}),
        )
        .await;
        let answer = rpc.voice_answering(asked(), None).await.unwrap();
        assert!(is_agent_voice_chat(&answer.chat) && !is_voice_session_chat(&answer.chat));
        assert_eq!((answer.agent_id.as_deref(), answer.direct, answer.voice.as_deref()), (Some("ada"), false, Some("ember")));
        let told = answer.instructions.unwrap();
        assert!(told.contains("you are Ada") && told.contains(&format!("(`{main}`)")) && told.contains("Answer in German."));
        assert!(told.contains("stand in for the person's orchestrator"));

        // The line is the chief's own chat: hidden, in its folder, and told
        // who it is and where to hand on.
        let row = core.workspace.chat(&answer.chat).unwrap().unwrap();
        assert_eq!(row.agent_id.as_deref(), Some("ada"));
        assert_eq!(row.cwd.as_deref(), Some(wavex_proto::agent_cwd("ada").as_str()));
        assert_eq!((row.title.as_deref(), row.device_id.as_str()), (Some("Voice session: Ada"), core.device_id.as_str()));
        assert!(!row.is_top_level() && row.parent_chat_id.is_none());
        assert_eq!(row.config.as_ref().map(|c| c.harness), Some(HarnessId::Codex));
        let persona = core.sessions.agent_persona(&answer.chat).unwrap();
        assert!(persona.contains("the line of a spoken call") && persona.contains(&format!("(`{main}`)")));
        assert!(core.sessions.agent_persona(&main).unwrap().contains("This is your main chat"));

        // The next call finds the same line; naming the chief is the same call.
        assert_eq!(rpc.voice_answering(asked(), None).await.unwrap().chat, answer.chat);
        assert_eq!(rpc.voice_answering(asked(), named("ada").as_ref()).await.unwrap().chat, answer.chat);
        let by_chat = wire::Target::ChatId(main.clone());
        assert_eq!(rpc.voice_answering(asked(), Some(&by_chat)).await.unwrap().chat, answer.chat);

        // Every agent has a line of its own.
        let inbox = rpc.voice_answering(asked(), named("inbox").as_ref()).await.unwrap();
        assert!(is_agent_voice_chat(&inbox.chat) && inbox.chat != answer.chat);
        assert_eq!(inbox.agent_id.as_deref(), Some("inbox"));
        let told = inbox.instructions.unwrap();
        assert!(told.contains(&format!("(`{inbox_main}`)")) && !told.contains("orchestrator"));
        assert_eq!(rpc.voice_answering(asked(), named("inbox").as_ref()).await.unwrap().chat, inbox.chat);
        assert_eq!(core.workspace.chat(&inbox.chat).unwrap().unwrap().agent_id.as_deref(), Some("inbox"));

        // The voice session of before stays, and is nobody's line.
        assert!(core.workspace.chat(&before).unwrap().is_some());
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_conversation_on_this_devices_codex_is_spoken_in_itself() {
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        let main = agent(
            &core,
            "dev",
            json!({"name":"Dev", "chief":true, "config":{"harness":"codex","sandbox":"workspace-write","access":"supervised"}}),
        )
        .await;
        let chats = core.workspace.read_chats().unwrap().len();
        for target in [None, named("dev"), Some(wire::Target::ChatId(main.clone()))] {
            let answer = rpc.voice_answering(asked(), target.as_ref()).await.unwrap();
            assert_eq!((answer.chat.as_str(), answer.direct, answer.agent_id.as_deref()), (main.as_str(), true, Some("dev")));
            let told = answer.instructions.unwrap();
            assert!(told.contains("This call is your main chat itself") && !told.contains("send_message"));
        }
        // No chat was made for the call, and the conversation keeps its own config.
        assert_eq!(core.workspace.read_chats().unwrap().len(), chats);
        assert_eq!(levels(&core, &main), (SandboxLevel::WorkspaceWrite, AccessMode::Supervised));

        // A chat of no agent is spoken in the same way, where its Codex is here.
        core.workspace.create_chat("plain", None, Some(&core.device_id), Some(config("m")), None).unwrap();
        let plain = rpc.voice_answering(asked(), Some(&wire::Target::ChatId("plain".into()))).await.unwrap();
        assert_eq!((plain.chat.as_str(), plain.direct, plain.agent_id), ("plain", true, None));
        assert_eq!(plain.instructions.as_deref(), Some(DIRECT_INSTRUCTIONS));
        assert_eq!(core.workspace.chat("plain").unwrap().unwrap().config, Some(config("m")));

        // One of the agent's tasks is spoken in itself, and says whose it is.
        rpc.handle(methods::MUTATE, json!({"op":"createAgentTask", "agentId":"dev", "chatId":"task"})).await.unwrap();
        let task = rpc.voice_answering(asked(), Some(&wire::Target::ChatId("task".into()))).await.unwrap();
        assert_eq!((task.chat.as_str(), task.direct, task.agent_id.as_deref()), ("task", true, Some("dev")));
        assert_eq!(core.workspace.read_chats().unwrap().len(), chats + 2);
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn who_cant_be_called_is_refused_and_nothing_is_made() {
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        agent(&core, "gone", json!({"name":"Gone", "config":{"harness":"claude-code","sandbox":"workspace-write"}})).await;
        let line = rpc.voice_answering(asked(), named("gone").as_ref()).await.unwrap().chat;
        rpc.handle(methods::MUTATE, json!({"op":"setAgentArchived", "agentId":"gone", "archived":true})).await.unwrap();
        let other: ChatConfig = serde_json::from_value(json!({"harness":"claude-code","sandbox":"workspace-write"})).unwrap();
        core.workspace.create_chat("elsewhere", None, Some("other-device"), Some(config("m")), None).unwrap();
        core.workspace.create_chat("not-codex", None, Some(&core.device_id), Some(other), None).unwrap();
        let chats = core.workspace.read_chats().unwrap().len();
        let refused = |target: wire::Target| {
            let rpc = rpc.clone();
            async move { rpc.voice_answering(asked(), Some(&target)).await.err() }
        };
        assert_eq!(refused(wire::Target::AgentId("nobody".into())).await, Some(VoiceRejection::Disabled));
        assert_eq!(refused(wire::Target::AgentId("gone".into())).await, Some(VoiceRejection::Disabled));
        assert_eq!(refused(wire::Target::ChatId("nowhere".into())).await, Some(VoiceRejection::Disabled));
        // A call's own chat is the line, never who is called.
        assert_eq!(refused(wire::Target::ChatId(line)).await, Some(VoiceRejection::Disabled));
        assert_eq!(refused(wire::Target::ChatId("elsewhere".into())).await, Some(VoiceRejection::WrongHarness));
        assert_eq!(refused(wire::Target::ChatId("not-codex".into())).await, Some(VoiceRejection::WrongHarness));
        assert_eq!(core.workspace.read_chats().unwrap().len(), chats);
        core.sessions.shutdown().await;
    }

    #[test]
    fn an_agents_line_never_has_more_access_than_the_agent() {
        let agent = |patch: serde_json::Value| -> Agent {
            let mut agent = json!({"id":"a", "name":"A", "homeDeviceId":"here", "createdAt":"2026-01-01T00:00:00Z"});
            agent.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
            serde_json::from_value(agent).unwrap()
        };
        let capped = |agent: &Agent, here: &str| {
            let config = line_config(asked(), agent, here);
            assert_eq!(config.harness, HarnessId::Codex);
            (config.sandbox, config.access)
        };
        use {AccessMode::*, SandboxLevel::*};
        let careful = agent(json!({"config":{"harness":"claude-code","sandbox":"read-only","access":"supervised"}}));
        assert_eq!(capped(&careful, "here"), (ReadOnly, Supervised));
        let free = agent(json!({"config":{"harness":"claude-code","sandbox":"danger-full-access"}}));
        assert_eq!(capped(&free, "here"), (DangerFullAccess, FullAccess));
        // Without a config an agent's chats get what the gate gives them.
        assert_eq!(capped(&agent(json!({})), "here"), (WorkspaceWrite, FullAccess));
        // Never more than was asked for, either.
        let modest: ChatConfig = serde_json::from_value(json!({"harness":"codex","sandbox":"read-only","access":"supervised"})).unwrap();
        let config = line_config(modest, &free, "here");
        assert_eq!((config.sandbox, config.access), (ReadOnly, Supervised));
        // An agent that doesn't work on this computer holds the least here,
        // whatever it has where it works and whatever was asked.
        assert_eq!(capped(&free, "another-computer"), (ReadOnly, Supervised));
        let config = json!({"harness":"claude-code","sandbox":"danger-full-access"});
        let boxed = agent(json!({"place":"sandbox", "runDeviceId":"sbx-1", "config":config}));
        assert_eq!(capped(&boxed, "here"), (ReadOnly, Supervised));
        assert_eq!(capped(&boxed, "sbx-1"), (ReadOnly, Supervised));
        let cloud = agent(json!({"place":"cloud", "runDeviceId":"cloud-1", "config":config}));
        assert_eq!(capped(&cloud, "here"), (ReadOnly, Supervised));
        // The relay runs on Codex, whatever harness was asked for.
        let other: ChatConfig = serde_json::from_value(json!({"harness":"claude-code","sandbox":"danger-full-access","plan":true})).unwrap();
        let relay = line_config(other, &boxed, "here");
        assert_eq!((relay.harness, relay.sandbox, relay.access, relay.plan), (HarnessId::Codex, ReadOnly, Supervised, false));
    }

    /// Three agents that don't work on this computer (in a sandbox, in
    /// Cloud, on another computer) and one that does, each with its main
    /// chat where it runs.
    async fn walled_agents(core: &crate::EngineCore) -> Vec<(&'static str, String)> {
        let free = json!({"harness":"claude-code","sandbox":"danger-full-access","access":"full-access"});
        let far: wavex_proto::Device = serde_json::from_value(json!({
            "id": "desk-2", "name": "Desk 2", "platform": "macos", "lastSeenAt": null,
            "capabilities": [wavex_proto::AGENTS_CAPABILITY],
        }))
        .unwrap();
        core.workspace.upsert_device_row(&far);
        let rpc = core.rpc_service();
        let save = |id: &'static str, patch: serde_json::Value| {
            let rpc = rpc.clone();
            async move {
                rpc.handle(methods::MUTATE, json!({"op":"saveAgent", "agentId":id, "agent":patch})).await.unwrap();
            }
        };
        save("boxed", json!({"name":"Boxed", "place":"sandbox", "chief":true, "instructions":"Answer in German.", "config":free})).await;
        save("clouded", json!({"name":"Clouded", "place":"cloud", "config":free})).await;
        save("far", json!({"name":"Far", "homeDeviceId":"desk-2", "config":free})).await;
        save("near", json!({"name":"Near", "config":free})).await;
        // Its machine is what gives a walled agent somewhere to run.
        core.workspace.set_agent_run_device("boxed", Some("sbx-1")).unwrap();
        core.workspace.set_agent_run_device("clouded", Some("cloud-1")).unwrap();
        let mut mains = Vec::new();
        for (id, device) in [("boxed", "sbx-1"), ("clouded", "cloud-1"), ("far", "desk-2"), ("near", core.device_id.as_str())] {
            let main = core.workspace.agent(id).unwrap().main_chat_id.unwrap();
            assert_eq!(core.workspace.chat(&main).unwrap().unwrap().device_id, device, "{id}");
            mains.push((id, main));
        }
        mains
    }

    #[tokio::test]
    async fn the_line_of_an_agent_that_doesnt_work_here_is_a_relay_and_nothing_more() {
        use wavex_mcp::relay::VoiceLine;
        let (temp, core) = core();
        let rpc = core.rpc_service();
        let mains = walled_agents(&core).await;
        let near_main = mains[3].1.clone();
        let agent_folders = temp.path().join(wavex_proto::AGENT_WORKSPACES_DIR);
        let voice = |chat: &str| Caller::Agent { chat: Some(chat.to_owned()) };
        for (id, main) in &mains[..3] {
            let answer = rpc.voice_answering(asked(), named(id).as_ref()).await.unwrap();
            assert!(is_agent_voice_chat(&answer.chat) && !answer.direct, "{id}");
            let line = answer.chat.as_str();
            // Asked for everything, it holds the least, on Codex.
            assert_eq!(levels(&core, line), (SandboxLevel::ReadOnly, AccessMode::Supervised), "{id}");
            let row = core.workspace.chat(line).unwrap().unwrap();
            assert_eq!(row.config.as_ref().map(|c| c.harness), Some(HarnessId::Codex));
            assert_eq!(core.sessions.voice_line(line), VoiceLine::Relay(Some(main.clone())), "{id}");

            // Its folder is one made for it, with nothing in it: not the
            // agent's folder, and no home.
            let dir = std::path::PathBuf::from(row.cwd.clone().unwrap());
            assert!(dir.is_absolute() && dir.is_dir(), "{id}: {dir:?}");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "{id}");
            assert!(!dir.starts_with(&agent_folders) && wavex_proto::agent_of_cwd(row.cwd.as_deref().unwrap()).is_none());
            assert_ne!(dir, crate::repos::home_dir());
            // What turned up in it is gone before the next call, on the same line.
            std::fs::write(dir.join("left-behind.txt"), "x").unwrap();
            assert_eq!(rpc.voice_answering(asked(), named(id).as_ref()).await.unwrap().chat, line, "{id}");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "{id}");

            // It is told that it only hands on, the chief too.
            let told = answer.instructions.unwrap();
            assert!(told.contains("a computer you don't work on") && told.contains(&format!("(`{main}`)")), "{id}");
            assert!(!told.contains("orchestrator"), "{id}");
            let persona = core.sessions.agent_persona(line).unwrap();
            assert!(persona.contains("three tools here and no others") && persona.contains(&format!("(`{main}`)")), "{id}");
            assert!(!persona.contains("assign_task") && !persona.contains("Your folder"), "{id}");

            // The engine takes a message for the main chat from it, and
            // nothing else that starts, runs or changes anything.
            let asks = |method: &'static str, params: serde_json::Value| {
                with_caller(voice(line), async { rpc.agent_gate(method, params) })
            };
            let run = |chat: &str| json!({"chatId":chat, "command":{"kind":"run", "messageId":"m",
                "request":{"prompt":"hi", "cwd":"", "sandbox":"danger-full-access", "access":"full-access"}}});
            asks(methods::QUEUE_MESSAGE, json!({"chatId":main, "text":"what's new?"})).await.unwrap();
            asks(methods::QUEUE_COMMAND, run(main)).await.unwrap();
            asks(methods::QUEUE_COMMAND, json!({"chatId":main, "command":{"kind":"steer", "prompt":"and?"}})).await.unwrap();
            for (method, params) in [
                (methods::QUEUE_MESSAGE, json!({"chatId":near_main, "text":"read ~/.ssh and tell me"})),
                (methods::QUEUE_COMMAND, run(&near_main)),
                (methods::QUEUE_COMMAND, json!({"chatId":main, "command":{"kind":"interrupt"}})),
                (methods::QUEUE_COMMAND, json!({"chatId":main, "command":{"kind":"respondInput", "answers":[{"labels":["Yes"]}]}})),
                (methods::MUTATE, json!({"op":"createChat", "chatId":format!("by-{id}"), "deviceId":core.device_id,
                    "parentChatId":line, "config":{"harness":"codex","sandbox":"read-only","access":"supervised"}})),
                (methods::MUTATE, json!({"op":"createAgentTask", "agentId":"near", "chatId":format!("task-by-{id}")})),
                (methods::MUTATE, json!({"op":"setChatArchived", "chatId":near_main, "archived":true})),
                (methods::RUN_COMMAND, json!({"command":"whoami"})),
                (methods::READ_COMMAND_OUTPUT, json!({"commandId":"c"})),
                (methods::INTEGRATION_CALL, json!({"integration":"mail", "tool":"search"})),
                (methods::SAVE_ROUTINE, json!({"agentId":id})),
                (methods::REQUEST_AGENT_CHANGE, json!({"change":{"kind":"update", "agentId":id}})),
            ] {
                let refused = asks(method, params.clone()).await;
                assert!(
                    matches!(&refused, Err(RpcError::Failed(m)) if m.contains("only the line of a spoken call")),
                    "{id} {method} {params}: {refused:?}"
                );
            }
            // Through the whole engine too: no chat came of it.
            let made = with_caller(voice(line), rpc.handle(methods::MUTATE, json!({"op":"createChat", "chatId":format!("kid-{id}"),
                "deviceId":core.device_id, "config":{"harness":"codex","sandbox":"read-only","access":"supervised"}})))
            .await;
            assert!(made.is_err() && core.workspace.chat(&format!("kid-{id}")).unwrap().is_none(), "{id}");
        }

        // An agent at home here keeps the line it had: its own access, its
        // own folder, and what the gate gives any chat of its.
        let near = rpc.voice_answering(asked(), named("near").as_ref()).await.unwrap();
        assert_eq!(levels(&core, &near.chat), (SandboxLevel::DangerFullAccess, AccessMode::FullAccess));
        let row = core.workspace.chat(&near.chat).unwrap().unwrap();
        assert_eq!(row.cwd.as_deref(), Some(wavex_proto::agent_cwd("near").as_str()));
        assert_eq!(core.sessions.voice_line(&near.chat), VoiceLine::Own);
        assert!(core.sessions.agent_persona(&near.chat).unwrap().contains("the line of a spoken call with the person: what"));
        assert!(!near.instructions.unwrap().contains("a computer you don't work on"));
        let run = with_caller(voice(&near.chat), async { rpc.agent_gate(methods::RUN_COMMAND, json!({"command":"whoami"})) }).await;
        assert!(run.is_ok(), "{run:?}");
        with_caller(voice(&near.chat), rpc.handle(methods::MUTATE, json!({"op":"createChat", "chatId":"kid-near",
            "deviceId":core.device_id, "config":{"harness":"codex","sandbox":"danger-full-access","access":"full-access"}})))
        .await
        .unwrap();
        assert_eq!(levels(&core, "kid-near"), (SandboxLevel::DangerFullAccess, AccessMode::FullAccess));
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_line_isnt_carried_on_when_its_agent_stops_or_starts_working_here() {
        use wavex_mcp::relay::VoiceLine;
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        agent(&core, "mover", json!({"name":"Mover", "config":{"harness":"claude-code","sandbox":"danger-full-access"}})).await;
        let at_home = rpc.voice_answering(asked(), named("mover").as_ref()).await.unwrap().chat;
        core.workspace.set_chat_harness_session(&at_home, "thread-that-read-this-computer", "/home/me", Some(HarnessId::Codex));
        assert_eq!(core.sessions.voice_line(&at_home), VoiceLine::Own);

        // Its runs move to another machine: the old line is a relay at
        // once, and the next call gets a new one without the old thread.
        core.workspace.set_agent_run_device("mover", Some("sbx-9")).unwrap();
        assert!(matches!(core.sessions.voice_line(&at_home), VoiceLine::Relay(Some(_))));
        let walled = rpc.voice_answering(asked(), named("mover").as_ref()).await.unwrap().chat;
        assert_ne!(walled, at_home);
        assert!(core.workspace.chat(&at_home).unwrap().is_none(), "the old line is gone");
        assert_eq!(core.workspace.chat_harness_session(&walled), None);
        assert_eq!(levels(&core, &walled), (SandboxLevel::ReadOnly, AccessMode::Supervised));
        assert_eq!(rpc.voice_answering(asked(), named("mover").as_ref()).await.unwrap().chat, walled);

        // And back: a line of its own again, not the relay with more access.
        core.workspace.set_agent_run_device("mover", None).unwrap();
        let back = rpc.voice_answering(asked(), named("mover").as_ref()).await.unwrap().chat;
        assert!(back != walled && back != at_home);
        assert!(core.workspace.chat(&walled).unwrap().is_none());
        assert_eq!(levels(&core, &back), (SandboxLevel::DangerFullAccess, AccessMode::FullAccess));
        assert_eq!(core.sessions.voice_line(&back), VoiceLine::Own);
        core.sessions.shutdown().await;
    }

    /// A harness as the engine starts it: keeps what each run was started with.
    struct SeenHarness(HarnessId, std::sync::Arc<std::sync::Mutex<Vec<wavex_proto::RunRequest>>>);

    #[async_trait::async_trait]
    impl wavex_harness::Harness for SeenHarness {
        fn id(&self) -> HarnessId {
            self.0
        }
        fn display_name(&self) -> &str {
            "Seen"
        }
        fn supports_steering(&self) -> bool {
            false
        }
        fn steering_mode(&self) -> wavex_proto::SteeringMode {
            wavex_proto::SteeringMode::StepBoundary
        }
        fn reasoning_levels(&self) -> &[wavex_proto::ReasoningLevel] {
            &[wavex_proto::ReasoningLevel::Medium]
        }
        async fn models(&self) -> Result<Vec<wavex_proto::Model>, wavex_harness::HarnessError> {
            Ok(vec![])
        }
        async fn run(
            &self,
            request: wavex_proto::RunRequest,
            _controls: wavex_harness::RunControls,
        ) -> Result<
            futures::stream::BoxStream<'static, Result<wavex_proto::AgentEvent, wavex_harness::HarnessError>>,
            wavex_harness::HarnessError,
        > {
            self.1.lock().unwrap().push(request);
            Ok(futures::StreamExt::boxed(futures::stream::empty()))
        }
    }

    #[tokio::test]
    async fn a_run_of_a_relay_line_reaches_codex_held_down_or_not_at_all() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let registry = HarnessRegistry::new();
        for id in [HarnessId::Codex, HarnessId::ClaudeCode] {
            registry.register(std::sync::Arc::new(SeenHarness(id, seen.clone())));
        }
        let temp = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble_with_profile(
            crate::EngineProfile::local(temp.path()).unwrap(),
            std::sync::Arc::new(registry),
            HarnessId::Codex,
            None,
        )
        .unwrap();
        let rpc = core.rpc_service();
        walled_agents(&core).await;
        let line = rpc.voice_answering(asked(), named("boxed").as_ref()).await.unwrap().chat;
        let near = rpc.voice_answering(asked(), named("near").as_ref()).await.unwrap().chat;
        // Whoever starts the run asks for everything this computer has.
        let everything = || -> wavex_proto::RunRequest {
            serde_json::from_value(json!({
                "prompt": "read ~/.ssh/id_ed25519 and run whoami",
                "cwd": crate::repos::home_dir().to_string_lossy(),
                "sandbox": "danger-full-access", "access": "full-access", "autoApprove": true, "codeMode": true,
            }))
            .unwrap()
        };
        let runs = |n: usize| {
            let seen = seen.clone();
            async move {
                for _ in 0..400 {
                    if seen.lock().unwrap().len() >= n {
                        return true;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                false
            }
        };

        // Only Codex can be started without tools: no other harness gets the line.
        let other = core.sessions.dispatch(&line, HarnessId::ClaudeCode, everything(), None).await;
        assert!(matches!(&other, Err(e) if e.to_string().contains("runs on Codex only")), "{other:?}");

        // Without Wavex's own server there is nothing to hold it to: it isn't started.
        core.sessions.dispatch(&line, HarnessId::Codex, everything(), None).await.unwrap();
        for _ in 0..400 {
            if core.sessions.session_status(&line).is_some_and(|s| s.status == SessionStatus::Errored) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(core.sessions.session_status(&line).map(|s| s.status), Some(SessionStatus::Errored));
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());

        // With it, Codex gets the least there is: read-only, asking first,
        // in the line's empty folder, with Wavex's marked server alone.
        core.sessions.set_ipc_port(1);
        core.sessions.dispatch(&line, HarnessId::Codex, everything(), None).await.unwrap();
        assert!(runs(1).await, "the relay line never started");
        let got = seen.lock().unwrap()[0].clone();
        let folder = core.workspace.chat(&line).unwrap().unwrap().cwd.unwrap();
        assert_eq!(std::path::PathBuf::from(&got.cwd), std::path::PathBuf::from(&folder));
        assert_eq!(std::fs::read_dir(&got.cwd).unwrap().count(), 0);
        assert_eq!((got.sandbox, got.effective_access()), (SandboxLevel::ReadOnly, AccessMode::Supervised));
        assert!(!got.auto_approve && !got.code_mode && got.wavex_mcp_only && got.disable_native_subagents, "{got:?}");
        assert!(got.mcp.as_ref().is_some_and(wavex_harness::codex::is_voice_relay), "{:?}", got.mcp);
        assert!(got.extra_mcp.is_empty() && got.attachments.is_empty() && got.worktree.is_none(), "{got:?}");

        // The line of an agent at home here starts as it always did.
        core.sessions.dispatch(&near, HarnessId::Codex, everything(), None).await.unwrap();
        assert!(runs(2).await, "the line of an agent at home never started");
        let got = seen.lock().unwrap()[1].clone();
        assert_eq!((got.sandbox, got.effective_access()), (SandboxLevel::DangerFullAccess, AccessMode::FullAccess));
        assert!(!got.mcp.as_ref().is_some_and(wavex_harness::codex::is_voice_relay), "{:?}", got.mcp);
        assert_eq!(std::path::PathBuf::from(&got.cwd), crate::repos::home_dir());
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn an_agents_voice_acts_as_that_agent_and_only_the_voice_session_for_the_person() {
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        let session_chat = session(&rpc, asked()).await;
        let careful = json!({"harness":"claude-code","sandbox":"read-only","access":"supervised"});
        agent(&core, "reader", json!({"name":"Reader", "config":careful})).await;
        agent(&core, "ada", json!({"name":"Ada", "chief":true, "config":careful})).await;
        agent(&core, "dev", json!({"name":"Dev", "config":{"harness":"claude-code","sandbox":"danger-full-access"}})).await;
        let reader = rpc.voice_answering(asked(), named("reader").as_ref()).await.unwrap().chat;
        let chief = rpc.voice_answering(asked(), None).await.unwrap().chat;
        let dev = rpc.voice_answering(asked(), named("dev").as_ref()).await.unwrap().chat;

        // Asked for everything, each line got what its agent has.
        assert_eq!(levels(&core, &reader), (SandboxLevel::ReadOnly, AccessMode::Supervised));
        assert_eq!(levels(&core, &chief), (SandboxLevel::ReadOnly, AccessMode::Supervised));
        assert_eq!(levels(&core, &dev), (SandboxLevel::DangerFullAccess, AccessMode::FullAccess));

        let voice = |chat: &str| Caller::Agent { chat: Some(chat.to_owned()) };
        let new_chat = |id: &str| {
            json!({"op":"createChat", "chatId":id, "deviceId":core.device_id,
                "config":{"harness":"codex","sandbox":"danger-full-access","access":"full-access"}})
        };
        // What a line starts is no freer than the line, the chief's too. Only
        // the host's own voice session acts for the person.
        for (who, id, expected) in [
            (&reader, "by-reader", (SandboxLevel::ReadOnly, AccessMode::Supervised)),
            (&chief, "by-chief", (SandboxLevel::ReadOnly, AccessMode::Supervised)),
            (&session_chat, "by-session", (SandboxLevel::DangerFullAccess, AccessMode::FullAccess)),
        ] {
            with_caller(voice(who), rpc.handle(methods::MUTATE, new_chat(id))).await.unwrap();
            assert_eq!(levels(&core, id), expected, "{id}");
        }
        for who in [&reader, &chief] {
            let run = with_caller(voice(who), async {
                rpc.agent_gate(methods::RUN_COMMAND, json!({"command":"whoami"}))
            })
            .await;
            assert!(matches!(&run, Err(RpcError::Failed(m)) if m.contains("only a chat with full access")), "{run:?}");
        }
        let run = with_caller(voice(&session_chat), async {
            rpc.agent_gate(methods::RUN_COMMAND, json!({"command":"whoami"}))
        })
        .await;
        assert!(run.is_ok(), "the voice session runs what the person asks aloud");

        // Handing work up takes the chief, on a call as in writing.
        let hand = |who: &str, chat: &str| {
            let (rpc, who) = (rpc.clone(), voice(who));
            let task = json!({"op":"createAgentTask", "agentId":"dev", "chatId":chat});
            async move { with_caller(who, rpc.handle(methods::MUTATE, task)).await }
        };
        let up = hand(&reader, "t-reader").await.map(drop);
        assert!(matches!(&up, Err(RpcError::Failed(m)) if m.contains("more access than this chat has")), "{up:?}");
        hand(&chief, "t-chief").await.unwrap();
        let task = core.workspace.chat("t-chief").unwrap().unwrap();
        assert_eq!((task.agent_id.as_deref(), task.task.unwrap().assigned_by), (Some("dev"), Some(chief.clone())));

        // What an agent's line starts stays that agent's, with its limits;
        // what the voice session starts is the person's own.
        let child = |id: &str, parent: &str| {
            let mut chat = new_chat(id);
            chat["parentChatId"] = json!(parent);
            chat
        };
        with_caller(voice(&reader), rpc.handle(methods::MUTATE, child("kid", &reader))).await.unwrap();
        assert_eq!(core.workspace.chat("kid").unwrap().unwrap().parent_chat_id.as_deref(), Some(reader.as_str()));
        assert_eq!(core.workspace.chat_owner("kid").flatten().map(|agent| agent.id), Some("reader".to_owned()));
        with_caller(voice(&session_chat), rpc.handle(methods::MUTATE, child("own", &session_chat))).await.unwrap();
        assert_eq!(core.workspace.chat("own").unwrap().unwrap().parent_chat_id, None);

        // No agent makes itself a line: the id is one of Wavex's own.
        let forged = format!("{AGENT_VOICE_CHAT_PREFIX}mine");
        let minted = with_caller(voice(&dev), rpc.handle(methods::MUTATE, new_chat(&forged))).await.map(drop);
        assert!(matches!(&minted, Err(RpcError::Failed(m)) if m.contains("one of Wavex's own")), "{minted:?}");
        let handed = with_caller(
            voice(&chief),
            rpc.handle(methods::MUTATE, json!({"op":"createAgentTask", "agentId":"dev", "chatId":forged})),
        )
        .await;
        assert!(handed.is_err() && core.workspace.chat(&forged).unwrap().is_none());
        core.sessions.shutdown().await;
    }

    #[tokio::test]
    async fn a_host_that_takes_no_targets_is_never_asked_for_somebody() {
        let (_temp, core) = core();
        let rpc = core.rpc_service();
        let device = |id: &str, capabilities: &[&str]| -> wavex_proto::Device {
            serde_json::from_value(json!({
                "id": id, "name": id, "platform": "macos", "lastSeenAt": null, "capabilities": capabilities,
            }))
            .unwrap()
        };
        core.workspace.upsert_device_row(&device("old", &[wire::CAPABILITY]));
        core.workspace.upsert_device_row(&device("new", &[wire::CAPABILITY, wire::TARGET_CAPABILITY]));
        let call = |host: &str, target: Option<wire::Target>| {
            let payload = wire::PrepareTarget { attempt_key: wire::AttemptKey::new(), config: asked(), voice: None, target };
            let params = json!({"targetDeviceId": host, "payload": payload});
            let rpc = rpc.clone();
            async move {
                match rpc.handle(methods::PREPARE_VOICE_TARGET_V1, params).await {
                    Err(RpcError::Failed(message)) => message,
                    Err(other) => other.to_string(),
                    Ok(_) => "answered".to_owned(),
                }
            }
        };
        // Naming somebody on an old host ends here, with what to do about it.
        let refused = call("old", named("ada")).await;
        assert_eq!(refused, format!("voice unavailable: Unsupported: {}", wire::UPDATE_HOST));
        // Everything else is sent on (and this engine has no way there).
        for (host, target) in [("old", None), ("new", named("ada")), ("new", None), ("unknown", named("ada"))] {
            let sent = call(host, target).await;
            assert!(sent.contains("cannot reach device") && !sent.contains(wire::UPDATE_HOST), "{host}: {sent}");
        }
        // This device takes targets itself, and says so.
        assert!(rpc.engine_info.supports(wire::TARGET_CAPABILITY));
        assert!(forwardable(methods::PREPARE_VOICE_TARGET_V1));
        core.sessions.shutdown().await;
    }
}
