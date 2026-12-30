use super::*;
use crate::source_control::ChangeRequestError;

// One connection per repository batch. Never interpolate branch names into the query.
const FIELDS: &str = r#"
    id __typename author { ... on User { id } login } number title url state isDraft headRefName baseRefName headRefOid baseRefOid
    headRepository { nameWithOwner } authorAssociation viewerDidAuthor createdAt
    mergeStateStatus mergeable reviewDecision
    comments(last:30) { pageInfo { startCursor hasPreviousPage } nodes { ...comment } }
    reviews(last:20) { pageInfo { startCursor hasPreviousPage } nodes { id body state submittedAt authorAssociation viewerDidAuthor author { ... on User { id } login __typename } } }
    reviewThreads(last:40) { pageInfo { startCursor hasPreviousPage } nodes { id __typename isResolved comments(last:5) { pageInfo { startCursor hasPreviousPage } nodes {
        id body createdAt path line authorAssociation viewerDidAuthor author { ... on User { id } login __typename }
    } } } }
    commits(last:1) { nodes { commit { oid statusCheckRollup { state contexts(first:100) { nodes {
        ... on CheckRun { name status conclusion detailsUrl }
        ... on StatusContext { context state }
    } } } } } }
"#;
const COMMENT: &str = "fragment comment on IssueComment { id body createdAt authorAssociation viewerDidAuthor author { ... on User { id } login __typename } }";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Selector {
    Number(u64),
    Branch(String),
}

async fn batch(gh: &GitHubCli, repo: &str, queries: &[Selector]) -> std::result::Result<Value,ChangeRequestError> {
    let mut vars = json!({});
    let mut types = String::new();
    let mut fields = String::new();
    for (i,key) in queries.iter().enumerate() {
        match key {
            Selector::Number(n) => fields.push_str(&format!("p{i}:pullRequest(number:{n}) {{ ...pr }} ")),
            Selector::Branch(b) => {
                types.push_str(&format!(",$b{i}:String!"));
                vars[format!("b{i}")] = json!(b);
                fields.push_str(&format!("p{i}:pullRequests(first:5,states:[OPEN],headRefName:$b{i},orderBy:{{field:CREATED_AT,direction:DESC}}) {{ nodes {{ ...pr }} }} "));
            }
        }
    }
    query_repository(gh, repo, &fields, &format!("fragment pr on PullRequest {{ {FIELDS} }}"), &types, vars).await
}

pub(crate) async fn query_repository(gh: &GitHubCli, repo: &str, fields: &str, fragments: &str, types: &str, mut vars: Value)
    -> std::result::Result<Value,ChangeRequestError>
{
    let (owner,name) = repo.split_once('/').ok_or(ChangeRequestError::UnsupportedRepository)?;
    vars["owner"] = json!(owner);
    vars["name"] = json!(name);
    let query = format!("query($owner:String!,$name:String!{types}) {{ repository(owner:$owner,name:$name) {{ {fields} }} }} {fragments} {COMMENT}");
    let mut root = gh.poll_request(&query,vars).await?["data"]["repository"].clone();
    if root.is_object() {
        if pages::expand(gh,&mut root).await? {
            root["incomplete"] = json!(true);
            if let Some(fields) = root.as_object_mut() {
                for (key,pr) in fields {
                    if !key.starts_with('p') || !pr.is_object() { continue }
                    if let Some(nodes) = pr["nodes"].as_array_mut() {
                        for node in nodes { node["incomplete"] = json!(true); }
                    } else { pr["incomplete"] = json!(true); }
                }
            }
        }
        let writers = permissions(gh,repo).await?;
        annotate(&mut root,writers.as_ref());
    }
    Ok(root)
}

#[path="pages.rs"]
mod pages;

type Writers = HashMap<String,bool>;
// Whoever stands beyond the last page read counts as unable to write.
const PAGES: usize = 20;

async fn permissions(gh:&GitHubCli, repo:&str) -> std::result::Result<Option<Writers>,ChangeRequestError> {
    type Cache = Mutex<HashMap<String,(std::time::Instant,Option<Writers>)>>;
    static CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Default::default);
    let key = repo.to_ascii_lowercase();
    if let Some((_,rights)) = CACHE.lock().unwrap().get(&key).filter(|(t,_)| t.elapsed().as_secs()<600) {
        return Ok(rights.clone());
    }
    let (owner,name) = repo.split_once('/').ok_or(ChangeRequestError::UnsupportedRepository)?;
    let mut cursor = Value::Null;
    let mut rights = None;
    for page_index in 0..PAGES {
        let page = gh.poll_collaborators("query($owner:String!,$name:String!,$cursor:String) {
            repository(owner:$owner,name:$name) { collaborators(first:100,after:$cursor) {
            edges { permission node { id } } pageInfo { endCursor hasNextPage } } } }",
            json!({"owner":owner,"name":name,"cursor":cursor})).await
            .map_err(|_| ChangeRequestError::RateLimited)?;
        let Some(page) = page else {
            if page_index == 0 { break }
            return Err(ChangeRequestError::RateLimited);
        };
        let list = &page["data"]["repository"]["collaborators"];
        let edges = list["edges"].as_array().ok_or(ChangeRequestError::RateLimited)?;
        let map = rights.get_or_insert_with(Writers::new);
        for edge in edges {
            let id = edge["node"]["id"].as_str().ok_or(ChangeRequestError::RateLimited)?;
            let permission = edge["permission"].as_str().ok_or(ChangeRequestError::RateLimited)?;
            map.insert(id.into(),matches!(permission,"ADMIN"|"MAINTAIN"|"WRITE"));
        }
        match list["pageInfo"]["hasNextPage"].as_bool() {
            Some(false) => break,
            Some(true) => {
                let next = string(&list["pageInfo"],"endCursor");
                if next.is_empty() { return Err(ChangeRequestError::RateLimited) }
                cursor = json!(next);
            }
            _ => return Err(ChangeRequestError::RateLimited),
        }
    }
    let mut cache = CACHE.lock().unwrap();
    cache.retain(|_,(t,_)| t.elapsed().as_secs()<600);
    cache.insert(key,(std::time::Instant::now(),rights.clone()));
    Ok(rights)
}

fn annotate(value: &mut Value, writers: Option<&Writers>) {
    match value {
        Value::Array(values) => for v in values { annotate(v,writers) },
        Value::Object(map) => {
            for v in map.values_mut() { annotate(v,writers); }
            if let Some(user) = map.get("actor").or_else(|| map.get("author"))
                && let Some(writers) = writers
            {
                let allowed = writers.get(string(user,"id")).copied().unwrap_or(false);
                map.insert("mayWrite".into(),json!(allowed));
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn incomplete_permissions_never_enable_or_cache_the_association_fallback() {
    let repo = "example/retry";
    for response in [
        json!({"errors":[{"type":"INTERNAL"}]}),
        json!({"data":{"repository":{"collaborators":{"edges":[],"pageInfo":{"hasNextPage":true}}}}}),
    ] {
        let gh = GitHubCli::for_test_response(response);
        assert!(matches!(permissions(&gh,repo).await,Err(ChangeRequestError::RateLimited)));
    }
    let gh = GitHubCli::for_test_response(json!({"data":{"repository":{"collaborators":{
        "edges":[],"pageInfo":{"hasNextPage":false}
    }}}}));
    assert!(permissions(&gh,repo).await.unwrap().unwrap().is_empty());
    let gh = GitHubCli::for_test_response(json!({"errors":[{
        "type":"FORBIDDEN","path":["repository","collaborators","edges",0,"permission"]
    }]}));
    assert!(permissions(&gh,"example/denied").await.unwrap().is_none());
}

#[test]
fn known_read_only_member_cannot_wake_even_after_rename() {
    let mut c = json!({"authorAssociation":"MEMBER","author":{"id":"a","login":"new"}});
    assert!(trusted(&c));
    annotate(&mut c,Some(&HashMap::from([("a".into(),false)])));
    assert!(!trusted(&c));
    annotate(&mut c,Some(&HashMap::from([("a".into(),true)])));
    assert!(trusted(&c));
}

pub(crate) fn nodes(v: &Value) -> impl Iterator<Item=&Value> {
    v["nodes"].as_array().into_iter().flatten()
}

pub(crate) fn timestamp(v: &Value) -> i64 {
    v.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map_or(0, |d| d.timestamp_millis())
}

pub(crate) fn trusted(v: &Value) -> bool {
    v["mayWrite"].as_bool().unwrap_or_else(|| matches!(string(v,"authorAssociation"),"OWNER"|"MEMBER"|"COLLABORATOR"))
}

fn human(v: &Value) -> bool {
    trusted(v) && v["viewerDidAuthor"] == false && person(&v["author"])
}

pub(crate) fn backoff(previous: i64, error: bool) -> i64 {
    (previous * 2).clamp(30_000, if error { 900_000 } else { 300_000 })
}

pub(crate) fn person(v: &Value) -> bool {
    let login = string(v,"login").to_ascii_lowercase();
    v["__typename"] == "User"
        && !login.is_empty() && !login.ends_with("[bot]") && !login.starts_with("wavex")
}

pub(crate) fn failed(c: &Value) -> bool {
    (c["status"] == "COMPLETED" && matches!(string(c,"conclusion"),"FAILURE"|"TIMED_OUT"|"ACTION_REQUIRED"|"STARTUP_FAILURE"))
        || matches!(string(c,"state"),"FAILURE"|"ERROR")
}

pub(crate) fn name(c: &Value) -> &str {
    c["name"].as_str().unwrap_or_else(|| string(c,"context"))
}

pub(crate) fn rollup(pr: &Value) -> &Value {
    &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
}

fn summary(repo: &str, pr: &Value) -> Value {
    let checks = rollup(pr);
    let failures: Vec<_> = nodes(&checks["contexts"]).filter(|c| failed(c)).map(name).collect();
    let state = match string(pr,"state") {
        "CLOSED" => "closed", "MERGED" => "merged", _ if pr["isDraft"] == true => "draft", _ => "open",
    };
    let status = match string(checks,"state") {
        _ if !failures.is_empty() => "failing",
        "SUCCESS" => "passing", "ERROR"|"FAILURE" => "failing", "" => "none", _ => "pending",
    };
    let merge = match string(pr,"mergeStateStatus") {
        _ if pr["mergeable"] == "CONFLICTING" => "conflicts",
        "DIRTY" => "conflicts", "CLEAN"|"HAS_HOOKS" => "clean", "BEHIND" => "behind",
        "BLOCKED"|"UNSTABLE"|"DRAFT" => "blocked", _ => "unknown",
    };
    let review = match string(pr,"reviewDecision") {
        "REVIEW_REQUIRED" => "required", "APPROVED" => "approved",
        "CHANGES_REQUESTED" => "changesRequested", _ => "none",
    };
    let unresolved = nodes(&pr["reviewThreads"]).filter(|t| t["isResolved"] == false).count();
    let ready = state == "open" && merge == "clean" && matches!(status,"none"|"passing")
        && !matches!(review,"required"|"changesRequested") && unresolved == 0;
    json!({"repo":repo,"number":pr["number"],"title":pr["title"],"url":pr["url"],"state":state,
        "headRef":pr["headRefName"],"baseRef":pr["baseRefName"],"headSha":pr["headRefOid"],
        "checks":status,"failing":failures,"merge":merge,"review":review,"unresolved":unresolved,"ready":ready})
}

fn failure_key(pr: &Value, check: &Value) -> String {
    format!("check:{}:{}",string(pr,"headRefOid"),name(check))
}

fn settled(link: &Link, pr: &Value, at: i64) -> bool {
    !nodes(&rollup(pr)["contexts"]).any(|c| c["state"] == "PENDING" || (!c["status"].is_null() && c["status"] != "COMPLETED"))
        || (link.pr["headSha"] == pr["headRefOid"] && link.first_failure.is_some_and(|t| at-t >= 120_000))
}

pub(super) fn ingest(link: &mut Link, defaults: &Value, repo: &str, pr: &Value, logs: &HashMap<String,String>, at: i64) {
    let new = summary(repo,pr);
    let changed = new != link.pr;
    let baseline = link.since == 0;
    let first = link.pr.is_null();
    let conflicts = link.pr["merge"] != "conflicts" && new["merge"] == "conflicts";
    if link.pr["headSha"] != new["headSha"] {
        link.pending.retain(|e| e.reason == "reviews");
        link.first_failure = None;
        link.auto_at = at + 30_000;
    }
    link.pr = new;
    link.paused = None;
    link.own = pr["viewerDidAuthor"] == true;
    let created = timestamp(&pr["createdAt"]);
    let end = if link.turn_end == 0 { at } else { link.turn_end };
    if link.own && link.turn_start > 0 && (link.turn_start-1000..=end+1000).contains(&created) {
        link.opened = true;
    }
    if link.closed() { link.pending.clear(); link.wake_id = None; return }
    let mut fresh = false;
    let catch_up = link.catch_up || (first && link.opened && link.mode(defaults) == "on");
    link.catch_up = false;
    let comments = nodes(&pr["comments"]).chain(nodes(&pr["reviews"])).map(|c| (c,false))
        .chain(nodes(&pr["reviewThreads"]).flat_map(|t| {
            nodes(&t["comments"]).map(move |c| (c,t["isResolved"] == false))
        }));
    for (c,unresolved) in comments {
        if !human(c) || c["state"] == "PENDING" { continue }
        let time = timestamp(&c["createdAt"]).max(timestamp(&c["submittedAt"]));
        let key = string(c,"id").to_owned();
        let unseen = link.seen.insert(key.clone());
        if !(catch_up && unresolved) && (!unseen || baseline || time < link.since) { continue }
        if link.mode(defaults) != "on" || !link.handled.insert(key) { continue }
        let body = format!("{} {} {} {}\n{}",string(&c["author"],"login"),string(c,"state"),
            string(c,"path"),c["line"],string(c,"body"));
        let body = if pr["incomplete"] == true {
            format!("Additional GitHub pages could not be included. Check the PR for remaining events.\n{body}")
        } else { body };
        link.add(defaults,"reviews",body,at);
        fresh = true;
    }
    if baseline { link.since = at }
    // A fork cannot supply CI output to an automatic turn in the base checkout.
    let safe_head = string(&pr["headRepository"],"nameWithOwner").eq_ignore_ascii_case(repo)
        && trusted(pr);
    if safe_head && ((conflicts && !baseline) || (catch_up && link.pr["merge"] == "conflicts")) {
        link.add(defaults,"conflicts","The PR has merge conflicts.".into(),at);
    }
    let complete = settled(link,pr,at);
    let mut waiting = false;
    if safe_head && pr["commits"]["nodes"][0]["commit"]["oid"] == pr["headRefOid"] {
        for c in nodes(&rollup(pr)["contexts"]).filter(|c| failed(c)) {
            let key = failure_key(pr,c);
            if link.handled.contains(&key) { continue }
            if catch_up { link.seen.remove(&key); }
            if link.seen.contains(&key) { continue }
            if !complete && (!baseline || catch_up) {
                waiting = true;
                link.first_failure.get_or_insert(at);
                continue;
            }
            if (!baseline || catch_up) && link.mode(defaults) == "on" {
                link.handled.insert(key.clone());
                let tail = logs.get(&key).map(String::as_str).unwrap_or_default();
                link.add(defaults,"checks",format!("{} failed\n{tail}",name(c)),at);
                fresh = true;
            }
            link.seen.insert(key);
        }
    }
    if !waiting { link.first_failure = None }
    link.interval = if changed || fresh || waiting || link.pr["checks"] == "pending" {
        20_000
    } else { (link.interval*2).clamp(30_000,300_000) };
    link.due = at + link.interval;
}

async fn logs(gh: &GitHubCli, repo: &str, pr: &Value, link: &Link) -> HashMap<String,String> {
    let mut logs = HashMap::new();
    if (link.since == 0 && !link.catch_up) || !trusted(pr) || !settled(link,pr,now())
        || !string(&pr["headRepository"],"nameWithOwner").eq_ignore_ascii_case(repo)
    {
        return logs;
    }
    let mut attempts = 0;
    let started = std::time::Instant::now();
    for c in nodes(&rollup(pr)["contexts"]).filter(|c| failed(c)) {
        let key = failure_key(pr,c);
        if link.handled.contains(&key) || (!link.catch_up && link.seen.contains(&key)) { continue }
        let url = string(c,"detailsUrl").to_ascii_lowercase();
        let Some(rest) = url.strip_prefix(&format!("https://github.com/{repo}/actions/runs/")) else { continue };
        let Some(id) = rest.split("/job/").nth(1).and_then(|s| s.split('?').next()?.parse::<u64>().ok()) else { continue };
        if attempts >= 4 || gh.polling_paused() { break }
        attempts += 1;
        let Some(left) = Duration::from_secs(8).checked_sub(started.elapsed()) else { break };
        if let Ok(Some(tail)) = tokio::time::timeout(left,gh.job_tail(repo,id)).await { logs.insert(key,tail); }
    }
    logs
}

pub(super) const LOOKUPS_PER_TICK: usize = 8;

pub(super) fn discover_auto(last_active: i64, at: i64, budget: &mut usize) -> bool {
    if last_active < at - 7 * 86_400_000 || *budget == 0 { return false }
    *budget -= 1;
    true
}

impl Care {
    pub(super) fn prune_links(&self, chats: &[Chat]) {
        if chats.is_empty() { return }
        let live: BTreeSet<_> = chats.iter().filter(|c| !c.archived).map(|c| c.id.as_str()).collect();
        if self.lock().data.links.keys().any(|id| !live.contains(id.as_str())) {
            let _ = self.update(|data| {
                data.links.retain(|id,_| live.contains(id.as_str()));
                Ok(())
            });
        }
    }
}

pub(super) fn same_checkout(link: &Link, repo: &str, branch: &str) -> bool {
    !branch.is_empty() && link.pr["headRef"] == branch && string(&link.pr,"repo").eq_ignore_ascii_case(repo)
}

pub(super) fn confirm(link: &mut Link, snapshot: &Value) {
    if !link.pr.is_null() && (link.pr["repo"] != snapshot["repo"] || link.pr["number"] != snapshot["number"]) {
        *link = Link {
            catch_up:link.care.as_deref()==Some("on"), care:link.care.take(), reactions:link.reactions.take(),
            pushed:link.pushed, created:link.created, turn_start:link.turn_start, turn_end:link.turn_end,
            ..Default::default()
        };
    }
    link.recheck = false;
}

impl Service {
    async fn lookup(&self, chat: &Chat, link: &Link) -> Result<(String,Selector)> {
        if !link.recheck && let Some(n) = link.pr["number"].as_u64() {
            return Ok((string(&link.pr,"repo").into(),Selector::Number(n)));
        }
        let cwd = chat.cwd.as_deref().ok_or("Missing checkout")?;
        let repo = repository(cwd).await?;
        let mut branch = chat.source_context.as_ref().map(|s| s.branch.clone()).or_else(|| chat.branch.clone()).unwrap_or_default();
        if link.recheck || branch.is_empty() || link.pushed.max(link.created) > link.since {
            branch = git(cwd,&["branch","--show-current"]).await?;
        }
        if branch.is_empty() { return Err("Detached checkout".into()) }
        Ok((repo,Selector::Branch(branch)))
    }

    fn delay(&self, id: &str, why: Option<&str>) {
        let Ok(_guard) = self.workspace.moves().background(id).try_read_owned() else { return };
        if !self.docs.hosts(id) { return }
        let _ = self.care.update(|data| {
            let l = data.links.entry(id.into()).or_default();
            l.paused = why.map(str::to_owned);
            l.interval = backoff(l.interval, why.is_some());
            l.due = now()+l.interval;
            Ok(())
        });
    }

    pub(super) async fn dispatch_ready(&self) {
        let ids = {
            let state = self.care.lock();
            let data = &state.data;
            data.links.iter().filter_map(|(id,l)| {
                let ready = !l.closed() && !l.recheck && l.paused.is_none() && !l.pr.is_null()
                    && (l.pending.iter().any(|e| !e.context && now()-e.at >= 12_000)
                        || data.projects.get(&l.project).is_some_and(|p| p["auto"] != "off") && l.own && now() >= l.auto_at);
                (ready && !state.waking.contains(id) && data.owner(&l.pr).as_ref() == Some(id))
                    .then(|| (id.clone(),l.clone()))
            }).collect::<Vec<_>>()
        };
        for (id,link) in ids {
            let Ok(Some(chat)) = self.workspace.chat(&id) else { continue };
            if chat.archived || !self.docs.hosts(&id) || self.docs.preparing(&id) || chat.device_id != self.workspace.device_id() || chat.child_kind.is_some()
                || chat.member_id.is_some() || chat.agent_id.is_some() { continue }
            if link.own && now() >= link.auto_at { self.auto_review(&chat,&link).await }
            if chat.sleep.is_some() || !self.care.wants_wake(&id)
                || self.sessions.pending_limit(&id) || self.sessions.settling(&id) || self.sessions.turn_in_flight(&id) { continue }
            {
                let mut state = self.care.lock();
                if state.waking.len() >= 4 || !state.waking.insert(id.clone()) { continue }
            }
            let worker = self.clone();
            self.docs.spawn_worker(async move {
                let cwd = chat.cwd.as_deref().unwrap_or("");
                let checkout = tokio::time::timeout(Duration::from_secs(8),async {
                    let repo = repository(cwd).await?;
                    let branch = git(cwd,&["branch","--show-current"]).await?;
                    Ok::<_,String>((repo,branch))
                }).await;
                if let Ok(Ok((repo,branch))) = checkout {
                    if same_checkout(&link,&repo,&branch) {
                        worker.wake(&id,&link.pr).await;
                    } else {
                        let _ = worker.care.update(|data| {
                            if let Some(l) = data.links.get_mut(&id) && l.pr == link.pr {
                                l.recheck = true;
                                l.due = 0;
                                l.paused = Some("checkoutChanged".into());
                            }
                            Ok(())
                        });
                    }
                }
                else {
                    worker.delay(&id,Some("checkoutUnavailable"));
                }
                worker.care.lock().waking.remove(&id);
            });
        }
    }

    pub(super) async fn tick(&self, gh: &GitHubCli) {
        {
            let state = self.care.lock();
            if state.watching.is_empty() && state.data.links.is_empty()
                && state.data.projects.values().all(|v| v["auto"] == "off") { return }
        }
        if gh.polling_paused() { return }
        let at = now();
        let mut groups = BTreeMap::<String,BTreeMap<Selector,Vec<Chat>>>::new();
        let Ok(mut chats) = self.workspace.read_chats() else { return };
        self.care.prune_links(&chats);
        let mut budget = LOOKUPS_PER_TICK;
        {
            let state = self.care.lock();
            chats.sort_by_key(|chat| state.data.links.get(&chat.id).map_or(0, |l| l.due));
        }
        for chat in chats {
            let id = &chat.id;
            if chat.archived || !self.docs.hosts(id) || self.docs.preparing(id) || chat.device_id != self.workspace.device_id() || chat.child_kind.is_some()
                || chat.member_id.is_some() || chat.agent_id.is_some() { continue }
            let (link,auto,watching,enabled,_owner) = {
                let state = self.care.lock();
                let data = &state.data;
                let watching = state.watching.contains_key(id);
                let auto = chat.space_id.as_ref().and_then(|p| data.projects.get(p))
                    .is_some_and(|v| matches!(string(v,"auto"),"once"|"everyPush"));
                if !watching && !auto && !data.links.contains_key(id) { continue }
                let l = data.links.get(id).cloned().unwrap_or_default();
                let owner = data.owner(&l.pr).as_ref() == Some(id);
                let enabled = l.mode(&data.defaults) == "on";
                (l,auto,watching,enabled,owner)
            };
            if link.closed() && !link.recheck { continue }
            let fresh = link.due > at && link.due-at <= 900_000;
            let pushed = (link.recheck || link.pr.is_null()) && link.pushed.max(link.created) > at-180_000;
            if fresh { continue }
            if !watching && !enabled && !pushed {
                if !auto { continue }
                let active = chat.last_message_at.unwrap_or(chat.created_at).timestamp_millis();
                if link.pr.is_null() && !discover_auto(active,at,&mut budget) { continue }
            }
            match self.lookup(&chat,&link).await {
                Ok((repo,key)) => groups.entry(repo).or_default().entry(key).or_default().push(chat),
                Err(_) => self.delay(id,None),
            }
        }
        let mut log_budget = Duration::from_secs(8);
        for (repo,mut group) in groups {
            if gh.polling_paused() { return }
            if group.keys().any(|key| matches!(key,Selector::Branch(_))) {
                let cached = self.care.lock().indexes.get(&repo).cloned().unwrap_or_default();
                if let Some((etag,mut heads)) = gh.open_heads(&repo,&cached.0).await {
                    if etag == cached.0 { heads = cached.1; }
                    group.retain(|key,chats| {
                        if let Selector::Branch(b) = key && !heads.contains(b) {
                            for chat in chats { self.delay(&chat.id,None) }
                            return false;
                        }
                        true
                    });
                    self.care.lock().indexes.insert(repo.clone(),(etag,heads));
                }
            }
            for keys in group.keys().cloned().collect::<Vec<_>>().chunks(6) {
                let result = batch(gh,&repo,keys).await;
                if matches!(result,Err(ChangeRequestError::RateLimited)) { return }
                for (i,key) in keys.iter().enumerate() {
                    let chats = &group[key];
                    let responses = match &result {
                        Ok(v) => v,
                        Err(err) => {
                            let pause = if matches!(err,ChangeRequestError::Authentication) { "signedOut" } else { "offline" };
                            for chat in chats { self.delay(&chat.id,Some(pause)) }
                            continue;
                        }
                    };
                    let root = &responses[format!("p{i}")];
                    let pr = match key {
                        Selector::Number(_) => root,
                        Selector::Branch(_) => nodes(root).find(|p| string(&p["headRepository"],"nameWithOwner").eq_ignore_ascii_case(&repo)).unwrap_or(&Value::Null),
                    };
                    if pr["number"].as_u64().is_none() {
                        for chat in chats { self.delay(&chat.id,None) }
                        continue;
                    }
                    let snapshot = summary(&repo,pr);
                    let previous = {
                        let state = self.care.lock();
                        state.data.owner(&snapshot).and_then(|id| state.data.links.get(&id).cloned())
                    };
                    let start = std::time::Instant::now();
                    let tails = if log_budget.is_zero() { HashMap::new() } else {
                        tokio::time::timeout(log_budget,async { match &previous {
                        Some(l) => logs(gh,&repo,pr,l).await,
                        None if chats.iter().any(|chat| {
                            let state = self.care.lock();
                            state.data.links.get(&chat.id).is_some_and(|l| l.catch_up
                                || (l.turn_start > 0 && state.data.defaults["default"] == "always"))
                        }) => logs(gh,&repo,pr,&Link { catch_up:true, ..Default::default() }).await,
                        None => HashMap::new(),
                        }}).await.unwrap_or_default()
                    };
                    log_budget = log_budget.saturating_sub(start.elapsed());
                    // A GitHub request can finish after the author chat has moved.
                    let live: Vec<_> = chats.iter().filter_map(|chat| {
                        let guard = self.workspace.moves().background(&chat.id).try_read_owned().ok()?;
                        self.docs.hosts(&chat.id).then_some((chat, guard))
                    }).collect();
                    if live.is_empty() { continue }
                    let _ = self.care.update(|data| {
                        for (chat, _) in &live {
                            let l = data.links.entry(chat.id.clone()).or_default();
                            if matches!(key,Selector::Branch(_)) && l.created.max(l.pushed) <= at {
                                confirm(l,&snapshot);
                            }
                            l.project = chat.space_id.clone().unwrap_or_default();
                            l.cwd = chat.cwd.clone().unwrap_or_default();
                        }
                        // Advance every linked chat's cursor together, even when only
                        // one has a viewer. A later ownership change cannot replay it.
                        for (id,l) in &mut data.links {
                            if (l.pr["repo"] == snapshot["repo"] && l.pr["number"] == snapshot["number"])
                                || (matches!(key,Selector::Branch(_)) && l.pr.is_null()
                                    && l.created.max(l.pushed) <= at
                                    && chats.iter().any(|chat| chat.id == *id)) {
                                ingest(l,&data.defaults,&repo,pr,&tails,now());
                            }
                        }
                        let owner = data.owner(&snapshot);
                        for (id,l) in &mut data.links {
                            if l.pr["repo"] == snapshot["repo"] && l.pr["number"] == snapshot["number"]
                                && Some(id) != owner.as_ref() {
                                l.pending.clear();
                                l.wake_id = None;
                            }
                        }
                        Ok(())
                    });
                }
            }
        }
    }

    async fn wake(&self, id: &str, expected: &Value) {
        let Ok(_guard) = self.workspace.moves().background(id).try_read_owned() else { return };
        if !self.docs.hosts(id) || self.docs.preparing(id) { return }
        let generation = self.docs.rewinds().generation(id);
        let at = now();
        let claim = |data: &mut Data| {
            let l = data.links.get_mut(id).ok_or("No link")?;
            if l.recheck || l.pr != *expected || l.mode(&data.defaults) != "on" || l.reason(&data.defaults).is_some() {
                return Err("Paused".into());
            }
            let message = l.claim();
            let first = l.pending.iter().find(|e| !e.context && l.wake_events.contains(&e.id)).ok_or("Empty")?;
            if at - first.at < 12_000 { return Err("Settling".into()) }
            let reason = first.reason.clone();
            let body = l.message(false).ok_or("Empty")?;
            Ok((message,body,reason))
        };
        let existing = self.care.lock().data.links.get(id).is_some_and(Link::claimed);
        let order = if existing { claim(&mut self.care.lock().data) } else { self.care.update(claim) };
        let Ok((message,body,reason)) = order else { return };
        if matches!(self.docs.deliver_wake(id,&message,&body,generation).await,Ok(true))
            && self.docs.open(id).is_ok_and(|handle| handle.saved_receipt(&message))
        {
            let _ = self.care.update(|data| {
                let l = data.links.get_mut(id).ok_or("No link")?;
                if l.acknowledge(&message) {
                    l.wakes += 1;
                    l.last = json!({"at":at,"reason":reason});
                }
                Ok(())
            });
        }
    }
}
