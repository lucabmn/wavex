//! Routines: what an agent does on a schedule (`wavex_proto::routines`).
//!
//! This device keeps the routines of the agents whose runs happen on it, in
//! `routines.json`, and fires them: a routine's prompt goes to its agent's
//! main chat, or to a task of its own. One that came due while the engine
//! was off fires once when it is next up.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Local, TimeZone, Utc};
use tokio::sync::watch;
use wavex_proto::{MAX_ROUTINES, MAX_ROUTINES_PER_AGENT, Routine, RoutineTarget, routine_message};

use crate::{DocHost, WorkspaceHost};

pub(crate) mod github;
mod history;
use history::Pending;

/// The longest the scheduler sleeps between looks at the clock. A computer
/// that slept doesn't count that time on the timer a sleep waits on, so a
/// long sleep would fire late by as long as the lid was shut.
const LOOK_EVERY: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Routines {
    inner: Arc<Store>,
}

struct Store {
    writable: bool,
    path: PathBuf,
    history: Mutex<std::collections::HashMap<String, history::History>>,
    runs: watch::Sender<u64>,
    routines: Mutex<Vec<Routine>>,
    changed: watch::Sender<Vec<Routine>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Routines {
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join("routines.json");
        let (routines,writable) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<Routine>>(&bytes) {
                Ok(list) => (list,true),
                Err(_) => {
                    let aside = path.with_extension(format!("unreadable-{}.json", uuid::Uuid::new_v4()));
                    let kept = std::fs::rename(&path,aside).is_ok();
                    tracing::warn!(kept,"Invalid routine settings");
                    (Vec::new(),kept)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(),true),
            Err(_) => (Vec::new(),false),
        };
        Self {
            inner: Arc::new(Store {
                writable,
                path,
                history: Mutex::default(),
                runs: watch::channel(0).0,
                changed: watch::channel(routines.clone()).0,
                routines: Mutex::new(routines),
            }),
        }
    }

    pub fn list(&self) -> Vec<Routine> {
        lock(&self.inner.routines).clone()
    }

    pub fn watch(&self) -> watch::Receiver<Vec<Routine>> {
        self.inner.changed.subscribe()
    }

    pub fn get(&self, id: &str) -> Option<Routine> {
        lock(&self.inner.routines).iter().find(|routine| routine.id == id).cloned()
    }

    fn update<T>(&self, change: impl FnOnce(&mut Vec<Routine>) -> Result<T,String>) -> Result<T,String> {
        if !self.inner.writable { return Err("Cannot read routine settings".into()) }
        let mut current = lock(&self.inner.routines);
        let mut next = current.clone();
        let out = change(&mut next)?;
        if *current == next { return Ok(out) }
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        crate::runner::write_private_atomic(&self.inner.path,&bytes).map_err(|_| "Cannot save routines")?;
        for old in current.iter() {
            if !next.iter().any(|r| r.id == old.id) { self.forget(&old.id); }
        }
        *current = next.clone();
        self.inner.changed.send_replace(next);
        Ok(out)
    }

    /// Keeps `routine`, new or changed, with its next time counted from
    /// `now`. When it last ran and when it was made stay as they were.
    pub fn save<Tz: TimeZone>(&self, routine: Routine, now: &DateTime<Tz>) -> Result<Routine, String> {
        let mut routine = routine.normalized(now).map_err(|error| error.to_string())?;
        let mut reset = false;
        let saved = self.update(|routines| {
            let of_agent = routines.iter().filter(|kept| kept.agent_id == routine.agent_id).count();
            let Some(at) = routines.iter().position(|kept| kept.id == routine.id) else {
                if routines.len() >= MAX_ROUTINES {
                    return Err(format!("This device keeps at most {MAX_ROUTINES} routines: delete one first"));
                }
                if of_agent >= MAX_ROUTINES_PER_AGENT {
                    return Err(format!("An agent has at most {MAX_ROUTINES_PER_AGENT} routines: delete one first"));
                }
                routine.last_run_at = None;
                routine.last_error = None;
                if routine.trigger.is_some() {
                    reset = true;
                }
                routines.push(routine.clone());
                return Ok(routine);
            };
            let kept = &mut routines[at];
            // An id names one agent's routine for good: saving over it under
            // another agent would take it away from the first.
            if kept.agent_id != routine.agent_id {
                return Err("That routine is another agent's".to_owned());
            }
            if routine.trigger != kept.trigger || routine.enabled != kept.enabled {
                reset = true;
            }
            routine.created_at = kept.created_at;
            routine.last_run_at = kept.last_run_at;
            routine.last_error = None;
            *kept = routine.clone();
            Ok(routine)
        })?;
        if reset { self.record(&saved.id, |h| h.reset(now.timestamp_millis()))?; }
        Ok(saved)
    }

    /// Drops `id`; with `agent`, only when it is that agent's.
    pub fn delete(&self, id: &str, agent: Option<&str>) -> bool {
        let mine = |routine: &Routine| routine.id == id && agent.is_none_or(|agent| routine.agent_id == agent);
        if !lock(&self.inner.routines).iter().any(mine) {
            return false;
        }
        self.update(|routines| {
            routines.retain(|routine| !mine(routine));
            Ok(())
        }).is_ok()
    }

    /// How long until the next routine comes due; `None` when none is on.
    pub fn until_next(&self, now: DateTime<Utc>) -> Option<Duration> {
        lock(&self.inner.routines)
            .iter()
            .filter(|routine| routine.enabled && routine.trigger.is_none())
            .filter_map(|routine| routine.next_run_at)
            .min()
            .map(|at| (at - now).to_std().unwrap_or_default())
    }

    /// Drops the routines of agents that are gone: `lives` says whether an
    /// agent still is.
    pub fn keep_only(&self, lives: impl Fn(&str) -> bool) {
        if lock(&self.inner.routines).iter().all(|routine| lives(&routine.agent_id)) {
            return;
        }
        let _ = self.update(|routines| {
            routines.retain(|routine| lives(&routine.agent_id));
            Ok(())
        });
    }

    /// Fires every routine that has come due at `now`, each moving on to its
    /// next time whether or not `fire` could deliver it.
    pub fn fire_due<Tz: TimeZone>(&self, now: &DateTime<Tz>, fire: impl Fn(&Routine) -> Result<(), String>) -> usize {
        self.fire_scheduled(now, |r,_| fire(r).map(|_| None))
    }

    fn fire_scheduled<Tz: TimeZone>(&self, now: &DateTime<Tz>, fire: impl Fn(&Routine,&str) -> history::Receipt) -> usize {
        let at = now.with_timezone(&Utc);
        let due: Vec<Routine> = lock(&self.inner.routines).iter().filter(|routine| routine.trigger.is_none() && routine.due(at)).cloned().collect();
        if due.is_empty() {
            return 0;
        }
        // Delivery happens outside the lock: it reaches into the chats.
        // A previous delivery can take long enough for a later routine
        // to be changed or cancelled. Its replacement has its own clock.
        let outcomes: Vec<_> = due.into_iter()
            .filter(|routine| self.get(&routine.id).as_ref() == Some(routine))
            .map(|routine| {
                let result = self.launch(&routine, at, |h| h.schedule(&routine), &fire);
                (routine, result)
            })
            .collect();
        let fired = outcomes.iter().filter(|(_,r)| !matches!(r,Ok(false))).count();
        let saved = self.update(|routines| {
            for (sent, outcome) in outcomes {
                if let Some(routine) = routines.iter_mut().find(|routine| **routine == sent) {
                    if let Err(why) = &outcome {
                        tracing::warn!(routine = %sent.id, %why, "a routine couldn't fire");
                    }
                    if matches!(outcome, Ok(false)) {
                        routine.next_run_at = routine.schedule.next_after(now);
                        routine.enabled = routine.next_run_at.is_some();
                    } else {
                        routine.fired(now, outcome.map(drop));
                    }
                }
            }
            Ok(())
        });
        if saved.is_err() { tracing::warn!("Could not advance routine schedule"); }
        fired
    }

    /// Fires `id` now, whatever its schedule says, without moving its next
    /// time.
    pub fn fire_now(&self, id: &str, fire: impl Fn(&Routine) -> Result<(), String>) -> Result<(), String> {
        self.fire_manual(id, |r,_| fire(r).map(|_| None))
    }

    pub(crate) fn fire_manual(&self, id: &str, fire: impl Fn(&Routine,&str) -> history::Receipt) -> Result<(), String> {
        let routine = self.get(id).ok_or_else(|| format!("no such routine: {id}"))?;
        let outcome = self.launch(&routine, Utc::now(), |_| Some(Pending::new("manual")), fire);
        self.update(|routines| {
            if let Some(kept) = routines.iter_mut().find(|kept| **kept == routine) {
                match &outcome {
                    Ok(false) => {}
                    Ok(true) => {
                        kept.last_run_at = Some(Utc::now());
                        kept.last_error = None;
                    }
                    Err(why) => kept.last_error = Some(why.clone()),
                }
            }
            Ok(())
        })?;
        outcome.map(drop)
    }
}

/// Fires this device's routines as they come due.
pub(crate) struct Scheduler {
    pub routines: Routines,
    pub workspace: WorkspaceHost,
    pub doc_host: DocHost,
    pub device_id: String,
}

impl Scheduler {
    pub(crate) fn spawn(self) {
        let host = self.doc_host.clone();
        host.spawn_worker(async move {
            tokio::join!(self.run(), self.github_loop());
        });
    }

    // A slow GitHub command must not delay a clock-based routine.
    async fn github_loop(&self) {
        loop {
            if self.workspace.team_device().is_none()
                && (crate::runner::agent_session().is_none() || self.workspace.registry_synced())
            {
                self.poll_github().await;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    async fn run(&self) {
        let mut changed = self.routines.watch();
        let mut agents = self.workspace.watch_agents();
        let mut heard_of_agents = false;
        loop {
            changed.borrow_and_update();
            // An agent that was deleted takes its routines with it; one that
            // is only not heard of yet (the registry still loading) keeps
            // them.
            let known = agents.borrow_and_update().clone();
            heard_of_agents |= !known.agents.is_empty();
            if heard_of_agents {
                self.routines.keep_only(|agent| known.agents.iter().any(|a| a.id == agent));
            }
            // No scheduler runs on a sleeping volume. After boot, wait for
            // the authoritative agent and its current main chat. Each late
            // routine fires once, then advances from now.
            if crate::runner::agent_session().is_some() && !self.workspace.registry_synced() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            self.reconcile();
            self.routines.fire_scheduled(&Local::now(), |routine,id| self.deliver(routine,id));
            let wait = self.routines.until_next(Utc::now())
                .map_or(LOOK_EVERY, |wait| wait.clamp(Duration::from_secs(1),LOOK_EVERY));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                heard = changed.changed() => if heard.is_err() { return },
                heard = agents.changed() => if heard.is_err() { return },
            }
        }
    }

    /// Sends a routine's prompt where it goes.
    pub(super) fn deliver(&self, routine: &Routine, id: &str) -> history::Receipt {
        deliver(&self.routines, &self.workspace, &self.doc_host, &self.device_id, routine, id).map(Some)
    }
}

pub(crate) fn deliver(
    routines: &Routines,
    workspace: &WorkspaceHost,
    doc_host: &DocHost,
    device_id: &str,
    routine: &Routine,
    id: &str,
) -> Result<(String, String), String> {
    // Neither place a routine goes exists there: no main chat, and no task.
    if workspace.team_device().is_some() {
        return Err(crate::team_device::TEAM_RUNS_NO_ROUTINES.into());
    }
    let agent = workspace.agent(&routine.agent_id).ok_or("Its agent is gone")?;
    if agent.archived {
        return Err(format!("{} is archived", agent.name));
    }
    if agent.run_device() != device_id {
        return Err(format!("{} runs on another device now", agent.name));
    }
    let chat = match routine.target {
        RoutineTarget::Main => agent.main_chat_id.clone().filter(|id| {
            workspace.chat(id).ok().flatten().is_some_and(|chat| {
                chat.agent_id.as_deref() == Some(&agent.id) && chat.device_id == device_id && !chat.archived
            })
        }).ok_or_else(|| format!("{} has no main chat yet", agent.name))?,
        RoutineTarget::Task => {
            let chat = id.to_owned();
            if workspace.chat(&chat).map_err(|e| e.to_string())?.is_none() {
                workspace
                .create_agent_task(&agent, &chat, Some(&routine.title), None)
                .map_err(|error| error.to_string())?;
            }
            chat
        }
    };
    let chat = routines.destination(routine,id,&chat)?;
    if !workspace.chat(&chat).ok().flatten().is_some_and(|c| c.device_id == device_id
        && !c.archived && c.agent_id.as_deref() == Some(&agent.id)) {
        return Err("The destination chat is no longer available.".into());
    }
    doc_host
        .queue_routine(&chat, id, &routine_message(routine))
        .map(|message| (chat, message))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use std::sync::Mutex as StdMutex;
    use wavex_proto::Schedule;

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn routine(id: &str, agent: &str, schedule: Schedule) -> Routine {
        Routine {
            id: id.into(),
            agent_id: agent.into(),
            title: "Morning brief".into(),
            prompt: "Summarise what came in overnight.".into(),
            schedule,
            trigger: None,
            max_runs_per_day: None,
            overlap: None,
            target: RoutineTarget::Main,
            enabled: true,
            next_run_at: None,
            last_run_at: None,
            last_error: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn failed_settings_write_preserves_routine_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        store.save(routine("a","agent",Schedule::Every { minutes:60 }),&Utc::now()).unwrap();
        store.fire_now("a", |_| Ok(())).unwrap();
        std::fs::remove_file(&store.inner.path).unwrap();
        std::fs::create_dir(&store.inner.path).unwrap();
        assert!(!store.delete("a",None));
        assert!(store.get("a").is_some());
        assert_eq!(store.runs("a",None,10).len(),1);
        assert!(Routines::open(dir.path()).save(routine("b","agent",Schedule::Every { minutes:60 }),&Utc::now()).is_err());
    }

    #[test]
    fn personal_due_batch_skips_a_cancelled_routine_and_preserves_a_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        let start = at("2026-03-02T08:00:00+01:00");
        let due = at("2026-03-02T09:00:00+01:00");
        for id in ["first", "second"] {
            store.save(routine(id, "ada", Schedule::Every { minutes: 60 }), &start).unwrap();
        }
        let sent = StdMutex::new(Vec::new());
        store.fire_due(&due, |r| {
            sent.lock().unwrap().push(r.id.clone());
            if r.id == "first" {
                assert!(store.delete("second", Some("ada")));
                assert!(store.delete("first", Some("ada")));
                store.save(routine("first", "other", Schedule::Every { minutes: 30 }), &due).unwrap();
            }
            Ok(())
        });
        assert_eq!(*sent.lock().unwrap(), ["first"]);
        assert_eq!(store.get("first").unwrap().last_run_at, None);
    }

    #[test]
    fn a_routine_due_while_the_engine_was_off_fires_once_when_it_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let monday = at("2026-03-02T08:00:00+01:00");
        let store = Routines::open(dir.path());
        let kept = store.save(routine("brief", "ada", Schedule::Daily { hour: 9, minute: 0, weekdays: vec![] }), &monday).unwrap();
        assert_eq!(kept.next_run_at, Some(at("2026-03-02T09:00:00+01:00").with_timezone(&Utc)));
        store.save(routine("poll", "ada", Schedule::Every { minutes: 30 }), &monday).unwrap();

        let fired = StdMutex::new(Vec::new());
        let fire = |routine: &Routine| {
            fired.lock().unwrap().push(routine.id.clone());
            Ok(())
        };
        // Nothing is due yet.
        assert_eq!(store.fire_due(&monday, fire), 0);

        // The engine comes back three days on: each fires once, not once per
        // time it was missed.
        drop(store);
        let store = Routines::open(dir.path());
        let back = at("2026-03-05T14:00:00+01:00");
        assert_eq!(store.fire_due(&back, fire), 2);
        assert_eq!(store.fire_due(&back, fire), 0);
        assert_eq!(*fired.lock().unwrap(), ["brief", "poll"]);
        let brief = store.get("brief").unwrap();
        assert_eq!(brief.next_run_at, Some(at("2026-03-06T09:00:00+01:00").with_timezone(&Utc)));
        assert_eq!(brief.last_run_at, Some(back.with_timezone(&Utc)));
        assert_eq!(store.get("poll").unwrap().next_run_at, Some(at("2026-03-05T14:30:00+01:00").with_timezone(&Utc)));
    }

    #[test]
    fn a_routine_that_cant_fire_says_why_and_still_moves_on() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        let monday = at("2026-03-02T08:00:00+01:00");
        store.save(routine("brief", "ada", Schedule::Every { minutes: 60 }), &monday).unwrap();
        let later = at("2026-03-02T09:30:00+01:00");
        assert_eq!(store.fire_due(&later, |_| Err("Ada is archived".into())), 1);
        let brief = store.get("brief").unwrap();
        assert_eq!(brief.last_error.as_deref(), Some("Ada is archived"));
        assert_eq!(brief.last_run_at, None);
        assert_eq!(brief.next_run_at, Some(at("2026-03-02T10:30:00+01:00").with_timezone(&Utc)));

        // Saving it again clears the complaint and keeps when it was made.
        let again = store.save(routine("brief", "ada", Schedule::Every { minutes: 15 }), &later).unwrap();
        assert_eq!((again.last_error, again.created_at), (None, brief.created_at));
        assert_eq!(store.list().len(), 1);

        // One that is switched off never comes due.
        let mut off = routine("brief", "ada", Schedule::Every { minutes: 15 });
        off.enabled = false;
        store.save(off, &later).unwrap();
        assert_eq!(store.fire_due(&at("2026-03-09T09:30:00+01:00"), |_| Ok(())), 0);
    }

    #[test]
    fn a_routine_fired_by_hand_keeps_its_schedule_and_a_deleted_agent_takes_its_routines() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        let monday = at("2026-03-02T08:00:00+01:00");
        let kept = store.save(routine("brief", "ada", Schedule::Daily { hour: 9, minute: 0, weekdays: vec![] }), &monday).unwrap();
        store.save(routine("scan", "scout", Schedule::Every { minutes: 60 }), &monday).unwrap();
        let mut heard = store.watch();
        heard.borrow_and_update();

        store.fire_now("brief", |_| Ok(())).unwrap();
        let after = store.get("brief").unwrap();
        assert!(after.last_run_at.is_some());
        assert_eq!(after.next_run_at, kept.next_run_at);
        assert!(store.fire_now("nope", |_| Ok(())).unwrap_err().contains("no such routine"));
        assert!(heard.has_changed().unwrap());

        store.keep_only(|agent| agent == "ada");
        assert_eq!(store.list().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["brief"]);
        // Another agent neither takes a routine over nor deletes it.
        let stolen = store.save(routine("brief", "scout", Schedule::Every { minutes: 60 }), &monday).unwrap_err();
        assert!(stolen.contains("another agent's"), "{stolen}");
        assert!(!store.delete("brief", Some("scout")));
        assert!(store.delete("brief", Some("ada")) && !store.delete("brief", None));
        assert!(Routines::open(dir.path()).list().is_empty());
    }

    #[test]
    fn an_agent_has_only_so_many_routines() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        let now = Utc::now();
        for n in 0..MAX_ROUTINES_PER_AGENT {
            store.save(routine(&format!("r{n}"), "ada", Schedule::Every { minutes: 60 }), &now).unwrap();
        }
        let full = store.save(routine("one-more", "ada", Schedule::Every { minutes: 60 }), &now).unwrap_err();
        assert!(full.contains("at most 20"), "{full}");
        // Changing one it has is still fine, and so is another agent's first.
        store.save(routine("r0", "ada", Schedule::Every { minutes: 30 }), &now).unwrap();
        store.save(routine("scan", "scout", Schedule::Every { minutes: 60 }), &now).unwrap();
    }

    #[test]
    fn a_bad_routine_is_refused_in_words() {
        let dir = tempfile::tempdir().unwrap();
        let store = Routines::open(dir.path());
        let refused = store.save(routine("brief", "ada", Schedule::Every { minutes: 1 }), &Utc::now()).unwrap_err();
        assert!(refused.contains("every 5 minutes"), "{refused}");
        assert!(store.list().is_empty());
    }
}
