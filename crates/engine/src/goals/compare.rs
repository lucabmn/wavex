use super::*;
use wavex_proto::{AccessMode, ChatConfig, CheckoutDiff, SandboxLevel};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Comparison {
    id: String,
    space: String,
    prompt: String,
    attachments: Vec<String>,
    #[serde(default = "previous_access")]
    access: AccessMode,
    base: String,
    created: i64,
    entries: Vec<Entry>,
    picked: Option<String>,
    verdict: Option<Value>,
}

// Comparisons saved before access was selectable were always supervised.
fn previous_access() -> AccessMode { AccessMode::Supervised }

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    chat: String,
    target: Value,
    state: String,
    error: Option<String>,
    start: Option<i64>,
    spent: Spent,
    closing: bool,
    summary: Option<String>,
    stats: [usize; 3],
    #[serde(default)]
    preparing: bool,
    #[serde(skip)]
    recovering: bool,
}

impl Entry {
    fn new(target: &Value) -> Result<Self> {
        let mut options = json!({"harness":required(target,"harness")?,"model":required(target,"model")?});
        if !target["reasoning"].is_null() { options["reasoning"] = target["reasoning"].clone(); }
        Ok(Self {
            chat: new_id(), target: options, state: "starting".into(), error: None, start: None,
            spent: Spent::default(), closing: false, summary: None, stats: [0;3], preparing: false, recovering: false,
        })
    }

    fn view(&self) -> Value {
        let live = self.start.map_or(0, |t| (now_ms() - t).max(0));
        let [added,removed,files] = self.stats;
        let mut v = self.target.clone();
        v["chatId"] = json!(self.chat);
        v["state"] = if self.preparing { json!("starting") } else { json!(self.state) };
        v["minutes"] = json!((self.spent.elapsed + live) as f64 / 60_000.);
        v["added"] = json!(added);
        v["removed"] = json!(removed);
        v["files"] = json!(files);
        if let Some(usd) = self.spent.cost() { v["usd"] = json!(usd); }
        if let Some(err) = &self.error { v["error"] = json!(err); }
        if let Some(s) = &self.summary { v["summary"] = json!(s); }
        v
    }

    fn failed(&mut self, message: &str) {
        self.state = "failed".into();
        self.error = Some(cap(message, 500));
        self.start = None;
    }

    fn open(&self) -> bool { !matches!(self.state.as_str(), "done" | "failed") }
}

impl Comparison {
    pub(super) fn pending(&self) -> bool {
        self.entries.iter().any(|e| e.preparing || e.open())
    }

    pub(super) fn view(&self) -> Value {
        let state = if self.picked.is_some() { "picked" } else if self.pending() { "running" } else { "ready" };
        let mut v = json!({
            "id":self.id,"spaceId":self.space,"prompt":self.prompt,"base":self.base,
            "createdAt":self.created,"title":cap(self.prompt.lines().next().unwrap_or_default(),100),
            "entries":self.entries.iter().map(Entry::view).collect::<Vec<_>>(), "state":state,
        });
        if let Some(chat) = &self.picked { v["picked"] = json!(chat); }
        if let Some(verdict) = &self.verdict { v["verdict"] = verdict.clone(); }
        v
    }

    pub(super) fn restart(&mut self) {
        for entry in self.entries.iter_mut().filter(|e| e.open()) {
            entry.recovering = true;
            entry.start = None;
        }
        if let Some(v) = &mut self.verdict && v["state"] == "running" {
            v["state"] = json!("failed");
            v["error"] = json!("The review was interrupted. You can run it again.");
        }
    }

    pub(super) fn awaiting_pick(&self, chat: &str) -> bool {
        self.picked.is_none() && self.entries.iter().any(|entry| entry.chat == chat)
    }

    pub(super) fn tracks(&self, chat: &str) -> bool {
        self.entries.iter().any(|e| e.chat == chat && e.open())
    }

    fn entry(&mut self, chat: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.chat == chat && e.open())
    }

    pub(super) fn begin(&mut self, chat: &str) {
        if let Some(e) = self.entry(chat) {
            e.state = "working".into();
            e.closing = false;
            e.recovering = false;
            e.start.get_or_insert_with(now_ms);
            e.spent.turns += 1;
        }
    }

    pub(super) fn input(&mut self, chat: &str, open: bool) {
        if let Some(e) = self.entry(chat) {
            e.state = if open { "needsYou" } else { "working" }.into();
        }
    }

    pub(super) fn finish(&mut self, chat: &str, end: End) {
        if let Some(e) = self.entry(chat) {
            if let Some(t) = e.start.take() { e.spent.charge(t, end.cost); }
            if end.limit { e.state = "needsYou".into(); }
            else if !end.feedback {
                if end.status == DoneStatus::Completed { e.closing = true; }
                else { e.failed("The run stopped before finishing. See the chat for details."); }
            }
        }
    }

    fn available(&self) -> Result<()> {
        if self.pending() || self.picked.is_some() { return Err("Comparison is not ready.".into()) }
        if self.verdict.as_ref().is_some_and(|v| v["state"] == "running") {
            return Err("Review is still running.".into());
        }
        Ok(())
    }

    // Labels and ordering are independent of the order selected in the UI.
    fn candidates(&self) -> BTreeMap<String,String> {
        let mut chats: Vec<_> = self.entries.iter().filter(|e| e.state == "done").map(|e| e.chat.clone()).collect();
        chats.sort();
        ["A","B","C","D"].into_iter().map(str::to_owned).zip(chats).collect()
    }

    fn blind(&self, text: &str) -> String {
        let mut names: Vec<_> = self.entries.iter().flat_map(|e| {
            [e.target["model"].as_str(), e.target["harness"].as_str(), Some(e.chat.as_str())]
        }).flatten().chain(["claude","codex","openai","anthropic","gemini"]).collect();
        names.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let mut out = text.to_owned();
        for name in names {
            let lower = out.to_ascii_lowercase();
            let mut start = 0;
            let mut masked = String::new();
            for (i,_) in lower.match_indices(&name.to_ascii_lowercase()) {
                masked.push_str(&out[start..i]);
                masked.push_str("[hidden]");
                start = i + name.len();
            }
            if start != 0 {
                masked.push_str(&out[start..]);
                out = masked;
            }
        }
        out
    }

    fn verdict(&self, reply: &str) -> Result<Value> {
        let ids = self.candidates();
        let data: Value = serde_json::from_str(reply).map_err(|_| "Invalid review result.")?;
        let best = ids.get(required(&data,"best")?).ok_or("Unknown winner.")?;
        let mut remaining = ids.clone();
        let mut reasons = Vec::new();
        for reason in data["reasons"].as_array().ok_or("Missing reasons.")? {
            let id = remaining.remove(required(reason,"candidate")?).ok_or("Invalid candidate.")?;
            reasons.push(json!({"chatId":id,"good":required(reason,"good")?,"bad":required(reason,"bad")?}));
        }
        if !remaining.is_empty() { return Err("Reviewer skipped a candidate.".into()) }
        Ok(json!({"state":"done","best":best,"reasons":reasons}))
    }
}

impl Goals {
    pub(crate) fn other_candidates(&self, chat: &str) -> Vec<String> {
        let data = self.lock();
        let Some(row) = data.comparisons.values().find(|r| r.entries.iter().any(|e| e.chat == chat))
            else { return Vec::new() };
        row.entries.iter().filter(|e| e.chat != chat).map(|e| e.chat.clone()).collect()
    }

    fn comparison(&self, id: &str) -> Result<Comparison> {
        self.lock().comparisons.get(id).cloned().ok_or("Unknown comparison.".into())
    }

    fn change<T>(&self, id: &str, f: impl FnOnce(&mut Comparison) -> Result<T>) -> Result<T> {
        self.update(|d| f(d.comparisons.get_mut(id).ok_or("Unknown comparison.")?))
    }
}

impl Service {
    async fn start_comparison(&self, p: &Value) -> Result<Value> {
        let space = required(p,"spaceId")?;
        let project = self.workspace.space(space).map_err(|e| e.to_string())?.ok_or("Unknown project.")?;
        if project.device_id != self.workspace.device_id() { return Err("Project is on another device.".into()) }
        let prompt = required(p,"prompt")?.to_owned();
        let models = p["entries"].as_array().filter(|a| (2..=4).contains(&a.len()))
            .ok_or("Choose two to four models.")?;
        let entries = models.iter().map(Entry::new).collect::<Result<Vec<_>>>()?;
        let access = parse::<Option<AccessMode>>(&p["access"])?.unwrap_or_default();
        let attachments: Option<Vec<String>> = parse(&p["attachments"])?;
        let branch = p["base"].as_str().filter(|s| !s.is_empty()).unwrap_or("HEAD");
        let commit = format!("{branch}^{{commit}}");
        let base = crate::pr_care::git(&project.path,&["rev-parse","--verify","--end-of-options",&commit]).await?;
        let id = new_id();
        let row = Comparison {
            id: id.clone(), space: space.into(), prompt, access, attachments: attachments.unwrap_or_default(), base: base.trim().into(),
            created: now_ms(), entries, picked: None, verdict: None,
        };
        self.goals.update(|d| { d.comparisons.insert(id.clone(),row); Ok(()) })?;
        Ok(json!({"id":id}))
    }

    fn launch(&self, row: &Comparison, entry: &Entry) -> Result<()> {
        let project = self.workspace.space(&row.space).map_err(|e| e.to_string())?.ok_or("Unknown project.")?;
        if project.device_id != self.workspace.device_id() { return Err("Project is on another device.".into()) }
        let harness = parse(&entry.target["harness"])?;
        let access = self.sessions.comparison_access(harness, row.access)?;
        let cfg = ChatConfig {
            harness, model: Some(required(&entry.target,"model")?.into()),
            reasoning: parse(&entry.target["reasoning"])?, model_options: Default::default(),
            sandbox: SandboxLevel::WorkspaceWrite, access, plan: false,
        };
        let chat = &entry.chat;
        if self.workspace.chat(chat).map_err(|e| e.to_string())?.is_some() {
            return Err("This candidate already has a chat and cannot be started again.".into());
        }
        // Persist the claim before any command can allocate a checkout. Only the
        // normal run command and its processed ledger own worktree creation.
        self.goals.change(&row.id, |c| {
            let e = c.entry(chat).filter(|e| !e.preparing && e.state == "starting").ok_or(CHANGED)?;
            e.preparing = true;
            Ok(())
        })?;
        self.workspace.create_chat(chat,Some(&row.space),Some(self.workspace.device_id()),Some(cfg),Some(project.path.clone()))
            .map_err(|e| e.to_string())?;
        let spec = wavex_proto::WorktreeSpec {
            repo_path: project.path, base: row.base.clone(), space_id: Some(row.space.clone()),
        };
        self.docs.queue_candidate(chat, &row.prompt, &row.attachments, spec).map_err(|e| e.to_string())
    }

    fn preparation_done(&self, entry: &Entry) -> Result<bool> {
        let chat = &entry.chat;
        let Some(command) = self.docs.candidate_command(chat)? else { return Ok(false) };
        if let Some(worker) = self.docs.preparation() {
            if !worker.envs.finished(chat)? { return Ok(false) }
            if let Some(error) = worker.actions.take_setup_handoff(&command,chat).and_then(|h| h.setup_error) {
                return Err(error);
            }
        }
        Ok(entry.state != "starting")
    }

    // Only the preparations are serialized. Once ready, agents run in parallel.
    async fn advance_start(&self, row: &Comparison) {
        let Some(entry) = row.entries.iter().find(|e| e.preparing || e.state == "starting") else { return };
        let chat = &entry.chat;
        self.sessions.wait_for_recovery(chat).await;
        let result = if entry.preparing {
            self.preparation_done(entry)
        } else {
            self.launch(row,entry).map(|_| false)
        };
        if matches!(result, Ok(false)) { return }
        let _ = self.goals.change(&row.id, |c| {
            let e = c.entries.iter_mut().find(|e| e.chat == *chat).ok_or(CHANGED)?;
            e.preparing = false;
            if let Err(why) = result { e.failed(&why); }
            Ok(())
        });
    }

    async fn diff(&self, row: &Comparison, id: &str) -> Result<CheckoutDiff> {
        if !row.entries.iter().any(|e| e.chat == id) { return Err("Not a candidate.".into()) }
        let chat = self.chat(id)?;
        if chat.space_id.as_deref() != Some(&row.space) { return Err("The project changed.".into()) }
        let (_, cwd) = self.folder(&chat).await?;
        let identity = self.repos.checkout_identity(&cwd).await.map_err(|e| e.to_string())?;
        let snapshot = crate::diff_sync::capture_diff_against(&self.repos,&identity.root,Some(&row.base))
            .await.map_err(|e| e.to_string())?;
        Ok(CheckoutDiff {
            checkout_id: identity.id, device_id: self.docs.device_id().into(),
            cwd: identity.root.to_string_lossy().to_string(), patch: snapshot.patch,
            files: snapshot.files, additions: snapshot.additions, deletions: snapshot.deletions,
            truncated: snapshot.truncated, checksum: snapshot.checksum, updated_at: chrono::Utc::now(),
        })
    }

    pub(super) async fn collect(&self, id: &str) {
        let Ok(row) = self.goals.comparison(id) else { return };
        self.advance_start(&row).await;
        for entry in row.entries.iter().filter(|e| e.open() && !e.preparing
            && e.state != "starting" && (e.closing || e.recovering)) {
            let chat = &entry.chat;
            self.sessions.wait_for_recovery(chat).await;
            if self.busy(chat) || self.sessions.pending_limit(chat) { continue }
            let messages = self.docs.open(chat).ok().and_then(|h| h.doc().read_entries().ok()).unwrap_or_default();
            let answer = messages.last().filter(|m| m.role == wavex_doc::MessageRole::Assistant);
            let summary = answer.and_then(|m| m.parts.iter().rev().find_map(|p| match p {
                wavex_doc::MessagePart::Text { text, .. } if !text.trim().is_empty() =>
                    text.trim().rsplit("\n\n").next().map(|t| cap(t,2000)),
                _ => None,
            }));
            let diff = if entry.closing || answer.is_some_and(|a| a.status == Some(wavex_doc::MessageStatus::Complete)) {
                self.diff(&row, chat).await
            } else { Err("The run was interrupted before completion.".into()) };
            let _ = self.goals.change(id, |c| {
                let e = c.entry(chat).filter(|e| e.closing || e.recovering).ok_or(CHANGED)?;
                match diff {
                    Ok(d) => {
                        e.stats = [d.additions as usize, d.deletions as usize, d.files.len()];
                        e.summary = summary;
                        e.state = "done".into();
                    }
                    Err(err) => e.failed(&err),
                }
                Ok(())
            });
        }
    }

    async fn judge(&self, row: &Comparison, by: &Value) -> Result<Value> {
        let service = crate::pr_care::Service {
            care: self.sessions.care().cloned().ok_or("Reviews unavailable.")?,
            docs: self.docs.clone(), workspace: self.workspace.clone(), sessions: self.sessions.clone(),
        };
        let mut pages = BTreeMap::new();
        for (label,chat) in row.candidates() {
            let diff = self.diff(row, &chat).await?;
            if diff.truncated { return Err("A diff is too large to compare in full.".into()) }
            let patch = row.blind(&diff.patch);
            pages.insert(label.clone(), format!("\nCandidate {label}\n{patch}\n"));
        }
        let reply = service.blind_review(by, &row.blind(&row.prompt), pages).await?;
        row.verdict(&reply)
    }

    fn pick(&self, id: &str, selected: &str, others: &str) -> Result<()> {
        if !matches!(others, "keep" | "archive") { return Err("Choose keep or archive.".into()) }
        self.goals.change(id, |row| {
            row.available()?;
            if !row.entries.iter().any(|e| e.chat == selected && e.state == "done") {
                return Err("Choose a completed chat.".into());
            }
            self.chat(selected)?;
            if others == "archive" {
                for e in row.entries.iter().filter(|e| e.chat != selected) {
                    if self.workspace.chat(&e.chat).map_err(|e| e.to_string())?.is_some() {
                        self.workspace.set_chat_archived(&e.chat,true).map_err(|e| e.to_string())?;
                    }
                }
            }
            row.picked = Some(selected.into());
            Ok(())
        })
    }

    pub(super) async fn comparison(&self, method: &str, p: Value) -> Result<RpcReply> {
        use methods::*;
        let value = match method {
            START_COMPARISON => self.start_comparison(&p).await?,
            LIST_COMPARISONS => {
                let d = self.goals.lock();
                let mut rows: Vec<_> = d.comparisons.values()
                    .filter(|r| p["spaceId"].as_str().is_none_or(|s| r.space == s)).collect();
                rows.sort_by_key(|r| std::cmp::Reverse(r.created));
                Value::Array(rows.into_iter().map(Comparison::view).collect())
            }
            WATCH_COMPARISON => return Ok(self.goals.watch(required(&p,"id")?.into(),true)),
            GET_COMPARISON_DIFF => {
                let row = self.goals.comparison(required(&p,"id")?)?;
                let diff = self.diff(&row,required(&p,"chatId")?).await?;
                return RpcReply::value(&diff).map_err(|e| e.to_string());
            }
            PICK_COMPARISON => {
                self.pick(required(&p,"id")?, required(&p,"chatId")?, required(&p,"others")?)?;
                json!({"ok":true})
            }
            JUDGE_COMPARISON => {
                let id = required(&p,"id")?.to_owned();
                let by = json!({"harness":required(&p,"harness")?,"model":required(&p,"model")?});
                let row = self.goals.change(&id, |c| {
                    c.available()?;
                    if c.candidates().len() < 2 { return Err("Need two completed candidates.".into()) }
                    c.verdict = Some(json!({"state":"running","by":by}));
                    Ok(c.clone())
                })?;
                let service = self.clone();
                self.docs.spawn_worker(async move {
                    let mut result = service.judge(&row,&by).await
                        .unwrap_or_else(|e| json!({"state":"failed","error":e}));
                    result["by"] = by;
                    let _ = service.goals.change(&id, |c| { c.verdict = Some(result); Ok(()) });
                });
                json!({"ok":true})
            }
            _ => return Err("Unknown comparison method.".into()),
        };
        RpcReply::value(&value).map_err(|e| e.to_string())
    }
}
