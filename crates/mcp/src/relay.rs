//! A call's line that is only a relay.
//!
//! A spoken call with an agent runs through a hidden chat on the device the
//! call is held on. An agent that isn't at home there (it runs in a sandbox,
//! in Cloud, or on another computer) was never given that device: its line
//! there passes what is said on to the agent's main chat and reads the
//! answer back, and does nothing else. The engine and these tools both go by
//! the rule here, so neither can be talked out of it.

use wavex_proto::{Agent, AgentPlace, Chat};

/// The only tools a relay line is offered and may call, each with the
/// agent's main chat as its `chat`.
pub const RELAY_TOOLS: [&str; 3] = ["send_message", "wait_for_turn", "read_chat"];

/// What the chat a call speaks through may do on `here`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceLine {
    /// Not a relay: the chat goes by its own config and its agent's limits.
    Own,
    /// Only hands on to this chat. `None` when there is nothing to hand on
    /// to, or whose line it is can't be told: the line then does nothing.
    Relay(Option<String>),
}

/// Whether `agent` is at home on `here`: it runs there, as the person does.
pub fn at_home(agent: &Agent, here: &str) -> bool {
    agent.place == AgentPlace::Host && agent.run_device() == here
}

/// What `chat_id` is on `here`. A line whose row or agent is gone is a relay
/// to nobody rather than a chat with every tool.
pub fn voice_line(chat_id: &str, chats: &[Chat], agents: &[Agent], here: &str) -> VoiceLine {
    if !wavex_proto::voice::is_agent_voice_chat(chat_id) {
        return VoiceLine::Own;
    }
    let agent = chats
        .iter()
        .find(|chat| chat.id == chat_id)
        .and_then(|chat| chat.agent_id.as_deref())
        .and_then(|id| agents.iter().find(|agent| agent.id == id));
    match agent {
        Some(agent) if at_home(agent, here) => VoiceLine::Own,
        Some(agent) => VoiceLine::Relay(agent.main_chat_id.clone().filter(|_| !agent.archived)),
        None => VoiceLine::Relay(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(patch: serde_json::Value) -> Agent {
        let mut agent = json!({"id":"a", "name":"A", "homeDeviceId":"here", "mainChatId":"a-main",
            "createdAt":"2026-01-01T00:00:00Z"});
        agent.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
        serde_json::from_value(agent).unwrap()
    }

    fn line(id: &str, agent: Option<&str>) -> Chat {
        serde_json::from_value(json!({"id":id, "deviceId":"here", "archived":false, "agentId":agent,
            "createdAt":"2026-01-01T00:00:00Z"}))
        .unwrap()
    }

    #[test]
    fn only_the_line_of_an_agent_at_home_here_is_more_than_a_relay() {
        let id = "voice-orchestrator-agent-1";
        let chats = [line(id, Some("a"))];
        let on = |agent: Agent, here: &str| voice_line(id, &chats, &[agent], here);
        let relay = VoiceLine::Relay(Some("a-main".into()));
        assert_eq!(on(agent(json!({})), "here"), VoiceLine::Own);
        assert_eq!(on(agent(json!({})), "another-computer"), relay);
        assert_eq!(on(agent(json!({"place":"sandbox", "runDeviceId":"sbx-1"})), "here"), relay);
        assert_eq!(on(agent(json!({"place":"sandbox", "runDeviceId":"sbx-1"})), "sbx-1"), relay);
        assert_eq!(on(agent(json!({"place":"cloud", "runDeviceId":"cloud-1"})), "here"), relay);
        // A place a newer build named is never taken for this computer.
        assert_eq!(on(agent(json!({"place":"orbit"})), "here"), relay);

        // Nothing to hand on to, or nobody's line: a relay to nobody.
        assert_eq!(on(agent(json!({"place":"sandbox", "archived":true})), "here"), VoiceLine::Relay(None));
        assert_eq!(on(agent(json!({"place":"sandbox", "mainChatId":null})), "here"), VoiceLine::Relay(None));
        assert_eq!(voice_line(id, &[], &[agent(json!({}))], "here"), VoiceLine::Relay(None));
        assert_eq!(voice_line(id, &[line(id, None)], &[agent(json!({}))], "here"), VoiceLine::Relay(None));
        assert_eq!(voice_line(id, &chats, &[], "here"), VoiceLine::Relay(None));

        // Any other chat is no line: the voice session, a main chat, a task.
        for other in ["voice-orchestrator-7c1d", "a-main", "task"] {
            let chats = [line(other, Some("a"))];
            let boxed = agent(json!({"place":"sandbox"}));
            assert_eq!(voice_line(other, &chats, &[boxed], "here"), VoiceLine::Own, "{other}");
        }
    }
}
