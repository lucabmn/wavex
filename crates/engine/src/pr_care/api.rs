use super::*;
use futures::StreamExt;
use wavex_rpc::{RpcReply, methods::*};

struct Demand(Care,Option<String>);

impl Drop for Demand {
    fn drop(&mut self) {
        if let Some(id) = &self.1 {
            let mut state = self.0.lock();
            if let Some(count) = state.watching.get_mut(id) {
                *count -= 1;
                if *count == 0 { state.watching.remove(id); }
            }
        }
    }
}

fn reactions(old: &Value, changes: &Value) -> Result<Value> {
    let mut next = old.clone();
    for (key,value) in changes.as_object().ok_or("Expected reactions")? {
        if !matches!(key.as_str(),"checks"|"reviews"|"conflicts")
            || !matches!(value.as_str(),Some("react"|"context"|"ignore")) {
            return Err("Invalid PR reaction".into());
        }
        next[key] = value.clone();
    }
    Ok(next)
}

impl Care {
    pub(crate) fn command(&self, id: &str, command: &mut wavex_doc::SessionCommandPayload) {
        use wavex_doc::SessionCommandPayload::*;
        let text = match command {
            Run { request, .. } => &mut request.prompt,
            Steer { prompt, .. } => prompt,
            _ => return,
        };
        if let Some(enriched) = self.input(id,text) { *text = enriched; }
    }

    fn watch(&self, id: Option<String>, target: Value, guide: bool) -> RpcReply {
        if let Some(id) = &id {
            *self.lock().watching.entry(id.clone()).or_default() += 1;
        }
        let lease = Demand(self.clone(),id);
        let state = (lease,self.changes.subscribe(),None);
        RpcReply::Stream(futures::stream::unfold(state,move |(lease,mut rx,previous)| {
            let target = target.clone();
            async move {
                loop {
                    if previous.is_some() { rx.changed().await.ok()?; }
                    rx.borrow_and_update();
                    let value = {
                        let runtime = lease.0.lock();
                        let data = &runtime.data;
                        match &lease.1 {
                            Some(id) => data.view(id),
                            None if guide => data.guide_view(&target),
                            None => Value::Array(data.reviews.iter().filter(|r| r["target"] == target).cloned().collect()),
                        }
                    };
                    if previous.as_ref() != Some(&value) {
                        return Some((value.clone(),(lease,rx,Some(value))));
                    }
                }
            }
        }).boxed())
    }

    pub(super) fn set(&self, id: &str, p: &Value) -> Result<Value> {
        self.update(|data| {
            let link = data.links.entry(id.into()).or_default();
            if let Some(mode) = p["care"].as_str() {
                if !matches!(mode,"ask"|"on"|"off") { return Err("Invalid care setting".into()) }
                if link.mode(&data.defaults) != mode {
                    link.pending.clear();
                    link.wake_id = None;
                    link.since = 0;
                    link.catch_up = mode == "on";
                    link.due = 0;
                }
                link.care = Some(mode.into());
            }
            if !p["reactions"].is_null() {
                link.reactions = reactions(link.reactions(&data.defaults),&p["reactions"])?;
                link.pending.retain_mut(|e| {
                    let reaction = string(&link.reactions,&e.reason);
                    e.context = reaction == "context";
                    reaction != "ignore"
                });
            }
            if p["resume"] == true {
                link.wakes = 0;
                link.paused = None;
                link.due = 0;
            }
            Ok(data.view(id))
        })
    }

    pub(super) fn settings(&self, p: &Value) -> Result<Value> {
        self.update(|data| {
            let defaults = &mut data.defaults;
            if !p["default"].is_null() {
                if !matches!(string(p,"default"),"ask"|"always"|"off") { return Err("Invalid default".into()) }
                defaults["default"] = p["default"].clone();
            }
            if !p["wakeLimit"].is_null() {
                if !matches!(p["wakeLimit"].as_u64(),Some(1..=100)) { return Err("Wake limit must be 1-100".into()) }
                defaults["wakeLimit"] = p["wakeLimit"].clone();
            }
            if !p["reactions"].is_null() {
                defaults["reactions"] = reactions(&defaults["reactions"],&p["reactions"])?;
            }
            for l in data.links.values_mut() {
                if l.mode(defaults) != "on" {
                    l.pending.clear();
                    l.wake_id = None;
                } else if l.reactions.is_null() {
                    l.pending.retain_mut(|event| {
                        let action = string(&defaults["reactions"],&event.reason);
                        event.context = action == "context";
                        action != "ignore"
                    });
                }
            }
            Ok(defaults.clone())
        })
    }

    fn triage(&self, p: &Value) -> Result<Value> {
        let review = required(p,"reviewId")?;
        let finding = required(p,"findingId")?;
        if !matches!(string(p,"state"),"open"|"sent"|"resolved"|"irrelevant") { return Err("Invalid triage state".into()) }
        self.update(|data| {
            let row = data.reviews.iter_mut().find(|r| r["id"] == review).ok_or("No such review")?;
            let item = row["findings"].as_array_mut().and_then(|fs| fs.iter_mut().find(|f| f["id"] == finding))
                .ok_or("No such finding")?;
            item["state"] = p["state"].clone();
            item["reason"] = json!(p["reason"].as_str().map(|s| cap(s,1000)));
            Ok(row.clone())
        })
    }
}

impl Service {
    pub(crate) fn create_fix_chat(&self, chat: &str, location: &Value, path: String) -> Result<()> {
        self.workspace.create_chat(chat, location["projectId"].as_str(), Some(self.workspace.device_id()), None, Some(path))
            .map_err(|e| e.to_string())
    }

    async fn send(&self, p: &Value) -> Result<Value> {
        let id = required(p,"reviewId")?;
        let ids = p["findingIds"].as_array().filter(|ids| !ids.is_empty()).ok_or("Select findings")?;
        let (target,mut to,cwd,selected) = {
            let state = self.care.lock();
            let data = &state.data;
            let row = data.reviews.iter().find(|r| r["id"] == id).ok_or("No such review")?;
            let target = &row["target"];
            let selected: Vec<_> = row["findings"].as_array().into_iter().flatten()
                .filter(|f| ids.contains(&f["id"])).cloned().collect();
            if selected.len() != ids.len() { return Err("Unknown or duplicate finding".into()) }
            let to = p["chatId"].as_str().or(target["chatId"].as_str()).map(str::to_owned).or_else(|| data.owner(target));
            (target.clone(),to,data.locations.get(id).cloned(),selected)
        };
        let content = json!(selected).to_string();
        if content.chars().count() > 16000 { return Err("Select fewer findings for one message".into()) }
        if to.is_none() {
            let location = cwd.ok_or("Missing checkout")?;
            let cwd = location.as_str().or_else(|| location["cwd"].as_str()).ok_or("Missing path")?.to_owned();
            let repo = required(&target,"repo")?;
            if repository(&cwd).await? != repo { return Err("Repository changed".into()) }
            let (owner,name) = repo.split_once('/').ok_or("Invalid repository")?;
            let response = GitHubCli::new().graphql_request(
                "query($owner:String!,$name:String!,$number:Int!) { repository(owner:$owner,name:$name) { pullRequest(number:$number) { headRefName headRepository { nameWithOwner } } } }",
                json!({"owner":owner,"name":name,"number":target["number"]})
            ).await.map_err(|e| e.to_string())?;
            let pr = &response["data"]["repository"]["pullRequest"];
            let branch = required(pr,"headRefName")?;
            if !string(&pr["headRepository"],"nameWithOwner").eq_ignore_ascii_case(repo) {
                return Err("Choose an author chat for this fork".into());
            }
            let chat = uuid::Uuid::new_v4().to_string();
            git(&cwd,&["check-ref-format","--branch",branch]).await?;
            let reference = format!("refs/heads/{branch}");
            let trees = git(&cwd,&["worktree","list","--porcelain","-z"]).await?;
            let existing = trees.split("\0\0").find_map(|entry| {
                let mut fields = entry.split('\0');
                let path = fields.next()?.strip_prefix("worktree ")?;
                fields.any(|f| f.strip_prefix("branch ") == Some(reference.as_str())).then(|| path.to_owned())
            });
            let path = if let Some(path) = existing {
                path
            } else {
                let parent = self.care.file.parent().ok_or("Missing data directory")?.join("review-chats");
                std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
                let path = parent.join(&chat).to_string_lossy().into_owned();
                if git(&cwd,&["show-ref","--verify","--quiet",&reference]).await.is_ok() {
                    git(&cwd,&["worktree","add",&path,branch]).await?;
                } else {
                    git(&cwd,&["fetch","--no-tags","origin",&reference]).await?;
                    git(&cwd,&["worktree","add","-b",branch,&path,"FETCH_HEAD"]).await?;
                }
                path
            };
            self.create_fix_chat(&chat,&location,path)?;
            to = Some(chat);
        }
        let chat = to.ok_or("No target chat")?;
        let _guard = self.workspace.moves().background(&chat).try_read_owned().map_err(|_| "Chat is moving")?;
        if !self.docs.hosts(&chat) || self.care.reviewing(&chat) { return Err("Choose a local author chat".into()) }
        let body = format!("[Wavex review findings]\nPlease verify and fix the selected issues.\n{}",quote(&content));
        self.docs.queue_message_with_behavior(&chat,&body,vec![],true).map_err(|e| e.to_string())?;
        self.care.update(|data| {
            let row = data.reviews.iter_mut().find(|r| r["id"] == id).ok_or("No review")?;
            for f in row["findings"].as_array_mut().into_iter().flatten() {
                if ids.contains(&f["id"]) { f["state"] = json!("sent") }
            }
            Ok(json!({"chatId":chat}))
        })
    }

    pub(crate) async fn handle(&self, method: &str, p: Value) -> Result<RpcReply> {
        let care = &self.care;
        let result = match method {
            WATCH_PR_CARE | SET_PR_CARE => {
                let id = required(&p,"chatId")?;
                let _guard = self.workspace.moves().background(id).try_read_owned().map_err(|_| "Chat is moving")?;
                if !self.docs.hosts(id) || care.reviewing(id) { return Err("Expected local author chat".into()) }
                if method == WATCH_PR_CARE { return Ok(care.watch(Some(id.into()),Value::Null,false)) }
                care.set(id,&p)?
            }
            LIST_PR_CARE => {
                let chats: Vec<_> = self.workspace.read_chats().map_err(|e| e.to_string())?.into_iter()
                    .filter(|c| !c.archived && self.docs.hosts(&c.id)).collect();
                let state = care.lock();
                chats.iter().filter(|c| state.data.links.get(&c.id).is_some_and(|l| !l.pr.is_null()))
                    .map(|c| state.data.view(&c.id)).collect()
            }
            GET_PR_CARE_SETTINGS => care.lock().data.defaults.clone(),
            SET_PR_CARE_SETTINGS => care.settings(&p)?,
            WATCH_REVIEWS => return Ok(care.watch(None,reviews::target(&p)?,false)),
            WATCH_PR_GUIDE => return Ok(care.watch(None,guide::target(&p)?,true)),
            START_PR_GUIDE => self.start_guide(p)?,
            CANCEL_PR_GUIDE => {
                let target = guide::target(&p)?;
                let id = care.lock().data.guides.iter().find(|r| r["target"] == target && r["state"] == "running")
                    .map(|r| string(r,"id").to_owned()).ok_or("No running guide")?;
                self.cancel(&id).await?;
                Value::Null
            }
            START_REVIEW => self.start_review(p,false)?,
            CANCEL_REVIEW => { self.cancel(required(&p,"id")?).await?; Value::Null }
            TRIAGE_FINDING => care.triage(&p)?,
            SEND_FINDINGS => self.send(&p).await?,
            GET_REVIEW_SETTINGS | SET_REVIEW_SETTINGS => {
                let project = required(&p,"projectId")?;
                if method == GET_REVIEW_SETTINGS {
                    care.lock().data.projects.get(project).cloned().unwrap_or_else(reviews::project_defaults)
                } else {
                    care.update(|data| {
                        let settings = data.projects.entry(project.into()).or_insert_with(reviews::project_defaults);
                        for k in ["auto","harness","model","reasoning","instructions"] {
                            if let Some(v) = p.get(k) { settings[k] = v.clone() }
                        }
                        if !matches!(string(settings,"auto"),"off"|"once"|"everyPush")
                            || string(settings,"instructions").len() > 4000 { return Err("Invalid review settings".into()) }
                        reviews::config(settings)?;
                        Ok(settings.clone())
                    })?
                }
            }
            _ => return Err("Unknown PR method".into()),
        };
        RpcReply::value(&result).map_err(|e| e.to_string())
    }
}
