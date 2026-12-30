use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) async fn stamp(root: PathBuf) -> u64 {
    tokio::task::spawn_blocking(move || {
        let mut hash = DefaultHasher::new();
        let mut builder = ignore::WalkBuilder::new(&root);
        builder.hidden(false).sort_by_file_name(|a,b| a.cmp(b))
            .filter_entry(|e| !matches!(e.file_name().to_str(), Some(".git" | "target" | "node_modules")));
        if crate::repos::session_home_dir().is_ok_and(|home| home == root) {
            builder.max_depth(Some(1));
        }
        for item in builder.build().flatten() {
            if item.file_type().is_some_and(|t| t.is_file()) && let Ok(meta) = item.metadata() {
                item.path().hash(&mut hash);
                meta.len().hash(&mut hash);
                meta.modified().ok().hash(&mut hash);
            }
        }
        hash.finish()
    }).await.unwrap_or_default()
}

impl Service {
    pub(super) async fn folder(&self, chat: &wavex_proto::Chat) -> Result<(PathBuf, PathBuf)> {
        let cwd = crate::repos::chat_folder(&self.workspace, chat, &self.repos.scratch_root())?;
        let path = PathBuf::from(cwd);
        // A moved checkout has its own bare repository. It isn't in the
        // old project's worktree list, even when both machines have a copy.
        if self.workspace.moves().row(&chat.id).and_then(|row| row.location)
            .is_some_and(|location| Path::new(&location.cwd) == path && path.is_dir()
                && chat.checkout_id.as_deref() == Some(&location.checkout))
        {
            return Ok((path.clone(), path));
        }
        let Some(space) = &chat.space_id else {
            if !path.is_dir() { return Err("Chat folder is unavailable.".into()) }
            return Ok((path.clone(), path));
        };
        let project = self.workspace.space(space).map_err(|e| e.to_string())?.ok_or("Project not found.")?;
        if project.device_id != self.workspace.device_id() { return Err("Project is on another device.".into()) }
        let root = std::fs::canonicalize(project.path).map_err(|_| "Project folder is unavailable.")?;
        let cwd = self.repos.workspace_checkout(&root, &path).await.ok_or("Chat checkout is unavailable.")?;
        Ok((root, cwd))
    }

    pub(crate) fn start(self) {
        self.docs.clone().spawn_worker(async move {
            let mut workers = tokio::task::JoinSet::new();
            let mut running = HashSet::new();
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                while let Some(done) = workers.try_join_next() {
                    if let Ok(key) = done { running.remove(&key); }
                }
                // Do not charge downtime after an interrupted turn.
                let now = now_ms();
                if self.goals.lock().jobs.values().any(|j| j.active.values().any(|f| now-f.start >= 10_000)) {
                    let _ = self.goals.update(|d| {
                        for job in d.jobs.values_mut() { job.checkpoint(now); }
                        Ok(())
                    });
                }
                let (jobs, rows) = {
                    let d = self.goals.lock();
                    let jobs = d.jobs.iter().filter(|(_,job)| job.ended.is_none()
                        && (job.state != State::Paused || !job.active.is_empty()))
                        .map(|(id,_)| id.clone()).collect::<Vec<_>>();
                    let rows = d.comparisons.iter().filter(|(_,row)| row.pending())
                        .map(|(id,_)| id.clone()).collect::<Vec<_>>();
                    (jobs, rows)
                };
                for key in jobs.into_iter().map(|id| (false,id)).chain(rows.into_iter().map(|id| (true,id))) {
                    if !running.insert(key.clone()) { continue }
                    let service = self.clone();
                    workers.spawn(async move {
                        if key.0 { service.collect(&key.1).await; }
                        else { service.tick(&key.1).await; }
                        key
                    });
                }
            }
        });
    }

    pub(super) fn busy(&self, id: &str) -> bool {
        self.sessions.turn_in_flight(id) || self.sessions.settling(id)
            || self.sessions.revival_pending(id) || self.sessions.reviving(id)
            || self.sessions.session_status(id).is_some_and(|s| s.waiting.is_some())
    }

    async fn tick(&self, id: &str) {
        self.sessions.wait_for_recovery(id).await;
        let Ok(_admission) = self.workspace.moves().background(id).try_read_owned() else { return };
        if !self.docs.hosts(id) || self.docs.preparing(id) { return }
        let generation = self.docs.rewinds().generation(id);
        let Some(job) = self.goals.job(id) else { return };
        if job.ended.is_some() { return }
        // A pre-restart turn was already charged. Boot recovery has first claim on it.
        for (chat, flight) in &job.active {
            if !flight.recovered { continue }
            self.sessions.wait_for_recovery(chat).await;
            if self.busy(chat) { continue }
            let _ = self.goals.edit(id, |j| {
                if j.active.get(chat).is_some_and(|f| f.recovered && f.message == flight.message) {
                    j.active.remove(chat);
                    if chat == id {
                        j.resume = true;
                        if j.paused.as_deref() == Some("question") { j.pause("restart"); }
                        j.questions.clear();
                    }
                }
                Ok(())
            });
            return;
        }
        if !job.active.is_empty() {
            if job.goal.budget.minutes.is_some_and(|limit| job.minutes() >= limit)
                || job.goal.budget.usd.is_some_and(|limit| job.spent.usd >= limit)
            {
                if self.goals.edit(id, |j| {
                    if j.revision != job.revision { return Err(CHANGED.into()) }
                    j.set(State::OutOfBudget, None);
                    Ok(())
                }).is_ok() {
                    for chat in job.active.keys() { let _ = self.sessions.interrupt(chat).await; }
                }
            }
            return;
        }
        if job.state == State::Paused || self.busy(id) || job.helpers(id) > 0 { return }
        if self.docs.open(id).is_ok_and(|h| h.human_pending()) || self.sessions.pending_limit(id)
            || self.sessions.care().is_some_and(|care| care.wants_wake(id))
        {
            return;
        }
        let decision = self.step(id, &job, generation).await;
        if decision.is_err() && self.docs.hosts(id) {
            let _ = self.goals.edit(id, |j| {
                if j.revision != job.revision { return Err(CHANGED.into()) }
                j.pause("error");
                Ok(())
            });
        }
    }

    async fn step(&self, id: &str, job: &Job, generation: u64) -> Result<()> {
        let chat = self.chat(id)?;
        if chat.archived { return Err("Chat archived.".into()) }
        if job.state == State::Checking {
            let (root, cwd) = self.folder(&chat).await?;
            let result = if let Some(check) = &job.goal.check {
                let mut changes = self.goals.changes.subscribe();
                self.goals.edit(id, |j| {
                    if j.revision != job.revision || j.checking { return Err(CHANGED.into()) }
                    j.checking = true;
                    Ok(())
                })?;
                let env = crate::project_actions::project_environment(&root, &cwd, false);
                let changed = async {
                    while changes.changed().await.is_ok() {
                        if self.goals.job(id).is_none_or(|j| j.revision != job.revision) { break }
                    }
                };
                let folder = cwd.to_string_lossy();
                let out = tokio::select! {
                    _ = changed => return Ok(()),
                    result = self.commands.run_project(&folder, &check.command,
                        Duration::from_secs(check.timeout_seconds), &env) => result?,
                };
                let tail: String = out.output.chars().rev().take(3000).collect::<Vec<_>>().into_iter().rev().collect();
                Some(json!({
                    "ok": !out.timed_out && out.exit_code == Some(0), "exitCode":out.exit_code,
                    "tail": if out.timed_out { format!("Check timed out.\n{tail}") } else { tail }, "at":now_ms(),
                }))
            } else { None };
            let stamp = stamp(cwd).await;
            self.goals.edit(id, |j| {
                if j.revision != job.revision { return Err(CHANGED.into()) }
                j.checked(stamp, result);
                Ok(())
            })?;
        } else if job.exhausted() {
            self.goals.edit(id, |j| {
                if j.revision != job.revision { return Err(CHANGED.into()) }
                j.set(State::OutOfBudget, None);
                Ok(())
            })?;
        } else {
            let message = format!("goal-{}", job.revision);
            self.docs.deliver_wake(id, &message, &job.prompt(), generation).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
