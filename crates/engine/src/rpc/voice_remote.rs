use super::*;
use wavex_proto::voice::{VoiceRejection, remote as wire};

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::VOICE_CAPABILITIES_V2
            | methods::PREPARE_VOICE_V2
            | methods::OWN_VOICE_V2
            | methods::NEGOTIATE_VOICE_V2
            | methods::CONFIRM_VOICE_MEDIA_V2
            | methods::REPORT_VOICE_MEDIA_V2
            | methods::STOP_VOICE_V2
            | methods::CANCEL_VOICE_ATTEMPT_V2
            | methods::PREPARE_VOICE_TARGET_V1
    )
}
fn failure(reason: VoiceRejection) -> RpcError {
    RpcError::Failed(format!("voice unavailable: {reason:?}"))
}

impl EngineRpc {
    pub(super) async fn voice_remote(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<RpcReply, RpcError> {
        let envelope: wire::Envelope<serde_json::Value> = parse_params(params)?;
        if envelope.target_device_id != self.engine_info.device_id {
            return Err(failure(VoiceRejection::RemoteHost));
        }
        let p = envelope.payload;
        match method {
            methods::VOICE_CAPABILITIES_V2 => RpcReply::value(&wire::Capabilities {
                protocol: wire::CAPABILITY.into(),
                client_webrtc: true,
                voices: vec![],
            }),
            methods::PREPARE_VOICE_V2 | methods::PREPARE_VOICE_TARGET_V1 => {
                // The old message is the new one naming nobody, and each
                // caller is answered in the shape it parses.
                let legacy = method == methods::PREPARE_VOICE_V2;
                let request: wire::PrepareTarget = if legacy {
                    parse_params::<wire::Prepare>(p)?.into()
                } else {
                    parse_params(p)?
                };
                if request.config.harness != HarnessId::Codex {
                    return Err(failure(VoiceRejection::WrongHarness));
                }
                if request.voice.as_ref().is_some_and(|v| v.len() > 128) {
                    return Err(failure(VoiceRejection::Protocol));
                }
                let (mut rx, start) = self.voice.begin_attempt(&request).map_err(failure)?;
                if let Some(cancel) = start {
                    let engine = self.clone();
                    tokio::spawn(async move {
                        let key = request.attempt_key.clone();
                        let mut chat = None;
                        let result = tokio::select! {biased;
                            _=cancel.cancelled()=>Err(VoiceRejection::InvalidLease),
                            r=tokio::time::timeout(Duration::from_secs(60),engine.prepare_remote_voice(request,&mut chat,cancel.clone()))=>r.unwrap_or(Err(VoiceRejection::Protocol)),
                        };
                        if let Some(chat) = chat.filter(|chat| {
                            result.is_err() && engine.workspace.chat(chat).ok().flatten().is_some()
                        }) {
                            engine.voice.retire_chat(&chat);
                            if !engine.sessions.turn_in_flight(&chat) {
                                let _ = engine.sessions.interrupt(&chat).await;
                            }
                            if engine
                                .doc_host
                                .open(&chat)
                                .ok()
                                .is_some_and(|d| d.watch_messages().borrow().entries.is_empty())
                            {
                                let _ = engine.workspace.delete_chat(&chat);
                            }
                        }
                        engine.voice.complete_attempt(&key, result);
                    });
                }
                loop {
                    if let Some(result) = rx.borrow().clone() {
                        let prepared = result.map_err(failure)?;
                        self.voice
                            .validate_remote(&prepared.lease)
                            .map_err(failure)?;
                        return if legacy {
                            RpcReply::value(&prepared.legacy())
                        } else {
                            RpcReply::value(&prepared)
                        };
                    }
                    rx.changed()
                        .await
                        .map_err(|_| failure(VoiceRejection::Protocol))?;
                }
            }
            methods::OWN_VOICE_V2 => {
                let lease: wire::Lease = parse_params(p)?;
                let owner = self.voice.own_remote(lease).map_err(failure)?;
                Ok(RpcReply::Stream(
                    futures::stream::unfold(owner, |mut owner| async move {
                        owner
                            .next()
                            .await
                            .map(|e| (serde_json::to_value(e).unwrap(), owner))
                    })
                    .boxed(),
                ))
            }
            methods::NEGOTIATE_VOICE_V2 => RpcReply::value(
                &self
                    .voice
                    .negotiate_remote(parse_params(p)?)
                    .await
                    .map_err(failure)?,
            ),
            methods::CONFIRM_VOICE_MEDIA_V2 => RpcReply::value(
                &self
                    .voice
                    .confirm_remote(&parse_params(p)?)
                    .map_err(failure)?,
            ),
            methods::REPORT_VOICE_MEDIA_V2 => RpcReply::value(
                &self
                    .voice
                    .report_remote(&parse_params(p)?)
                    .map_err(failure)?,
            ),
            methods::STOP_VOICE_V2 => {
                self.voice.stop_remote(&parse_params(p)?).map_err(failure)?;
                RpcReply::value(&serde_json::json!({"ok":true}))
            }
            methods::CANCEL_VOICE_ATTEMPT_V2 => {
                let p: wire::Cancel = parse_params(p)?;
                self.voice.cancel_attempt(&p.attempt_key).map_err(failure)?;
                RpcReply::value(&serde_json::json!({"ok":true}))
            }
            _ => Err(RpcError::UnknownMethod(method.into())),
        }
    }
    /// A call for another of the person's devices. One that takes no
    /// targets is asked the old way when the call names nobody, and isn't
    /// asked at all when it names somebody: it would answer as someone else.
    pub(super) async fn forward_voice_target(
        &self,
        target: &str,
        params: serde_json::Value,
    ) -> Result<RpcReply, RpcError> {
        // A device this one has no row for is asked as it is, and says
        // itself what it doesn't know.
        let takes_targets = self
            .workspace
            .read_devices()
            .ok()
            .and_then(|devices| devices.into_iter().find(|device| device.id == target))
            .is_none_or(|device| device.supports(wire::TARGET_CAPABILITY));
        if takes_targets {
            return self.forward(target, methods::PREPARE_VOICE_TARGET_V1, params).await;
        }
        let envelope: wire::Envelope<wire::PrepareTarget> = parse_params(params)?;
        let Ok(wire::Asked::Legacy(old)) = envelope.payload.asked(false) else {
            return Err(RpcError::Failed(format!(
                "voice unavailable: {:?}: {}",
                VoiceRejection::Unsupported,
                wire::UPDATE_HOST
            )));
        };
        let old = wire::Envelope { target_device_id: target.to_owned(), payload: old };
        let params = serde_json::to_value(&old).map_err(|_| failure(VoiceRejection::Protocol))?;
        match self.forward(target, methods::PREPARE_VOICE_V2, params).await? {
            RpcReply::Value(reply) => {
                let prepared: wire::Prepared =
                    serde_json::from_value(reply).map_err(|_| failure(VoiceRejection::Protocol))?;
                RpcReply::value(&wire::TargetPrepared::from(prepared))
            }
            other => Ok(other),
        }
    }
    async fn prepare_remote_voice(
        &self,
        p: wire::PrepareTarget,
        resolved: &mut Option<String>,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<wire::TargetPrepared, VoiceRejection> {
        let _preparation = self.voice.preparation().await;
        let epoch = self.voice.identity_epoch();
        if self.voice.busy() {
            return Err(VoiceRejection::Busy);
        }
        if cancel.is_cancelled() {
            return Err(VoiceRejection::InvalidLease);
        }
        let mut answer = self.voice_answering(p.config, p.target.as_ref()).await?;
        let chat = answer.chat.clone();
        // Only a call's own chat is taken down when the call never starts.
        if !answer.direct {
            *resolved = Some(chat.clone());
        }
        let (bridge, events, active) = self.prepare_voice_bridge(&chat).await?;
        let eligibility = bridge.probe_external().await?;
        if p.voice
            .as_ref()
            .is_some_and(|v| !eligibility.voices.contains(v))
        {
            return Err(VoiceRejection::Unsupported);
        }
        // The agent's own voice where this host has it, else the caller's.
        answer.voice = answer
            .voice
            .take()
            .filter(|voice| eligibility.voices.contains(voice))
            .or(p.voice);
        if cancel.is_cancelled() {
            return Err(VoiceRejection::InvalidLease);
        }
        let expected = self
            .workspace
            .chat(&chat)
            .map_err(|_| VoiceRejection::Protocol)?
            .ok_or(VoiceRejection::InvalidLease)?;
        let doc = self
            .doc_host
            .open(&chat)
            .map_err(|_| VoiceRejection::Protocol)?;
        self.voice
            .connect_remote(
                self.engine_info.device_id.clone(),
                answer,
                eligibility.voices,
                bridge,
                events,
                active,
                doc,
                self.sessions.clone(),
                self.workspace.clone(),
                expected,
                epoch,
                cancel,
            )
            .await
    }
}
