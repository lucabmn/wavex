//! Dispatch, tool arrivals and turn ends only change small in-memory slots.
//! Checkout I/O and snapshot persistence never run under the slots lock.
use super::{
    files::{self, Ledger, Plan, Start},
    *,
};
use std::sync::OnceLock;
use tokio::sync::{Notify, oneshot};
use wavex_proto::{AgentEvent, ToolCall};

struct Slot {
    chat: String,
    message: String,
    cwd: PathBuf,
    root: Option<PathBuf>,
    steers: Vec<String>,
    shared: bool,
    invalid: bool,
    end: Option<oneshot::Sender<()>>,
    finished: bool,
}

impl Slot {
    fn close(&mut self) {
        if let Some(tx) = self.end.take() {
            let _ = tx.send(());
        }
    }

    fn covers(&self, root: &Path) -> bool {
        self.root.as_deref() == Some(root) || self.cwd.starts_with(root)
    }
}

#[derive(Default)]
pub(super) struct Recording {
    slots: Mutex<HashMap<String, Slot>>,
    changed: Notify,
    ledger: OnceLock<Mutex<Ledger>>,
}

impl Store {
    fn ledger(&self) -> &Mutex<Ledger> {
        self.recording.ledger.get_or_init(|| {
            let mut ledger = Ledger::default();
            ledger.load(&self.dir.join("turns"));
            Mutex::new(ledger)
        })
    }

    pub fn start(self: &Arc<Self>, chat: &str, cwd: &str, message: &str, steer: bool) {
        self.start_with(chat, cwd, message, steer, Start::capture);
    }

    fn start_with(
        self: &Arc<Self>,
        chat: &str,
        cwd: &str,
        message: &str,
        steer: bool,
        capture_start: impl FnOnce(&Path, String) -> Result<Start> + Send + 'static,
    ) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let mut slots = lock(&self.recording.slots);
        if let Some(current) = slots.values_mut().find(|s| s.chat == chat && s.end.is_some()) {
            if current.message == message || current.steers.iter().any(|id| id == message) {
                return;
            }
            if steer {
                current.steers.push(message.to_owned());
                return;
            }
            current.close();
        }
        // A steer without its opening turn has no safe baseline.
        if steer || cwd.is_empty() {
            return;
        }
        let cwd = PathBuf::from(cwd);
        let token = id();
        let (end, done) = oneshot::channel();
        let mut shared = false;
        for other in slots.values_mut().filter(|s| s.chat != chat && !s.finished && s.cwd == cwd) {
            shared = true;
            other.shared = true;
        }
        let at = now();
        slots.insert(
            token.clone(),
            Slot {
                chat: chat.into(),
                message: message.into(),
                cwd: cwd.clone(),
                root: None,
                shared,
                steers: vec![],
                end: Some(end),
                invalid: false,
                finished: false,
            },
        );
        drop(slots);
        let store = self.clone();
        let message = message.to_owned();
        let chat = chat.to_owned();
        runtime.spawn(async move {
            let capture = store.clone();
            let key = token.clone();
            let result = tokio::task::spawn_blocking(move || {
                let mut start = files::bounded(|| capture_start(&cwd, message)).ok()?;
                start.at = at;
                let mut slots = lock(&capture.recording.slots);
                if !slots.contains_key(&key) { return None }
                let mut shared = false;
                for other in
                    slots.values_mut().filter(|s| s.chat != chat && !s.finished && s.covers(&start.root))
                {
                    other.shared = true;
                    shared = true;
                }
                let slot = slots.get_mut(&key)?;
                slot.shared |= shared;
                slot.root = Some(start.root.clone());
                (!slot.invalid).then_some(start)
            })
            .await;
            let _ = done.await;
            if let Ok(Some(start)) = result {
                let recorder = store.clone();
                let key = token.clone();
                let _ = tokio::task::spawn_blocking(move || recorder.finish_capture(&key, start)).await;
            }
            lock(&store.recording.slots).remove(&token);
            store.recording.changed.notify_waiters();
        });
    }

    fn finish_capture(&self, key: &str, start: Start) {
        let chat = {
            let slots = lock(&self.recording.slots);
            let Some(s) = slots.get(key).filter(|s| !s.invalid) else { return };
            s.chat.clone()
        };
        let Ok(mut turn) = files::bounded(|| start.finish(&chat)) else { return };
        {
            let mut slots = lock(&self.recording.slots);
            let Some(s) = slots.get_mut(key).filter(|s| !s.invalid) else { return };
            // Only checkout reads must precede the next write. Persistence
            // of this immutable result can finish later.
            s.finished = true;
            turn.shared = s.shared;
            turn.steers = std::mem::take(&mut s.steers);
        }
        let ledger = self.ledger();
        let path = self.dir.join("turns").join(format!("{key}.json"));
        if save(&path, &turn).is_ok()
            && let Ok(meta) = path.metadata()
        {
            let expired = {
                let mut ledger = lock(ledger);
                ledger.turns.push((path, meta.len() as usize, Arc::new(turn)));
                ledger.trim()
            };
            for path in expired {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub(crate) fn discard_recording(&self, chat: &str) {
        lock(&self.recording.slots).retain(|_, slot| slot.chat != chat);
        self.recording.changed.notify_waiters();
    }

    pub fn finish(&self, chat: &str) {
        for s in lock(&self.recording.slots).values_mut().filter(|s| s.chat == chat) {
            s.close();
        }
    }

    pub fn observe(&self, chat: &str, mut event: &AgentEvent) {
        while let AgentEvent::Subagent { event: child, .. } = event {
            event = child;
        }
        let AgentEvent::ToolCall { call, .. } = event else { return };
        if matches!(
            call,
            ToolCall::ReadFile { .. }
                | ToolCall::Search { .. }
                | ToolCall::Glob { .. }
                | ToolCall::WebSearch { .. }
                | ToolCall::WebFetch { .. }
        ) {
            return;
        }
        for slot in lock(&self.recording.slots).values_mut().filter(|s| s.chat == chat && !s.finished) {
            if slot.root.is_none() || slot.end.is_none() {
                slot.invalid = true;
            }
        }
    }

    pub(super) async fn plan(
        self: &Arc<Self>,
        chat: &str,
        ids: Vec<String>,
        stopped: bool,
        undo: Option<(i64, Vec<files::Change>)>,
    ) -> Result<Plan> {
        if stopped {
            self.finish(chat);
            loop {
                let changed = self.recording.changed.notified();
                if !lock(&self.recording.slots)
                    .values()
                    .any(|s| s.chat == chat && !s.invalid && s.end.is_none())
                {
                    break;
                }
                changed.await;
            }
        }
        let store = self.clone();
        let chat = chat.to_owned();
        tokio::task::spawn_blocking(move || {
            let ledger = lock(store.ledger()).clone();
            let active = |root: &Path| {
                lock(&store.recording.slots).values().any(|s| !s.finished && s.chat != chat && s.covers(root))
            };
            ledger.plan(&chat, &ids.iter().map(String::as_str).collect::<Vec<_>>(), active, undo)
        })
        .await
        .map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tool(call: ToolCall) -> AgentEvent {
        AgentEvent::ToolCall { id: "t".into(), call }
    }
    fn write() -> AgentEvent {
        tool(ToolCall::Unknown { name: "future".into(), input: None })
    }

    async fn ready(store: &Store, chat: &str) {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if lock(&store.recording.slots)
                    .values()
                    .any(|s| s.chat == chat && s.root.is_some() && s.end.is_some())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn move_discards_in_flight_recordings() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(tmp.path().into()));
        let (release, wait) = std::sync::mpsc::channel();
        let (entered, started) = oneshot::channel();
        store.start_with("moving", "folder", "first", false, move |_, _| {
            let _ = entered.send(());
            wait.recv_timeout(Duration::from_secs(8)).unwrap();
            Err("no git".into())
        });
        started.await.unwrap();
        store.discard_recording("another");
        assert_eq!(lock(&store.recording.slots).len(), 1);
        store.discard_recording("moving");
        assert!(lock(&store.recording.slots).is_empty());
        release.send(()).unwrap();
    }

    #[tokio::test]
    async fn delayed_git_never_blocks_send_or_an_unrelated_plan_and_late_results_are_discarded() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(tmp.path().into()));
        let (release, wait) = std::sync::mpsc::channel();
        let (entered, started) = oneshot::channel();
        store.start_with("slow", "folder", "first", false, move |_, _| {
            let _ = entered.send(());
            wait.recv_timeout(Duration::from_secs(8)).unwrap();
            Err("no git".into())
        });
        started.await.unwrap();
        store.observe("slow", &tool(ToolCall::ReadFile { path: "file".into() }));
        assert!(!lock(&store.recording.slots).values().next().unwrap().invalid);
        let other = tokio::time::timeout(Duration::from_secs(3), store.plan("other", vec![], true, None))
            .await
            .unwrap()
            .unwrap();
        assert!(!other.unavailable);
        store.observe("slow", &write());
        assert!(lock(&store.recording.slots).values().next().unwrap().invalid);
        release.send(()).unwrap();
        assert!(store.plan("slow", vec!["first".into()], true, None).await.unwrap().unavailable);
    }

    #[tokio::test]
    async fn steers_belong_to_the_opening_message_but_have_no_own_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(tmp.path().into()));
        files::example_change(repo.path());
        let cwd = repo.path().to_str().unwrap();
        store.start("chat", cwd, "opening", false);
        ready(&store, "chat").await;
        store.start("chat", cwd, "steer", true);
        store.observe("chat", &write());
        fs::write(repo.path().join("added"), "later").unwrap();
        let full = store.plan("chat", vec!["opening".into(), "steer".into()], true, None).await.unwrap();
        assert!(!full.unavailable);
        assert_eq!(full.changes.len(), 1);
        let reopened = Arc::new(Store::new(tmp.path().into()));
        assert!(reopened.plan("chat", vec!["steer".into()], true, None).await.unwrap().unavailable);
        assert!(
            !reopened
                .plan("chat", vec!["opening".into(), "steer".into()], true, None)
                .await
                .unwrap()
                .unavailable
        );
    }

    #[tokio::test]
    async fn next_write_invalidates_the_unfinished_previous_capture() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(tmp.path().into()));
        files::example_change(repo.path());
        let cwd = repo.path().to_str().unwrap();
        store.start("chat", cwd, "before", false);
        ready(&store, "chat").await;
        store.finish("chat");
        store.start("chat", cwd, "after", false);
        store.observe("chat", &write());
        assert!(lock(&store.recording.slots).values().all(|s| s.invalid));
        assert!(store.plan("chat", vec!["before".into()], true, None).await.unwrap().unavailable);
    }

    #[tokio::test]
    async fn two_chats_in_one_checkout_are_shared_even_while_capturing() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(tmp.path().into()));
        files::example_change(repo.path());
        let cwd = repo.path().to_str().unwrap();
        store.start("a", cwd, "msg", false);
        store.start("b", cwd, "other", false);
        assert!(lock(&store.recording.slots).values().all(|s| s.shared));
        ready(&store, "a").await;
        fs::write(repo.path().join("added"), "other").unwrap();
        let plan = store.plan("a", vec!["msg".into()], true, None).await.unwrap();
        assert!(plan.changes.is_empty());
        assert_eq!(plan.kept[0]["reason"], "otherChat");
        store.finish("b");
    }
}
