use super::*;
use crate::agent_accounts::limits::{CHANGED, Pending};
use wavex_proto::{LimitState, NextAccount, OnLimit};

pub(super) fn supported(harness: HarnessId) -> bool {
    matches!(harness, HarnessId::ClaudeCode | HarnessId::Codex)
}

fn latest(entries: &[SessionMessageEntry]) -> Option<(&str, &str)> {
    let entry = entries.iter().rev().find(|e| e.role == MessageRole::User)?;
    let text = entry.parts.iter().find_map(|part| match part {
        MessagePart::Text { text, .. } => Some(text.as_str()),
        _ => None,
    })?;
    Some((&entry.id, text))
}

impl SessionsEngine {
    pub(crate) fn install_limits(&self, accounts: crate::AgentAccounts) {
        if self.inner.limits.set(accounts.weak_accounts()).is_err() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let weak = Arc::downgrade(&self.inner);
        runtime.spawn(async move {
            loop {
                // Check wall time again after sleep or a suspended laptop.
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                let Some(inner) = weak.upgrade() else { return };
                if inner.shutting_down.load(std::sync::atomic::Ordering::Acquire) {
                    return;
                }
                let sessions = SessionsEngine { inner };
                let Some(accounts) = sessions.inner.limits.get().and_then(|w| w.upgrade()) else { return };
                for pending in accounts.wake_due(now_ms()) {
                    let chat = &pending.view.chat_id;
                    sessions.wait_for_recovery(chat).await;
                    if sessions.has_run(chat) || !sessions.inner.doc_host().is_some_and(|h| h.hosts(chat)) {
                        continue;
                    }
                    if sessions.continue_limit(&pending, None).await.is_err() {
                        let _ = accounts.transition(&pending, LimitState::Asking, pending.view.next.clone());
                    }
                }
            }
        });
    }

    pub(crate) fn pending_limit(&self, chat: &str) -> bool {
        self.inner.limits.get().and_then(|w| w.upgrade())
            .and_then(|accounts| accounts.limit(chat))
            .is_some_and(|p| p.view.state != LimitState::Switched)
    }

    pub(crate) fn forget_moved_limit(&self, chat: &str) -> Result<(), String> {
        if let Some(accounts) = self.inner.limits.get().and_then(|w| w.upgrade()) {
            accounts.forget_limit(chat)?;
        }
        Ok(())
    }

    pub(crate) fn clear_limit(&self, chat: &str) {
        if let Some(accounts) = self.inner.limits.get().and_then(|w| w.upgrade()) {
            accounts.cancel_limit(chat);
        }
    }

    pub(super) async fn choose_account(&self, chat: &str, harness: HarnessId, request: &RunRequest) {
        let Some(accounts) = self.inner.limits.get().and_then(|w| w.upgrade()) else { return };
        if !supported(harness) || wavex_harness::approval::held(request)
            || accounts.pin_reader()(harness, chat).is_some()
            || accounts.policy(harness).is_none()
        {
            return;
        }
        if let Some(next) = accounts.candidate(harness, request.model.as_deref(), &[], None).await
            && accounts.pin_reader()(harness, chat).is_none()
        {
            accounts.save_pin(harness, chat, Some(&next.account_id));
        }
    }

    pub(super) async fn prepare_limit(
        &self, accounts: &crate::AgentAccounts, chat: &str, harness: HarnessId, account: Option<String>,
        model: Option<String>, hit: wavex_harness::PlanLimit,
    ) -> Option<Pending> {
        let entries = self.doc_handle(chat).ok()?.doc().read_entries().ok()?;
        let (id, _) = latest(&entries)?;
        let unsent = !answered_in(&entries, id);
        let model = self.last_request(chat).and_then(|r| r.model).or(model);
        accounts.record_limit(chat, harness, account, model, id.into(), unsent, hit.resets_at).await.ok()
    }

    pub(super) async fn finish_limit(&self, pending: Pending, stops: u64) {
        let Some(accounts) = self.inner.limits.get().and_then(|w| w.upgrade()) else { return };
        let chat = &pending.view.chat_id;
        let Ok(_guard) = self.inner.workspace().map(|ws|
            ws.moves().background(chat).try_read_owned()).transpose() else { return };
        if self.inner.doc_host().is_some_and(|h| !h.hosts(chat))
            || self.has_run(chat) || self.inner.user_stop_count(chat) != stops
            || self.inner.shutting_down.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        if accounts.publish_limit(&pending).is_err() {
            tracing::warn!("Could not save chat limit");
            return;
        }
        let policy = accounts.policy(pending.view.harness).map(|p| p.on_limit).unwrap_or_default();
        match policy {
            OnLimit::Switch if pending.view.next.is_some() => {
                let _ = self.continue_limit(&pending, pending.view.next.clone()).await;
            }
            OnLimit::Wait if pending.view.resets_at.is_some() => {
                let _ = accounts.transition(&pending, LimitState::Waiting, pending.view.next.clone());
            }
            _ => {}
        }
    }

    pub(crate) async fn resolve_limit(&self, chat: &str, action: &str, id: Option<&str>) -> Result<(), String> {
        let accounts = self.inner.limits.get().and_then(|w| w.upgrade()).ok_or("Limits are unavailable on this device.")?;
        let pending = accounts.limit(chat).ok_or(CHANGED)?;
        let view = &pending.view;
        if action == "cancel" {
            accounts.cancel_limit(chat);
            return Ok(());
        }
        if view.state == LimitState::Switched {
            return Err(CHANGED.into());
        }
        match action {
            "wait" => accounts.transition(&pending, LimitState::Waiting, view.next.clone()),
            "switch" => {
                if id == Some(view.account_id.as_str()) && view.resets_at.is_some_and(|at| at > now_ms()) {
                    return Err("That account just reached its limit.".into());
                }
                let next = accounts.candidate(view.harness, pending.model.as_deref(), &pending.tried, id).await
                    .ok_or("No other available account offers this model.")?;
                self.continue_limit(&pending, Some(next)).await
            }
            _ => Err("Unknown limit action.".into()),
        }
    }

    async fn continue_limit(&self, pending: &Pending, next: Option<NextAccount>) -> Result<(), String> {
        let view = &pending.view;
        let chat = &view.chat_id;
        let accounts = self.inner.limits.get().and_then(|w| w.upgrade()).ok_or(CHANGED)?;
        let host = self.inner.doc_host().ok_or(CHANGED)?;
        let _guard = self.inner.workspace().map(|ws|
            ws.moves().background(chat).try_read_owned()).transpose().map_err(|_| CHANGED)?;
        if !host.hosts(chat) || host.preparing(chat) || self.has_run(chat)
            || self.inner.shutting_down.load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(CHANGED.into());
        }
        let handle = self.doc_handle(chat).map_err(|e| e.to_string())?;
        if handle.human_pending() { return Err(CHANGED.into()) }
        let entries = handle.doc().read_entries().map_err(|e| e.to_string())?;
        let (message, text) = latest(&entries).filter(|(id, _)| *id == pending.message).ok_or(CHANGED)?;
        let (mut request, _) = self.revival_request(chat, text).ok_or(CHANGED)?;
        if wavex_harness::approval::held(&request) {
            return Err(CHANGED.into());
        }
        // Persist the claim before issuing anything. The token serializes a wake,
        // a person pressing Switch, and the automatic policy for this message.
        let stops_seen = self.inner.user_stop_count(chat);
        accounts.transition(pending, LimitState::Switched, next.clone())?;
        let switching = next.as_ref().filter(|row| row.account_id != view.account_id);
        if let Some(row) = &next {
            accounts.save_pin(view.harness, chat, Some(&row.account_id));
            request.model = Some(row.model.clone());
        } else {
            request.model = pending.model.clone().or(request.model);
            accounts.cancel_limit(chat);
        }
        if let Some(row) = switching {
            let id = format!("limit:{}", pending.token);
            handle.doc().push_message(&SessionMessageEntry {
                id: id.clone(), role: MessageRole::System,
                parts: vec![MessagePart::Switch {
                    id, from: view.account_label.clone(), to: row.label.clone(),
                    from_harness: None, to_harness: None,
                }],
                device_id: self.inner.device_id.clone(), created_at: now_ms(),
                status: Some(MessageStatus::Complete), continuation_of: None, duration_ms: None,
            }).map_err(|e| e.to_string())?;
        }
        // Codex stores the thread in CODEX_HOME. Claude pins only change the
        // token and can keep the original session.
        request.resume = None;
        if !view.unsent {
            request.attachments.clear();
        }
        lock(&self.inner.revivals).insert(chat.clone(), Revival {
            fresh: (switching.is_some() && view.harness == HarnessId::Codex)
                || (self.inner.resume_for(chat, &request.cwd, view.harness).is_none()
                    && Inner::own_provider_session(handle.doc(), view.harness, &request.cwd).is_none()),
            stops_seen, message_id: message.to_owned(),
            continuation: (!view.unsent).then(|| format!(
                "Continue the interrupted turn. Check what already ran before repeating any action. The original request follows.\n\n{text}"
            )),
        });
        let result = self.dispatch_with(chat, view.harness, request, Some(message.into()), false, 0, Some(stops_seen)).await;
        if result.is_err() {
            self.inner.drop_revival(chat, message);
        }
        result.map(|_| ()).map_err(|e| e.to_string())
    }
}
