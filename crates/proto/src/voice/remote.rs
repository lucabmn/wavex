use super::{VoiceLease, VoiceRejection};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

pub const CAPABILITY: &str = "voice-client-media-v1";
/// A host that takes a call for one agent or one chat (`PrepareVoiceTargetV1`).
/// The older messages refuse fields they don't know, so who answers is a
/// message of its own and never a field on `PrepareVoiceV2`.
pub const TARGET_CAPABILITY: &str = "voice-target-v1";
pub const MAX_TARGET_ID_BYTES: usize = 128;
/// What a caller is told when it names who should answer and the host can't
/// say: the engine words it so, after the rejection's name.
pub const UPDATE_HOST: &str = "Update Wavex there";
pub const MAX_SDP_BYTES: usize = 64 * 1024;
pub const HEARTBEAT_SECS: u64 = 5;
pub const LEASE_SECS: u64 = 15;
pub const ATTEMPT_TTL_SECS: u64 = 300;
pub const MAX_ATTEMPTS: usize = 256;

pub mod methods {
    pub const VOICE_CAPABILITIES_V2: &str = "VoiceCapabilitiesV2";
    pub const PREPARE_VOICE_V2: &str = "PrepareVoiceV2";
    pub const OWN_VOICE_V2: &str = "OwnVoiceV2";
    pub const NEGOTIATE_VOICE_V2: &str = "NegotiateVoiceV2";
    pub const CONFIRM_VOICE_MEDIA_V2: &str = "ConfirmVoiceMediaV2";
    pub const REPORT_VOICE_MEDIA_V2: &str = "ReportVoiceMediaV2";
    pub const STOP_VOICE_V2: &str = "StopVoiceV2";
    pub const CANCEL_VOICE_ATTEMPT_V2: &str = "CancelVoiceAttemptV2";
    pub const VOICE_CLIENT_CODEX_V2: &str = "VoiceClientCodexV2";
    pub const PREPARE_VOICE_TARGET_V1: &str = "PrepareVoiceTargetV1";
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct AttemptKey(String);
impl AttemptKey {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl Default for AttemptKey {
    fn default() -> Self {
        Self::new()
    }
}
impl fmt::Debug for AttemptKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AttemptKey([redacted])")
    }
}
impl<'de> Deserialize<'de> for AttemptKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let id = uuid::Uuid::parse_str(&s)
            .map_err(|_| serde::de::Error::custom("invalid attempt key"))?;
        if id.get_version_num() != 4 {
            return Err(serde::de::Error::custom(
                "attempt key must be random UUID v4",
            ));
        }
        Ok(Self(id.to_string()))
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Sdp(String);
impl Sdp {
    pub fn new(value: String) -> Result<Self, VoiceRejection> {
        if value.is_empty() || value.len() > MAX_SDP_BYTES {
            return Err(VoiceRejection::Protocol);
        }
        Ok(Self(value))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for Sdp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sdp([redacted])")
    }
}
impl<'de> Deserialize<'de> for Sdp {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(d)?)
            .map_err(|_| serde::de::Error::custom("invalid SDP length"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope<T> {
    pub target_device_id: String,
    pub payload: T,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lease {
    pub host_device_id: String,
    pub voice: VoiceLease,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Capabilities {
    pub protocol: String,
    pub client_webrtc: bool,
    pub voices: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Prepare {
    pub attempt_key: AttemptKey,
    pub config: crate::ChatConfig,
    #[serde(default)]
    pub voice: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Prepared {
    pub lease: Lease,
    pub chat_id: String,
    pub voices: Vec<String>,
    pub heartbeat_seconds: u64,
    pub lease_seconds: u64,
}
/// Who a call is for: `{"agentId":…}` or `{"chatId":…}`, never both.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "TargetWire")]
pub enum Target {
    AgentId(String),
    ChatId(String),
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum TargetWire {
    AgentId(String),
    ChatId(String),
}
impl TryFrom<TargetWire> for Target {
    type Error = &'static str;
    fn try_from(wire: TargetWire) -> Result<Self, Self::Error> {
        let target = match wire {
            TargetWire::AgentId(id) => Self::AgentId(id),
            TargetWire::ChatId(id) => Self::ChatId(id),
        };
        // An id is looked up, never a path or a line of text.
        let id = target.id();
        if id.is_empty() || id.len() > MAX_TARGET_ID_BYTES || id.chars().any(char::is_control) {
            return Err("invalid voice target");
        }
        Ok(target)
    }
}
impl Target {
    pub fn id(&self) -> &str {
        match self {
            Self::AgentId(id) | Self::ChatId(id) => id,
        }
    }
}
/// `PrepareVoiceV2` with who should answer. No target is the host's own
/// choice: its chief when it has one, else its voice session.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrepareTarget {
    pub attempt_key: AttemptKey,
    pub config: crate::ChatConfig,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
}
impl From<Prepare> for PrepareTarget {
    fn from(p: Prepare) -> Self {
        Self {
            attempt_key: p.attempt_key,
            config: p.config,
            voice: p.voice,
            target: None,
        }
    }
}
/// What is sent to a host for a [`PrepareTarget`].
#[derive(Clone, Debug)]
pub enum Asked {
    Target(PrepareTarget),
    /// The old message, for a host that takes no targets.
    Legacy(Prepare),
}
impl PrepareTarget {
    /// A host without [`TARGET_CAPABILITY`] still takes a call that names
    /// nobody, the old way. One that names somebody isn't sent there: the
    /// host would answer as somebody else.
    pub fn asked(self, host_takes_targets: bool) -> Result<Asked, VoiceRejection> {
        match (host_takes_targets, &self.target) {
            (true, _) => Ok(Asked::Target(self)),
            (false, Some(_)) => Err(VoiceRejection::Unsupported),
            (false, None) => Ok(Asked::Legacy(Prepare {
                attempt_key: self.attempt_key,
                config: self.config,
                voice: self.voice,
            })),
        }
    }
}
/// The reply to `PrepareVoiceTargetV1`: [`Prepared`] and who answers. Unlike
/// the older replies it takes fields it doesn't know, so a newer host can say
/// more without a new method.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetPrepared {
    pub lease: Lease,
    pub chat_id: String,
    pub voices: Vec<String>,
    pub heartbeat_seconds: u64,
    pub lease_seconds: u64,
    /// The agent that answers; `None` is the host's voice session or a chat
    /// of no agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The call speaks in `chat_id` itself, not through a chat of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
}
impl From<Prepared> for TargetPrepared {
    fn from(p: Prepared) -> Self {
        Self {
            lease: p.lease,
            chat_id: p.chat_id,
            voices: p.voices,
            heartbeat_seconds: p.heartbeat_seconds,
            lease_seconds: p.lease_seconds,
            agent_id: None,
            direct: false,
        }
    }
}
impl TargetPrepared {
    /// The reply an older caller parses.
    pub fn legacy(self) -> Prepared {
        Prepared {
            lease: self.lease,
            chat_id: self.chat_id,
            voices: self.voices,
            heartbeat_seconds: self.heartbeat_seconds,
            lease_seconds: self.lease_seconds,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Negotiate {
    pub lease: Lease,
    pub negotiation_id: AttemptKey,
    pub offer: Sdp,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Negotiated {
    pub negotiation_id: AttemptKey,
    pub answer: Sdp,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Confirm {
    pub lease: Lease,
    pub negotiation_id: AttemptKey,
    pub muted: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MediaState {
    Ready,
    Failed,
    Closed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub lease: Lease,
    pub sequence: u64,
    pub muted: bool,
    pub state: MediaState,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ack {
    pub sequence: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cancel {
    pub attempt_key: AttemptKey,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_redacted_signaling_and_attempts() {
        assert!(Sdp::new("é".repeat(MAX_SDP_BYTES / 2 + 1)).is_err());
        assert!(serde_json::from_str::<Sdp>("\"\"").is_err());
        let s = Sdp::new("SECRET SDP".into()).unwrap();
        assert!(!format!("{s:?}").contains("SECRET"));
        let key = AttemptKey::new();
        assert!(!format!("{key:?}").contains(key.expose()));
        assert_eq!(
            serde_json::from_str::<AttemptKey>(&serde_json::to_string(&key).unwrap()).unwrap(),
            key
        );
        assert!(serde_json::from_str::<AttemptKey>("\"predictable\"").is_err());
        assert!(
            serde_json::from_str::<Cancel>(&format!(
                r#"{{"attemptKey":"{}","extra":1}}"#,
                key.expose()
            ))
            .is_err()
        );
    }
    fn config() -> crate::ChatConfig {
        serde_json::from_value(serde_json::json!({"harness":"codex","sandbox":"workspace-write"}))
            .unwrap()
    }
    #[test]
    fn a_target_is_one_agent_or_one_chat() {
        let agent: Target = serde_json::from_str(r#"{"agentId":"ada"}"#).unwrap();
        assert_eq!(agent, Target::AgentId("ada".into()));
        assert_eq!(serde_json::to_string(&agent).unwrap(), r#"{"agentId":"ada"}"#);
        let chat: Target = serde_json::from_str(r#"{"chatId":"c1"}"#).unwrap();
        assert_eq!((chat.id(), &chat), ("c1", &Target::ChatId("c1".into())));
        for bad in [
            r#"{"agentId":"ada","chatId":"c1"}"#.to_owned(),
            r#"{"deviceId":"d"}"#.to_owned(),
            r#"{"agentId":""}"#.to_owned(),
            r#"{"chatId":"a
b"}"#.to_owned(),
            r#"{}"#.to_owned(),
            r#""ada""#.to_owned(),
            format!(r#"{{"agentId":"{}"}}"#, "a".repeat(MAX_TARGET_ID_BYTES + 1)),
        ] {
            assert!(serde_json::from_str::<Target>(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn the_old_prepare_refuses_a_target_and_the_new_one_stays_strict() {
        let key = AttemptKey::new();
        let named = serde_json::json!({
            "attemptKey": key, "config": config(), "target": {"agentId": "ada"},
        });
        // Why the target is a method of its own: an older host would refuse
        // the whole call over the field.
        assert!(serde_json::from_value::<Prepare>(named.clone()).is_err());
        let parsed: PrepareTarget = serde_json::from_value(named.clone()).unwrap();
        assert_eq!(parsed.target, Some(Target::AgentId("ada".into())));
        assert_eq!(serde_json::to_value(&parsed).unwrap()["target"], named["target"]);
        let mut extra = named;
        extra["mood"] = serde_json::json!("cheerful");
        assert!(serde_json::from_value::<PrepareTarget>(extra).is_err());
        // Naming nobody is the old message with a new name.
        let plain = serde_json::json!({"attemptKey": key, "config": config()});
        let parsed: PrepareTarget = serde_json::from_value(plain.clone()).unwrap();
        assert_eq!(parsed.target, None);
        assert_eq!(serde_json::to_value(&parsed).unwrap().get("target"), None);
        assert!(serde_json::from_value::<Prepare>(plain).is_ok());
    }
    #[test]
    fn a_host_without_targets_gets_the_old_message_or_nothing() {
        let request = |target| PrepareTarget {
            attempt_key: AttemptKey::new(),
            config: config(),
            voice: Some("ember".into()),
            target,
        };
        let named = Some(Target::ChatId("c1".into()));
        assert!(matches!(request(named.clone()).asked(true), Ok(Asked::Target(p)) if p.target == named));
        assert!(matches!(request(None).asked(true), Ok(Asked::Target(p)) if p.target.is_none()));
        let plain = request(None);
        let key = plain.attempt_key.clone();
        match plain.asked(false) {
            Ok(Asked::Legacy(old)) => {
                assert_eq!((old.attempt_key, old.voice.as_deref()), (key, Some("ember")));
                assert_eq!(old.config, config());
            }
            other => panic!("expected the old message, got {other:?}"),
        }
        assert_eq!(request(named).asked(false).unwrap_err(), VoiceRejection::Unsupported);
    }
    #[test]
    fn the_new_reply_says_who_answers_and_folds_back_into_the_old_one() {
        let old = Prepared {
            lease: Lease {
                host_device_id: "host".into(),
                voice: VoiceLease { session_id: "s".into(), generation: 3, token: "t".into() },
            },
            chat_id: "voice-orchestrator-1".into(),
            voices: vec!["ember".into()],
            heartbeat_seconds: HEARTBEAT_SECS,
            lease_seconds: LEASE_SECS,
        };
        let old_json = serde_json::to_value(&old).unwrap();
        // A host that answered the old way is read as nobody in particular.
        let read: TargetPrepared = serde_json::from_value(old_json.clone()).unwrap();
        assert_eq!((read.agent_id.as_deref(), read.direct), (None, false));
        assert_eq!(serde_json::to_value(&read).unwrap(), old_json);
        let mut new = TargetPrepared::from(old);
        new.agent_id = Some("ada".into());
        new.direct = true;
        let mut wire = serde_json::to_value(&new).unwrap();
        assert_eq!((&wire["agentId"], &wire["direct"]), (&serde_json::json!("ada"), &serde_json::json!(true)));
        // The old reply is strict, so it is never handed the new fields.
        assert!(serde_json::from_value::<Prepared>(wire.clone()).is_err());
        assert_eq!(serde_json::to_value(new.legacy()).unwrap(), old_json);
        wire["later"] = serde_json::json!(1);
        assert!(serde_json::from_value::<TargetPrepared>(wire).is_ok());
    }
    #[test]
    fn routed_payload_stays_strict() {
        let value =
            serde_json::json!({"targetDeviceId":"host","payload":{"attemptKey":AttemptKey::new()}});
        assert!(serde_json::from_value::<Envelope<Cancel>>(value.clone()).is_ok());
        assert!(serde_json::from_value::<Cancel>(value).is_err());
    }
}
