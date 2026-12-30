//! The event receipt, daily counter and run are one durable write before delivery.
use sha2::Digest;
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) type Receipt = Result<Option<(String, String)>, String>;

#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct History {
    pub since: i64,
    seen: BTreeMap<String, i64>,
    day: String,
    used: u32,
    runs: Vec<Value>,
    waiting: Vec<Pending>,
    pub delay: i64,
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Pending {
    cause: String,
    event: Option<Value>,
    data: String,
}

impl Pending {
    pub fn new(cause: &str) -> Self {
        Self { cause: cause.into(), event: None, data: String::new() }
    }
}

impl History {
    pub fn reset(&mut self, since: i64) {
        self.since = since;
        self.delay = 0;
        self.seen.clear();
        self.waiting.clear();
    }

    pub fn collect(&mut self, events: &[github::Event], now: i64) -> Option<Pending> {
        let mut batch = Pending::new("github");
        let mut count = 0;
        for e in events {
            if e.at <= self.since || self.seen.contains_key(&e.id) { continue }
            self.seen.insert(e.id.clone(), e.at);
            count += 1;
            batch.event.get_or_insert_with(|| json!({"kind":e.kind,"title":e.title,"url":e.url}));
            if batch.data.len() < 16000 {
                batch.data.push_str(&format!("{} {}\n{}\n{}\n", e.kind, e.url, e.title, e.body));
            }
        }
        // Keep a lookback for delayed GitHub updates. Never forget a receipt
        // without advancing the floor which excludes that event for good.
        self.since = self.since.max(now - 7 * 86_400_000);
        self.seen.retain(|_, t| *t > self.since);
        batch.event.as_mut()?["count"] = json!(count);
        Some(batch)
    }

    fn busy(&self) -> bool {
        self.runs.iter().any(|r| r["status"] == "running")
    }

    pub(super) fn skip(&mut self, mut run: Value, why: &str) {
        if let Some(last) = self.runs.first_mut()
            && last["status"] == "skipped" && last["reason"] == why && last["cause"] == run["cause"]
        {
            last["count"] = json!(last["count"].as_u64().unwrap_or(1) + 1);
            last["endedAt"] = run["at"].clone();
            if last["event"].is_object() {
                last["event"]["count"] = json!(last["event"]["count"].as_u64().unwrap_or(1)
                    + run["event"]["count"].as_u64().unwrap_or(1));
            }
            return;
        }
        run["status"] = json!("skipped");
        run["reason"] = json!(why);
        run["endedAt"] = run["at"].clone();
        self.push(run);
    }

    fn push(&mut self, run: Value) {
        self.runs.insert(0, run);
        self.runs.truncate(50);
    }

    fn claim(&mut self, r: &Routine, pending: Pending, now: DateTime<Utc>) -> Option<(String, Pending)> {
        let day = now.with_timezone(&Local).date_naive().to_string();
        if self.day != day {
            self.day = day;
            self.used = 0;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mut run = json!({"id":id,"routineId":r.id,"at":now,"cause":pending.cause,"status":"running"});
        if let Some(e) = &pending.event { run["event"] = e.clone(); }
        let limit = r.max_runs_per_day.or(r.trigger.as_ref().map(|_| 20));
        if limit.is_some_and(|n| self.used >= u32::from(n)) {
            self.skip(run, "cap");
            return None;
        }
        if self.busy() && (r.overlap.is_some() || r.trigger.is_some()) {
            if r.overlap.as_deref() == Some("queue") && self.waiting.len() < 50 {
                self.waiting.push(pending);
            } else {
                self.skip(run, "overlap");
            }
            return None;
        }
        self.used += 1;
        self.push(run);
        Some((id, pending))
    }

    fn finish(&mut self, id: &str, error: Option<String>) {
        if let Some(run) = self.runs.iter_mut().find(|r| r["id"] == id) {
            run["endedAt"] = json!(Utc::now());
            run["status"] = json!(if error.is_some() { "failed" } else { "done" });
            if let Some(error) = error {
                run["reason"] = json!("error");
                run["error"] = json!(error);
            }
            run.as_object_mut().unwrap().remove("message");
        }
    }
}

impl Routines {
    pub(super) fn history_path(&self, id: &str) -> PathBuf {
        // IDs passed by callers must never become path components.
        self.inner.path.with_file_name(format!("routine-{:x}.json", sha2::Sha256::digest(id.as_bytes())))
    }

    pub(super) fn forget(&self, id: &str) {
        let mut cache = lock(&self.inner.history);
        cache.remove(id);
        let _ = std::fs::remove_file(self.history_path(id));
    }

    fn load(&self, id: &str) -> Result<History, String> {
        match std::fs::read(self.history_path(id)) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(History::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn history(&self, id: &str) -> Result<History, String> {
        let mut cache = lock(&self.inner.history);
        if let Some(h) = cache.get(id) { return Ok(h.clone()) }
        let history = self.load(id)?;
        cache.insert(id.into(), history.clone());
        Ok(history)
    }

    pub(super) fn record<T>(&self, id: &str, f: impl FnOnce(&mut History) -> T) -> Result<T,String> {
        let mut cache = lock(&self.inner.history);
        let mut history = match cache.get(id) {
            Some(h) => h.clone(),
            None => self.load(id)?,
        };
        let result = f(&mut history);
        let path = self.history_path(id);
        let raw = serde_json::to_vec(&history).map_err(|e| e.to_string())?;
        crate::runner::write_private_atomic(&path, &raw).map_err(|e| e.to_string())?;
        cache.insert(id.into(),history);
        self.inner.runs.send_modify(|n| *n += 1);
        Ok(result)
    }

    pub(crate) fn runs(&self, id: &str, before: Option<DateTime<Utc>>, limit: usize) -> Vec<Value> {
        if self.get(id).is_none() { return vec![] }
        self.history(id).unwrap_or_default().runs.into_iter()
            .filter(|r| before.is_none_or(|b| github::time(&r["at"]) < b.timestamp_millis()))
            .take(limit).map(|mut r| {
                r.as_object_mut().unwrap().remove("message");
                r
            }).collect()
    }

    pub(crate) fn watch_runs(&self) -> watch::Receiver<u64> {
        self.inner.runs.subscribe()
    }

    pub(super) fn launch(&self, routine: &Routine, now: DateTime<Utc>,
        pending: impl FnOnce(&mut History) -> Option<Pending>,
        fire: impl FnOnce(&Routine) -> Receipt,
    ) -> Result<bool, String> {
        let claimed = self.record(&routine.id, |history| {
            let item = pending(history)?;
            history.claim(routine, item, now)
        })?;
        let Some((id, item)) = claimed else { return Ok(false) };
        let mut request = routine.clone();
        if !item.data.is_empty() {
            request.prompt.push_str("\n\n");
            request.prompt.push_str(&crate::pr_care::quote(&item.data));
        }
        let result = fire(&request);
        if self.get(&routine.id).as_ref().is_none_or(|r| r.created_at != routine.created_at) {
            return result.map(|_| true);
        }
        self.record(&routine.id, |h| match &result {
            Ok(None) => h.finish(&id, None),
            Ok(Some((chat, message))) => {
                if let Some(run) = h.runs.iter_mut().find(|r| r["id"] == id) {
                    run["chatId"] = json!(chat);
                    run["message"] = json!(message);
                }
            }
            Err(why) => h.finish(&id, Some(why.clone())),
        })?;
        result.map(|_| true)
    }

}

impl Scheduler {
    pub(super) fn reconcile(&self) {
        for r in self.routines.list() {
            let Ok(h) = self.routines.history(&r.id) else { continue };
            for run in h.runs.iter().filter(|v| v["status"] == "running") {
                let Some(id) = run["id"].as_str() else { continue };
                let error = if let Some(chat) = run["chatId"].as_str() {
                    let Some(sessions) = self.doc_host.sessions() else { continue };
                    let Ok(handle) = self.doc_host.open(chat) else { continue };
                    if handle.watch_queue().borrow().iter().any(|q| run["message"] == q.id)
                        || sessions.turn_in_flight(chat) { continue }
                    sessions.session_status(chat).filter(|s| s.status == wavex_proto::SessionStatus::Errored)
                        .map(|_| "The chat run failed".to_owned())
                } else {
                    if github::time(&run["at"]) > Utc::now().timestamp_millis() - 60_000 { continue }
                    Some("Interrupted during delivery".to_owned())
                };
                let _ = self.routines.record(&r.id, |h| h.finish(id, error));
            }
            if !h.waiting.is_empty() {
                let _ = self.routines.launch(&r, Utc::now(),
                    |h| (!h.busy() && !h.waiting.is_empty()).then(|| h.waiting.remove(0)),
                    |routine| self.deliver(routine));

            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as Span;

    fn routine() -> Routine {
        serde_json::from_value(json!({
            "id":"daily","agentId":"worker","title":"Check","prompt":"Report",
            "schedule":{"kind":"every","minutes":5},"createdAt":"2026-01-01T00:00:00Z",
            "trigger":{"kind":"github","repo":"example/project","events":["issueOpened"]}
        })).unwrap()
    }

    fn event(id: &str, at: i64) -> github::Event {
        github::Event { id:id.into(), kind:"issueOpened", at, title:"new".into(), url:String::new(), body:String::new() }
    }

    #[test]
    fn starts_now_bundles_downtime_and_deduplicates_across_restart() {
        let temp = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let t = now.timestamp_millis();
        let events = [event("before", t-1), event("a",t+1), event("b",t+2), event("a",t+1)];
        let store = Routines::open(temp.path());
        let mut r = store.save(routine(), &now).unwrap();
        assert_eq!(store.fire_due(&(now+Span::days(1)), |_| panic!("poll, don't fire")),0);
        store.record(&r.id, |h| {
            let item = h.collect(&events,t+86_400_000).unwrap();
            assert_eq!(item.event.as_ref().unwrap()["count"],2);
            h.claim(&r,item,now).unwrap();
        }).unwrap();
        drop(store);
        let store = Routines::open(temp.path());
        let mut h = store.history(&r.id).unwrap();
        assert!(h.collect(&events,t+86_400_001).is_none());
        assert_eq!(h.runs.len(),1);
        r.trigger.as_mut().unwrap().branch = Some("main".into());
        store.save(r,&(now+Span::days(2))).unwrap();
        assert!(store.history("daily").unwrap().collect(&events,t+172_800_001).is_none());
    }

    #[test]
    fn overlap_queue_skip_daily_cap_and_bounded_history() {
        let mut r = routine();
        let mut h = History::default();
        let now = Utc::now();
        let run = || Pending::new("github");
        let (id,_) = h.claim(&r,run(),now).unwrap();
        for _ in 0..2 { assert!(h.claim(&r,run(),now).is_none()); }
        assert_eq!(h.runs[0]["reason"],"overlap");
        assert_eq!(h.runs[0]["count"],2);
        r.overlap = Some("queue".into());
        assert!(h.claim(&r,run(),now).is_none());
        assert_eq!(h.waiting.len(),1);
        h.finish(&id,None);
        for _ in 1..20 {
            let (id,_) = h.claim(&r,run(),now).unwrap();
            h.finish(&id,None);
        }
        assert!(h.claim(&r,run(),now).is_none());
        assert_eq!(h.runs[0]["reason"],"cap");
        r.max_runs_per_day = Some(1);
        for d in 1..70 {
            let next = now + Span::days(d);
            let (id,_) = h.claim(&r,run(),next).unwrap();
            h.finish(&id,None);
            assert!(h.claim(&r,run(),next).is_none());
        }
        assert_eq!(h.runs.len(),50);
    }

    #[test]
    fn old_routine_file_has_no_limit_or_trigger() {
        let temp = tempfile::tempdir().unwrap();
        let mut old = json!(routine());
        old.as_object_mut().unwrap().remove("trigger");
        std::fs::write(temp.path().join("routines.json"),json!([old]).to_string()).unwrap();
        let mut r = Routines::open(temp.path()).get("daily").unwrap();
        assert_eq!((&r.trigger,r.max_runs_per_day,&r.overlap),(&None,None,&None));
        for n in [0,201] {
            r.max_runs_per_day = Some(n);
            assert!(r.clone().normalized(&Utc::now()).is_err());
        }
    }

    #[test]
    fn schedule_and_manual_share_the_limit_even_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let store = Routines::open(temp.path());
        let now = Utc::now();
        let mut r = routine();
        r.trigger = None;
        r.max_runs_per_day = Some(1);
        store.save(r,&(now-Span::minutes(10))).unwrap();
        assert_eq!(store.fire_due(&now, |_| Ok(())),1);
        drop(store);
        let store = Routines::open(temp.path());
        store.fire_now("daily", |_| panic!("already at cap")).unwrap();
        let runs = store.runs("daily",None,50);
        assert_eq!(runs[0]["reason"],"cap");
        assert_eq!(runs[1]["status"],"done");
        assert_eq!(runs[1]["cause"],"schedule");
    }
}
