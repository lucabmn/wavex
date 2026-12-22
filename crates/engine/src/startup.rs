//! Work that can overlap the first workspace RPCs. The watch channel is
//! closed when the boot scan exits, including on an IO error or unwind.
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

use crate::{DocHost, SessionsEngine};

type Pending = Option<HashSet<String>>;
type Priority = Arc<Mutex<Option<String>>>;

pub(crate) struct Recovery {
    pending: watch::Receiver<Pending>,
    priority: Priority,
}

pub(crate) struct Scan {
    pending: watch::Sender<Pending>,
    priority: Priority,
}

impl Recovery {
    pub fn new() -> (Self, Scan) {
        let (tx, rx) = watch::channel(None);
        let priority = Priority::default();
        (Self { pending: rx, priority: priority.clone() }, Scan { pending: tx, priority })
    }

    pub fn active(&self) -> bool {
        self.pending.has_changed().is_ok()
    }

    pub fn prioritize(&self, id: &str) {
        if self.active() {
            *self.priority.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_owned());
        }
    }

    pub async fn wait(&self, id: &str) {
        if !self.active() {
            return;
        }
        let mut rx = self.pending.clone();
        let _ = rx.wait_for(|pending| pending.as_ref().is_some_and(|ids| !ids.contains(id))).await;
    }
}

impl Scan {
    pub fn found(&self, ids: impl Iterator<Item = String>) {
        self.pending.send_replace(Some(ids.collect()));
    }

    pub fn take_priority(&self) -> Option<String> {
        self.priority.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn recovering<'a>(&'a self, id: &str) -> impl Drop + use<'a> {
        struct Turn<'a>(&'a watch::Sender<Pending>, String);
        impl Drop for Turn<'_> {
            fn drop(&mut self) {
                self.0.send_modify(|pending| {
                    if let Some(ids) = pending {
                        ids.remove(&self.1);
                    }
                });
            }
        }
        Turn(&self.pending, id.to_owned())
    }
}

pub(crate) fn install_shim(sessions: &SessionsEngine, data_dir: &Path) {
    tracing::debug!(target: "wavex_engine::startup", "installing CLI shim");
    if let Some(bin_dir) = crate::managed::ensure_cli_shim(data_dir) {
        wavex_harness::set_wavex_cli_bin_dir(bin_dir);
        sessions.set_cli_shim_ready(true);
    } else {
        sessions.set_cli_shim_ready(false);
    }
    tracing::debug!(target: "wavex_engine::startup", "CLI shim checked");
}

pub(crate) fn recover(sessions: &SessionsEngine, host: &DocHost, scan: Option<Scan>, box_project: bool) {
    tracing::debug!(target: "wavex_engine::startup", "checking stale sessions");
    match sessions.recover_boot(scan) {
        Ok(0) => {}
        Ok(recovered) => tracing::info!(recovered, "stale sessions recovered on boot"),
        Err(err) => tracing::error!(error = %err, "stale-session recovery failed"),
    }
    if !box_project {
        host.boot_recovery_finished();
    }
    tracing::debug!(target: "wavex_engine::startup", "stale sessions checked");
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt as _;

    #[tokio::test]
    async fn only_interrupted_chats_wait_after_the_scan() {
        let (recovery, scan) = Recovery::new();
        assert!(recovery.wait("fresh").now_or_never().is_none());
        scan.found(["a".to_owned(), "b".to_owned()].into_iter());
        assert!(recovery.wait("fresh").now_or_never().is_some());
        let a = scan.recovering("a");
        assert!(recovery.wait("a").now_or_never().is_none());
        drop(a);
        assert!(recovery.wait("a").now_or_never().is_some());
        assert!(recovery.wait("b").now_or_never().is_none());
        drop(scan);
        assert!(recovery.wait("b").now_or_never().is_some());
    }

    #[tokio::test]
    async fn a_failed_scan_releases_existing_waiters() {
        let (recovery, scan) = Recovery::new();
        let wait = recovery.wait("a");
        tokio::pin!(wait);
        assert!(futures::poll!(&mut wait).is_pending());
        drop(scan);
        assert!(futures::poll!(&mut wait).is_ready());
    }

    #[tokio::test]
    async fn deferred_core_can_open_the_transcript_before_settling_a_stopped_turn() {
        let dir = tempfile::tempdir().unwrap();
        let profile = crate::EngineProfile::development(dir.path(), "org", "user");
        let journals = profile.store_root().join("journals");
        let event = wavex_proto::AgentEvent::TextDelta { text: "partial".into() };
        let journal = crate::RunJournal::open(journals.clone()).unwrap();
        journal.append("chat", &event).unwrap();
        journal.note_user_stop("chat");
        drop(journal);

        let mut jobs = Vec::new();
        let lock = crate::InstanceLock::acquire(profile.device_root()).unwrap();
        let core = crate::EngineCore::build_core(
            profile,
            Arc::new(crate::default_registry()),
            crate::HarnessId::Mock,
            None,
            lock,
            Some(&mut jobs),
        ).unwrap();
        core.doc_host.open("chat").unwrap();
        assert!(core.sessions.any_active());
        assert!(core.sessions.wait_for_recovery("chat").now_or_never().is_none());
        assert_eq!(jobs.len(), 2);
        for job in jobs {
            tokio::task::spawn_blocking(job).await.unwrap();
        }
        assert!(core.sessions.wait_for_recovery("chat").now_or_never().is_some());
        assert!(!core.sessions.revival_pending("chat"));
        assert!(!core.sessions.any_active());
        assert!(crate::RunJournal::open(journals).unwrap().stale_sessions().unwrap().is_empty());
        core.shutdown().await;
    }

    #[tokio::test]
    async fn the_restored_transcript_takes_priority() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = SessionsEngine::new(
            "local".into(),
            Arc::new(crate::RunJournal::open(dir.path().to_owned()).unwrap()),
            Arc::new(crate::default_registry()),
        );
        let scan = sessions.defer_recovery();
        let _first = sessions.retain_viewer("first");
        let _last = sessions.retain_viewer("last");
        assert_eq!(scan.take_priority().as_deref(), Some("last"));
        assert!(scan.take_priority().is_none());
    }
}
