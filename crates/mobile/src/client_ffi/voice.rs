use super::*;
use crate::orb::VoiceOrb;
use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use wavex_proto::voice::{
    VoicePhase, VoiceRejection, VoiceRole, VoiceWork,
    remote::{self as wire, Sdp},
};
use wavex_voice_session::{VoiceControlTransport, VoiceMediaEndpoint, VoiceView};

#[derive(Clone, Copy, uniffi::Enum)]
pub enum VoiceMediaOperation {
    Prepare,
    Offer,
    ApplyAnswer,
    SetMuted,
    Levels,
    Close,
}
#[derive(Clone, uniffi::Record)]
pub struct VoiceMediaRequest {
    pub request_id: u64,
    pub operation: VoiceMediaOperation,
    pub sdp: Option<String>,
    pub muted: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceMediaFailure {
    PermissionDenied,
    Unavailable,
}
#[uniffi::export(with_foreign)]
pub trait VoiceMediaListener: Send + Sync {
    fn on_request(&self, request: VoiceMediaRequest);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceCallPhase {
    Connecting,
    Active,
    Ending,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceCallWork {
    Idle,
    Working,
    AwaitingInput,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceSpeaker {
    User,
    Assistant,
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct VoiceCallState {
    pub phase: VoiceCallPhase,
    pub orb: VoiceOrb,
    pub chat_id: Option<String>,
    pub work: VoiceCallWork,
    pub muted: bool,
    pub speaking: bool,
    pub caption: String,
    pub caption_speaker: Option<VoiceSpeaker>,
    pub caption_item: Option<String>,
    pub microphone: f32,
    pub speaker: f32,
    pub voices: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceEndReason {
    MicrophoneDenied,
    AudioUnavailable,
    SignInRequired,
    UsageUnavailable,
    Busy,
    HostUnavailable,
    HostIncompatible,
    ConnectionLost,
}
impl From<VoiceRejection> for VoiceEndReason {
    fn from(reason: VoiceRejection) -> Self {
        use VoiceRejection::*;
        match reason {
            MicrophonePermissionDenied => Self::MicrophoneDenied,
            DeviceUnavailable | MicrophoneMetadataMissing => Self::AudioUnavailable,
            ChatgptRequired => Self::SignInRequired,
            IncludedUsageUnavailable | CreditExclusionUnverified => Self::UsageUnavailable,
            Busy => Self::Busy,
            RemoteHost => Self::HostUnavailable,
            Disabled
            | Unsupported
            | WrongHarness
            | NativeRuntimeUnavailable
            | AudioFormatUnverified
            | DuplexUnverified => Self::HostIncompatible,
            InvalidLease | StaleGeneration | Overflow | Protocol => Self::ConnectionLost,
        }
    }
}
#[uniffi::export(with_foreign)]
pub trait VoiceSessionListener: Send + Sync {
    fn on_voice_state(&self, state: VoiceCallState);
    fn on_voice_closed(&self, reason: Option<VoiceEndReason>);
}

/// Who a call is for: one agent, or one chat. A call for nobody is the
/// host's own choice: its chief when it has one, else its voice session.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceCallTarget {
    Agent { agent_id: String },
    Chat { chat_id: String },
}
impl TryFrom<VoiceCallTarget> for wire::Target {
    type Error = VoiceRejection;
    /// By the wire's own rule for an id, so a name no host would look up
    /// ends the call here and not as a dropped connection there.
    fn try_from(target: VoiceCallTarget) -> Result<Self, VoiceRejection> {
        let named = match target {
            VoiceCallTarget::Agent { agent_id } => serde_json::json!({ "agentId": agent_id }),
            VoiceCallTarget::Chat { chat_id } => serde_json::json!({ "chatId": chat_id }),
        };
        serde_json::from_value(named).map_err(|_| VoiceRejection::Disabled)
    }
}

/// Who answers a call, as the host says once it has taken it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct VoiceAnswer {
    /// The chat the call is kept in: its transcript.
    pub chat_id: String,
    /// The agent that answers; `None` is the host's voice session, or a
    /// chat of no agent.
    pub agent_id: Option<String>,
    /// The call speaks in `chat_id` itself, and not through a chat of its
    /// own that hands on to the agent's.
    pub direct: bool,
}
impl From<wire::TargetPrepared> for VoiceAnswer {
    fn from(prepared: wire::TargetPrepared) -> Self {
        Self {
            chat_id: prepared.chat_id,
            agent_id: prepared.agent_id,
            direct: prepared.direct,
        }
    }
}

/// Why a call placed with `start_voice_call` ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceCallEnd {
    MicrophoneDenied,
    AudioUnavailable,
    /// The host's Codex has no audio helper to speak with.
    RuntimeMissing,
    SignInRequired,
    UsageUnavailable,
    Busy,
    HostUnavailable,
    HostIncompatible,
    ConnectionLost,
    /// The call names who should answer and the host takes no such call:
    /// nothing was asked of it and the microphone never opened.
    /// `voice_update_host_hint` is what to do about it.
    UpdateHost,
    /// Whoever was named is archived, gone, or can't be spoken with there.
    CalleeUnavailable,
    /// A reason this build has no word for.
    Other,
}
impl VoiceCallEnd {
    /// `named`: the call said who should answer. `targets`: its host takes
    /// such calls.
    #[allow(unreachable_patterns)]
    fn of(reason: VoiceRejection, named: bool, targets: bool) -> Self {
        use VoiceRejection::*;
        match reason {
            MicrophonePermissionDenied => Self::MicrophoneDenied,
            DeviceUnavailable | MicrophoneMetadataMissing => Self::AudioUnavailable,
            NativeRuntimeUnavailable => Self::RuntimeMissing,
            ChatgptRequired => Self::SignInRequired,
            IncludedUsageUnavailable | CreditExclusionUnverified => Self::UsageUnavailable,
            Busy => Self::Busy,
            RemoteHost => Self::HostUnavailable,
            Unsupported if named && !targets => Self::UpdateHost,
            // A host says these of whoever was named; of a call that names
            // nobody they are said of the host itself.
            Disabled | WrongHarness if named => Self::CalleeUnavailable,
            Disabled | Unsupported | WrongHarness | AudioFormatUnverified | DuplexUnverified => {
                Self::HostIncompatible
            }
            InvalidLease | StaleGeneration | Overflow | Protocol => Self::ConnectionLost,
            // A reason added after this was written.
            _ => Self::Other,
        }
    }
}
#[uniffi::export(with_foreign)]
pub trait VoiceCallListener: Send + Sync {
    fn on_voice_state(&self, state: VoiceCallState);
    /// Who answers, once the host has taken the call and before anything is
    /// said. Not heard when the call ends first.
    fn on_voice_answered(&self, answer: VoiceAnswer);
    fn on_voice_closed(&self, reason: Option<VoiceCallEnd>);
}

#[uniffi::export]
pub fn voice_host_capability() -> String {
    wavex_proto::voice::remote::CAPABILITY.into()
}
/// What a device says of itself when it takes a call for one agent or one
/// chat. One without it still takes a call that names nobody.
#[uniffi::export]
pub fn voice_target_capability() -> String {
    wire::TARGET_CAPABILITY.into()
}
/// What to do about `VoiceCallEnd::UpdateHost`, as every Wavex words it.
#[uniffi::export]
pub fn voice_update_host_hint() -> String {
    wire::UPDATE_HOST.into()
}
#[uniffi::export]
pub fn default_voice_styles() -> Vec<String> {
    wavex_proto::voice::DEFAULT_VOICES
        .iter()
        .map(|voice| (*voice).to_owned())
        .collect()
}

fn call_state(view: &VoiceView) -> VoiceCallState {
    VoiceCallState {
        phase: match view.phase {
            VoicePhase::Active => VoiceCallPhase::Active,
            VoicePhase::Stopping | VoicePhase::Closed | VoicePhase::Failed => {
                VoiceCallPhase::Ending
            }
            VoicePhase::Checking | VoicePhase::Starting => VoiceCallPhase::Connecting,
        },
        orb: VoiceOrb::from_state(view.orb_state()),
        chat_id: view.chat_id().map(str::to_owned),
        work: match view.work() {
            VoiceWork::Idle => VoiceCallWork::Idle,
            VoiceWork::Working => VoiceCallWork::Working,
            VoiceWork::AwaitingInput => VoiceCallWork::AwaitingInput,
        },
        muted: view.muted(),
        speaking: view.playing(),
        caption: view.caption().to_owned(),
        caption_speaker: view.caption_role().map(|role| match role {
            VoiceRole::User => VoiceSpeaker::User,
            VoiceRole::Assistant => VoiceSpeaker::Assistant,
        }),
        caption_item: view.caption_item().map(str::to_owned),
        microphone: view.microphone_level(),
        speaker: view.speaker_level(),
        voices: view
            .snapshot
            .as_ref()
            .map(|s| s.voices.clone())
            .unwrap_or_default(),
    }
}

struct Reply {
    sdp: Option<String>,
    microphone: u16,
    speaker: u16,
}
struct PlatformMedia {
    listener: Arc<dyn VoiceMediaListener>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Reply, VoiceRejection>>>>,
    next: AtomicU64,
    closed: AtomicBool,
}
impl PlatformMedia {
    async fn request(
        &self,
        operation: VoiceMediaOperation,
        sdp: Option<String>,
        muted: bool,
    ) -> Result<Reply, VoiceRejection> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                return Err(VoiceRejection::InvalidLease);
            }
            if pending.len() >= 4 {
                return Err(VoiceRejection::Overflow);
            }
            pending.insert(id, tx);
        }
        struct Pending<'a>(&'a PlatformMedia, u64);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                self.0.pending.lock().unwrap().remove(&self.1);
            }
        }
        let _pending = Pending(self, id);
        self.listener.on_request(VoiceMediaRequest {
            request_id: id,
            operation,
            sdp,
            muted,
        });
        tokio::time::timeout(std::time::Duration::from_secs(30), rx)
            .await
            .map_err(|_| VoiceRejection::DeviceUnavailable)?
            .map_err(|_| VoiceRejection::DeviceUnavailable)?
    }
}
#[async_trait::async_trait]
impl VoiceMediaEndpoint for PlatformMedia {
    async fn prepare(&self) -> Result<(), VoiceRejection> {
        self.request(VoiceMediaOperation::Prepare, None, true)
            .await
            .map(|_| ())
    }
    async fn offer(&self) -> Result<Sdp, VoiceRejection> {
        Sdp::new(
            self.request(VoiceMediaOperation::Offer, None, true)
                .await?
                .sdp
                .ok_or(VoiceRejection::Protocol)?,
        )
    }
    async fn apply_answer(&self, answer: Sdp) -> Result<(), VoiceRejection> {
        self.request(
            VoiceMediaOperation::ApplyAnswer,
            Some(answer.expose().into()),
            true,
        )
        .await
        .map(|_| ())
    }
    async fn set_muted(&self, muted: bool) -> Result<(), VoiceRejection> {
        self.request(VoiceMediaOperation::SetMuted, None, muted)
            .await
            .map(|_| ())
    }
    async fn levels(&self) -> Result<(u16, u16), VoiceRejection> {
        let r = self
            .request(VoiceMediaOperation::Levels, None, true)
            .await?;
        Ok((r.microphone, r.speaker))
    }
    fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let pending = std::mem::take(&mut *self.pending.lock().unwrap());
        for (_, tx) in pending {
            let _ = tx.send(Err(VoiceRejection::InvalidLease));
        }
        self.listener.on_request(VoiceMediaRequest {
            request_id: 0,
            operation: VoiceMediaOperation::Close,
            sdp: None,
            muted: true,
        });
    }
}

#[derive(uniffi::Object)]
pub struct VoiceCall {
    media: Arc<PlatformMedia>,
    cancel: CancellationToken,
    muted: watch::Sender<bool>,
}
impl Drop for VoiceCall {
    fn drop(&mut self) {
        self.media.close();
        self.cancel.cancel();
    }
}
#[uniffi::export]
impl VoiceCall {
    pub fn set_muted(&self, muted: bool) {
        if !self.cancel.is_cancelled() {
            self.muted.send_replace(muted);
        }
    }
    pub fn stop(&self) {
        self.media.close();
        self.cancel.cancel();
    }
    pub fn complete_media(
        &self,
        request_id: u64,
        failure: Option<VoiceMediaFailure>,
        sdp: Option<String>,
        microphone: u16,
        speaker: u16,
    ) {
        if self.media.closed.load(Ordering::Acquire) {
            return;
        }
        if let Some(tx) = self.media.pending.lock().unwrap().remove(&request_id) {
            let reply = match failure {
                Some(VoiceMediaFailure::PermissionDenied) => {
                    Err(VoiceRejection::MicrophonePermissionDenied)
                }
                Some(VoiceMediaFailure::Unavailable) => Err(VoiceRejection::DeviceUnavailable),
                None if sdp.as_ref().is_some_and(|s| s.len() > 65_536) => {
                    Err(VoiceRejection::DeviceUnavailable)
                }
                None => Ok(Reply {
                    sdp,
                    microphone,
                    speaker,
                }),
            };
            let _ = tx.send(reply);
        }
    }
}

/// Whoever hears a call: the listener of `start_voice`, or the one that is
/// also told who answers.
#[derive(Clone)]
enum Ears {
    Session(Arc<dyn VoiceSessionListener>),
    Call(Arc<dyn VoiceCallListener>),
}
impl Ears {
    fn state(&self, state: VoiceCallState) {
        match self {
            Self::Session(listener) => listener.on_voice_state(state),
            Self::Call(listener) => listener.on_voice_state(state),
        }
    }
    fn answered(&self, prepared: wire::TargetPrepared) {
        if let Self::Call(listener) = self {
            listener.on_voice_answered(prepared.into());
        }
    }
    fn closed(&self, reason: Option<VoiceRejection>, named: bool, targets: bool) {
        match self {
            Self::Session(listener) => listener.on_voice_closed(reason.map(VoiceEndReason::from)),
            Self::Call(listener) => listener
                .on_voice_closed(reason.map(|reason| VoiceCallEnd::of(reason, named, targets))),
        }
    }
}

async fn present(
    listener: Ears,
    mut events: mpsc::Receiver<wavex_proto::voice::VoiceEvent>,
    muted: watch::Receiver<bool>,
) {
    let mut view = VoiceView::new();
    listener.state(call_state(&view));
    let mut muted = Some(muted);
    loop {
        let changed = tokio::select! {
            event = events.recv() => match event {
                Some(event) => view.reduce(event, std::time::Instant::now()),
                None => return,
            },
            changed = async { muted.as_mut().unwrap().changed().await }, if muted.is_some() => {
                match changed {
                    Ok(()) => {
                        let value = *muted.as_mut().unwrap().borrow_and_update();
                        view.set_muted(value)
                    }
                    Err(_) => {
                        muted = None;
                        false
                    }
                }
            }
        };
        if changed {
            listener.state(call_state(&view));
        }
    }
}

/// One call from dialing to its end: `ears` hears how it stands, who
/// answers, and why it ended when it wasn't hung up.
async fn conduct(
    control: impl std::future::Future<Output = Result<Arc<dyn VoiceControlTransport>, VoiceRejection>>
    + Send,
    platform: Arc<PlatformMedia>,
    voice: Option<String>,
    target: Result<Option<wire::Target>, VoiceRejection>,
    targets: bool,
    cancel: CancellationToken,
    muted: watch::Receiver<bool>,
    ears: Ears,
) {
    let named = !matches!(target, Ok(None));
    let (events, receiver) = mpsc::channel(32);
    let forward = tokio::spawn(present(ears.clone(), receiver, muted.clone()));
    let operation = async {
        let target = target?;
        let control = control.await?;
        let config = wavex_proto::ChatConfig {
            harness: wavex_proto::HarnessId::Codex,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            sandbox: wavex_proto::SandboxLevel::WorkspaceWrite,
            access: Default::default(),
            plan: false,
        };
        let (answered, who) = oneshot::channel();
        let told = ears.clone();
        tokio::spawn(async move {
            if let Ok(prepared) = who.await {
                told.answered(prepared);
            }
        });
        let placed = wavex_voice_session::Call {
            config,
            voice,
            target,
            targets,
            answered: Some(answered),
        };
        wavex_voice_session::run_call(
            control,
            platform.clone(),
            placed,
            cancel.clone(),
            events,
            muted,
        )
        .await
    };
    let result = tokio::select! {biased;_=cancel.cancelled()=>Ok(()),r=operation=>r};
    platform.close();
    let _ = forward.await;
    ears.closed(result.err(), named, targets);
}

impl CoreClient {
    /// Whether `host_device_id` takes a call for one agent or one chat. A
    /// device there is no row for is asked as it is, and says itself what it
    /// doesn't know.
    fn voice_takes_targets(&self, host_device_id: &str) -> bool {
        self.client
            .workspace()
            .devices
            .iter()
            .find(|device| device.id == host_device_id)
            .is_none_or(|device| {
                device
                    .capabilities
                    .iter()
                    .any(|c| c == wire::TARGET_CAPABILITY)
            })
    }

    fn place_voice(
        &self,
        host_device_id: String,
        voice: Option<String>,
        target: Result<Option<wire::Target>, VoiceRejection>,
        targets: bool,
        media: Arc<dyn VoiceMediaListener>,
        ears: Ears,
    ) -> Arc<VoiceCall> {
        let platform = Arc::new(PlatformMedia {
            listener: media,
            pending: Default::default(),
            next: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        });
        let cancel = self.client.voice_cancellation();
        let (muted, rx) = watch::channel(false);
        let handle = Arc::new(VoiceCall {
            media: platform.clone(),
            cancel: cancel.clone(),
            muted,
        });
        let client = self.client.clone();
        let control = async move {
            let control = client
                .voice_transport(&host_device_id)
                .await
                .map_err(|_| VoiceRejection::RemoteHost)?;
            Ok(control as Arc<dyn VoiceControlTransport>)
        };
        zc::runtime::handle().spawn(conduct(
            control, platform, voice, target, targets, cancel, rx, ears,
        ));
        handle
    }
}

#[uniffi::export]
impl CoreClient {
    /// A call that names nobody, asked the way every host understands.
    /// `start_voice_call` is the same call and also says who answers.
    pub fn start_voice(
        &self,
        host_device_id: String,
        voice: Option<String>,
        media: Arc<dyn VoiceMediaListener>,
        listener: Arc<dyn VoiceSessionListener>,
    ) -> Arc<VoiceCall> {
        self.place_voice(
            host_device_id,
            voice,
            Ok(None),
            false,
            media,
            Ears::Session(listener),
        )
    }

    /// A call for `target`, or for whoever the host chooses when there is
    /// none: its chief when it has one, else its voice session. A host that
    /// takes no targets (`voice_target_capability`) is asked the old way
    /// when the call names nobody, and isn't asked at all when it names
    /// somebody: that call ends with `VoiceCallEnd::UpdateHost`.
    pub fn start_voice_call(
        &self,
        host_device_id: String,
        target: Option<VoiceCallTarget>,
        voice: Option<String>,
        media: Arc<dyn VoiceMediaListener>,
        listener: Arc<dyn VoiceCallListener>,
    ) -> Arc<VoiceCall> {
        let targets = self.voice_takes_targets(&host_device_id);
        let target = target.map(wire::Target::try_from).transpose();
        self.place_voice(
            host_device_id,
            voice,
            target,
            targets,
            media,
            Ears::Call(listener),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavex_proto::voice::{VoiceEvent, VoiceSnapshot};
    struct Listener(Mutex<Vec<u64>>);
    impl VoiceMediaListener for Listener {
        fn on_request(&self, r: VoiceMediaRequest) {
            self.0.lock().unwrap().push(r.request_id);
        }
    }
    fn media(listener: Arc<Listener>) -> Arc<PlatformMedia> {
        Arc::new(PlatformMedia {
            listener,
            pending: Default::default(),
            next: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        })
    }
    #[tokio::test]
    async fn close_releases_pending_callbacks_and_rejects_late_replies() {
        let listener = Arc::new(Listener(Mutex::new(vec![])));
        let media = media(listener.clone());
        let clone = media.clone();
        let task = tokio::spawn(async move { clone.offer().await });
        tokio::task::yield_now().await;
        media.close();
        assert!(task.await.unwrap().is_err());
        assert!(media.pending.lock().unwrap().is_empty());
        let (muted, _) = watch::channel(false);
        let call = VoiceCall {
            media: media.clone(),
            cancel: CancellationToken::new(),
            muted,
        };
        call.complete_media(1, None, Some("late SDP".into()), 0, 0);
        assert!(media.offer().await.is_err());
        assert_eq!(
            listener
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|id| **id == 0)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn denied_microphone_is_reported_as_such() {
        let listener = Arc::new(Listener(Mutex::new(vec![])));
        let media = media(listener.clone());
        let (muted, _) = watch::channel(false);
        let call = VoiceCall {
            media: media.clone(),
            cancel: CancellationToken::new(),
            muted,
        };
        let clone = media.clone();
        let task = tokio::spawn(async move { clone.prepare().await });
        while listener.0.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        call.complete_media(1, Some(VoiceMediaFailure::PermissionDenied), None, 0, 0);
        let reason = task.await.unwrap().unwrap_err();
        assert_eq!(
            VoiceEndReason::from(reason),
            VoiceEndReason::MicrophoneDenied
        );
    }

    struct States(Mutex<Vec<VoiceCallState>>);
    impl VoiceSessionListener for States {
        fn on_voice_state(&self, state: VoiceCallState) {
            self.0.lock().unwrap().push(state);
        }
        fn on_voice_closed(&self, _: Option<VoiceEndReason>) {}
    }

    #[derive(Default)]
    struct Heard {
        states: Mutex<Vec<VoiceCallState>>,
        answers: Mutex<Vec<VoiceAnswer>>,
        ends: Mutex<Vec<Option<VoiceCallEnd>>>,
    }
    impl VoiceCallListener for Heard {
        fn on_voice_state(&self, state: VoiceCallState) {
            self.states.lock().unwrap().push(state);
        }
        fn on_voice_answered(&self, answer: VoiceAnswer) {
            self.answers.lock().unwrap().push(answer);
        }
        fn on_voice_closed(&self, reason: Option<VoiceCallEnd>) {
            self.ends.lock().unwrap().push(reason);
        }
    }

    #[test]
    fn a_target_is_an_agent_or_a_chat_and_never_a_line_of_text() {
        let agent = VoiceCallTarget::Agent {
            agent_id: "juno".into(),
        };
        assert_eq!(
            wire::Target::try_from(agent),
            Ok(wire::Target::AgentId("juno".into()))
        );
        let chat = VoiceCallTarget::Chat {
            chat_id: "chat-juno".into(),
        };
        assert_eq!(
            wire::Target::try_from(chat),
            Ok(wire::Target::ChatId("chat-juno".into()))
        );
        for bad in [
            String::new(),
            "a\nb".into(),
            "a".repeat(wire::MAX_TARGET_ID_BYTES + 1),
        ] {
            assert_eq!(
                wire::Target::try_from(VoiceCallTarget::Agent {
                    agent_id: bad.clone()
                }),
                Err(VoiceRejection::Disabled),
                "{bad:?}"
            );
            assert!(wire::Target::try_from(VoiceCallTarget::Chat { chat_id: bad }).is_err());
        }
    }

    #[test]
    fn every_reason_a_call_ends_for_has_a_word_and_the_old_ones_keep_theirs() {
        use VoiceRejection::*;
        let all = [
            Disabled,
            Unsupported,
            RemoteHost,
            WrongHarness,
            ChatgptRequired,
            IncludedUsageUnavailable,
            CreditExclusionUnverified,
            AudioFormatUnverified,
            DuplexUnverified,
            Busy,
            InvalidLease,
            StaleGeneration,
            Overflow,
            DeviceUnavailable,
            MicrophonePermissionDenied,
            MicrophoneMetadataMissing,
            Protocol,
            NativeRuntimeUnavailable,
        ];
        // A call that names nobody ends as it always did, but for the audio
        // helper, which has a word of its own now.
        for reason in all {
            let old = VoiceEndReason::from(reason);
            for targets in [false, true] {
                let new = VoiceCallEnd::of(reason, false, targets);
                assert_ne!(new, VoiceCallEnd::Other, "{reason:?}");
                let same = match old {
                    VoiceEndReason::MicrophoneDenied => VoiceCallEnd::MicrophoneDenied,
                    VoiceEndReason::AudioUnavailable => VoiceCallEnd::AudioUnavailable,
                    VoiceEndReason::SignInRequired => VoiceCallEnd::SignInRequired,
                    VoiceEndReason::UsageUnavailable => VoiceCallEnd::UsageUnavailable,
                    VoiceEndReason::Busy => VoiceCallEnd::Busy,
                    VoiceEndReason::HostUnavailable => VoiceCallEnd::HostUnavailable,
                    VoiceEndReason::HostIncompatible if reason == NativeRuntimeUnavailable => {
                        VoiceCallEnd::RuntimeMissing
                    }
                    VoiceEndReason::HostIncompatible => VoiceCallEnd::HostIncompatible,
                    VoiceEndReason::ConnectionLost => VoiceCallEnd::ConnectionLost,
                };
                assert_eq!(new, same, "{reason:?}");
            }
        }
        // Naming somebody: a host that takes no targets is never asked, and
        // one that does says when it can't hand the call to them.
        assert_eq!(
            VoiceCallEnd::of(Unsupported, true, false),
            VoiceCallEnd::UpdateHost
        );
        assert_eq!(
            VoiceCallEnd::of(Unsupported, true, true),
            VoiceCallEnd::HostIncompatible
        );
        for targets in [false, true] {
            assert_eq!(
                VoiceCallEnd::of(Disabled, true, targets),
                VoiceCallEnd::CalleeUnavailable
            );
            assert_eq!(
                VoiceCallEnd::of(WrongHarness, true, targets),
                VoiceCallEnd::CalleeUnavailable
            );
            assert_eq!(VoiceCallEnd::of(Busy, true, targets), VoiceCallEnd::Busy);
            assert_eq!(
                VoiceCallEnd::of(RemoteHost, true, targets),
                VoiceCallEnd::HostUnavailable
            );
        }
        assert_eq!(voice_target_capability(), "voice-target-v1");
        assert_eq!(voice_update_host_hint(), "Update Wavex there");
    }

    #[test]
    fn who_answers_crosses_as_the_host_said_it() {
        let prepared: wire::TargetPrepared = serde_json::from_value(serde_json::json!({
            "lease": { "hostDeviceId": "host", "voice": { "sessionId": "s", "generation": 1, "token": "t" } },
            "chatId": "voice-orchestrator-agent-1", "voices": [], "heartbeatSeconds": 5, "leaseSeconds": 15,
            "agentId": "juno", "later": true,
        }))
        .unwrap();
        let heard = Arc::new(Heard::default());
        Ears::Call(heard.clone()).answered(prepared.clone());
        assert_eq!(
            *heard.answers.lock().unwrap(),
            [VoiceAnswer {
                chat_id: "voice-orchestrator-agent-1".into(),
                agent_id: Some("juno".into()),
                direct: false
            }]
        );
        // The listener older apps hand over is told nothing of it, and ends
        // with the reasons it knows.
        let states = Arc::new(States(Mutex::new(vec![])));
        let old = Ears::Session(states.clone());
        old.answered(prepared);
        old.closed(Some(VoiceRejection::Unsupported), true, false);
        assert!(states.0.lock().unwrap().is_empty());
    }

    fn demo() -> CoreClient {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wavex-voice-demo-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut config = zc::ClientConfig::new("https://edge.invalid", &dir);
        config.device_id = "voice-test".into();
        let client = zc::Client::new(
            config,
            zc::Credentials::Demo(Default::default()),
            Arc::new(zc::events::NullListener),
        )
        .unwrap();
        CoreClient {
            client,
            teams: Default::default(),
        }
    }

    fn ended(heard: &Heard) -> Option<VoiceCallEnd> {
        for _ in 0..500 {
            if let Some(end) = heard.ends.lock().unwrap().first() {
                return *end;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the call never ended");
    }

    #[test]
    fn a_call_ends_before_any_host_is_asked_when_it_cant_be_placed() {
        let core = demo();
        for device in core.devices() {
            assert_eq!(
                core.voice_takes_targets(&device.id),
                device.capabilities.contains(&voice_target_capability()),
                "{}",
                device.name
            );
        }
        assert!(core.voice_takes_targets("no-such-device"), "asked as it is");

        // The demo has no account to reach a host with: the call ends as one
        // to a device that is away, whoever it names, and nobody answers.
        let media = Arc::new(Listener(Mutex::new(vec![])));
        for target in [
            None,
            Some(VoiceCallTarget::Agent {
                agent_id: "juno".into(),
            }),
        ] {
            let heard = Arc::new(Heard::default());
            let call =
                core.start_voice_call("dev-mac".into(), target, None, media.clone(), heard.clone());
            assert_eq!(ended(&heard), Some(VoiceCallEnd::HostUnavailable));
            assert!(heard.answers.lock().unwrap().is_empty());
            assert_eq!(
                heard.states.lock().unwrap()[0].phase,
                VoiceCallPhase::Connecting
            );
            assert_eq!(heard.ends.lock().unwrap().len(), 1);
            call.stop();
        }
        // A name no host would look up is nobody to call.
        let heard = Arc::new(Heard::default());
        let nobody = Some(VoiceCallTarget::Agent {
            agent_id: String::new(),
        });
        let _call =
            core.start_voice_call("dev-mac".into(), nobody, None, media.clone(), heard.clone());
        assert_eq!(ended(&heard), Some(VoiceCallEnd::CalleeUnavailable));
        assert!(
            media.0.lock().unwrap().iter().all(|id| *id == 0),
            "the microphone was never asked for"
        );

        // The call older apps place ends with the reason it always did.
        struct Old(Mutex<Vec<Option<VoiceEndReason>>>);
        impl VoiceSessionListener for Old {
            fn on_voice_state(&self, _: VoiceCallState) {}
            fn on_voice_closed(&self, reason: Option<VoiceEndReason>) {
                self.0.lock().unwrap().push(reason);
            }
        }
        let old = Arc::new(Old(Mutex::new(vec![])));
        let _call = core.start_voice("dev-mac".into(), None, media, old.clone());
        for _ in 0..500 {
            if !old.0.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            *old.0.lock().unwrap(),
            [Some(VoiceEndReason::HostUnavailable)]
        );
    }

    #[tokio::test]
    async fn presenter_names_the_orchestrator_and_applies_local_mute_first() {
        let states = Arc::new(States(Mutex::new(vec![])));
        let (events, receiver) = mpsc::channel(8);
        let (mute, muted) = watch::channel(false);
        let task = tokio::spawn(present(Ears::Session(states.clone()), receiver, muted));
        events
            .send(VoiceEvent::Snapshot {
                snapshot: VoiceSnapshot {
                    session_id: "s".into(),
                    chat_id: "voice-orchestrator-full".into(),
                    generation: 1,
                    phase: VoicePhase::Active,
                    muted: false,
                    playing: false,
                    work: VoiceWork::AwaitingInput,
                    reason: None,
                    voice: None,
                    voices: vec!["maple".into()],
                },
            })
            .await
            .unwrap();
        while states.0.lock().unwrap().len() < 2 {
            tokio::task::yield_now().await;
        }
        mute.send_replace(true);
        while states.0.lock().unwrap().len() < 3 {
            tokio::task::yield_now().await;
        }
        drop(events);
        task.await.unwrap();
        let states = states.0.lock().unwrap();
        assert_eq!(states[0].phase, VoiceCallPhase::Connecting);
        assert_eq!(states[0].orb, VoiceOrb::Connecting);
        assert_eq!(
            states[1].chat_id.as_deref(),
            Some("voice-orchestrator-full")
        );
        assert_eq!(states[1].work, VoiceCallWork::AwaitingInput);
        assert_eq!(states[1].orb, VoiceOrb::AwaitingInput);
        assert_eq!(states[1].voices, vec!["maple".to_owned()]);
        assert!(states[2].muted);
    }
}
