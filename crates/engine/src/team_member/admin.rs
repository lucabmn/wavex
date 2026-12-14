//! What an admin of the team, or who keeps one of its agents, changes.
//!
//! None of it goes through the member's sync: a member's view queues only a
//! member's writes. Each change is made in the view with nothing queued
//! (`RegistryDoc::unqueued`), sent over HTTPS to the team's registry, where
//! the edge asks what the caller is each time, and shows here once the room
//! sends it back like anyone's. A refusal is the edge's word and leaves
//! nothing behind.

use chrono::Utc;
use serde_json::{Value, json};
use wavex_doc::{PendingBatch, RegistryDoc};
use wavex_proto::team::{self, GrantLevel};
use wavex_proto::{AddedTeamDevice, Agent, AgentGroup, Device, TeamDeviceRecord, TeamMemberInfo, TeamRole};
use wavex_sync::registry::guest::{team_base, team_registry_path};

use super::{TeamError, TeamMember, TeamResult, encode, lock, said};
use crate::team_device::MEMBER_HARNESSES;

/// How many ids are tried for a new device before giving up.
const NEW_DEVICE_TRIES: usize = 4;

/// What one of the team's devices is asked through the edge: what it says
/// of itself, which a team admin reads to set an agent up there and to see
/// that the device is well (the edge's `ASKED_METHODS`, and what the
/// device answers another device, `crate::rpc::peer_gate`).
pub const ASKED_OF_A_TEAM_DEVICE: [&str; 4] = [
    wavex_rpc::methods::LIST_HARNESSES,
    wavex_rpc::methods::LIST_MODELS,
    wavex_rpc::methods::DEVICE_STATS,
    wavex_rpc::methods::UPDATE_STATUS,
];
const NOT_ASKED: &str = "isn't asked of a team's device: it is asked which harnesses and models it has \
                         (ListHarnesses, ListModels), how it is doing (DeviceStats) and which Wavex it runs (UpdateStatus)";
pub(crate) const DEVICE_OFFLINE: &str = "The team's device isn't connected right now, so it can't be asked. Try again once it is online";
pub(crate) const DEVICE_TIMEOUT: &str = "The team's device didn't answer in time. Try again in a moment";

fn devices_path(org_id: &str, device_id: Option<&str>) -> String {
    match device_id {
        Some(device) => format!("{}/devices/{}", team_base(org_id), encode(device)),
        None => format!("{}/devices", team_base(org_id)),
    }
}

fn members_path(org_id: &str) -> String {
    format!("/auth/orgs/{}/members", encode(org_id))
}

/// What a route for admins answered that wasn't a success.
fn refusal(what: &str, status: u16, body: &str) -> TeamError {
    let (_, words) = said(what, status, body);
    match status {
        401 => TeamError::SignedOut,
        403 | 400 | 404 | 409 | 413 => TeamError::Rejected(words),
        _ => TeamError::Unreached(words),
    }
}

impl TeamMember {
    /// Asks what the person is in the team: the list of its devices is an
    /// admin's alone to read, so its answer says. Kept as it was when the
    /// edge can't be reached.
    pub(crate) async fn probe_role(&self) {
        if lock(&self.inner.seat).left.is_some() {
            return;
        }
        let path = devices_path(&self.inner.org_id, None);
        let answer = self.inner.edge.call(reqwest::Method::GET, path, None).await;
        let (role, records) = match answer {
            Ok((status, body)) if (200..300).contains(&status) => {
                let value: Value = serde_json::from_str(&body).unwrap_or_default();
                let records: Vec<TeamDeviceRecord> =
                    serde_json::from_value(value["devices"].clone()).unwrap_or_default();
                (TeamRole::Admin, records)
            }
            Ok((403 | 404, _)) => (TeamRole::Member, Vec::new()),
            Ok((status, _)) => {
                tracing::debug!(org = %self.inner.org_id, status, "team role not read");
                return;
            }
            Err(error) => {
                tracing::debug!(org = %self.inner.org_id, ?error, "team role not reached");
                return;
            }
        };
        {
            let mut seat = lock(&self.inner.seat);
            seat.role = role;
            seat.device_records = records;
        }
        self.refresh_view();
    }

    /// Sends what `write` changes to the team's registry over HTTPS. The
    /// view itself is not written: it shows the change when the room does.
    async fn change<T>(&self, write: impl FnOnce(&mut RegistryDoc) -> TeamResult<T>) -> TeamResult<T> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        let (result, batches) = lock(&self.inner.doc).unqueued(write);
        let value = result?;
        for batch in &batches {
            self.push(batch).await?;
        }
        self.asked_again();
        Ok(value)
    }

    async fn push(&self, batch: &PendingBatch) -> TeamResult<()> {
        let path =
            format!("{}?device={}", team_registry_path(&self.inner.org_id, "push"), encode(&self.inner.device_id));
        let body = json!({ "batch": batch.batch, "ops": batch.ops }).to_string();
        let (status, body) = self.inner.edge.call(reqwest::Method::POST, path, Some(body)).await?;
        if !(200..300).contains(&status) {
            return Err(refusal("registry push", status, &body));
        }
        let ack: Value = serde_json::from_str(&body).unwrap_or_default();
        match ack["rejected"].as_array().and_then(|rejected| rejected.first()) {
            Some(first) => Err(TeamError::Rejected(
                first["error"].as_str().unwrap_or("the team's registry refused the change").to_owned(),
            )),
            None => Ok(()),
        }
    }

    /// Has the registry read again now: joined, its room is asked; not yet
    /// joined (nothing was granted so far), the next look is now.
    fn asked_again(&self) {
        self.inner.recheck.notify_one();
        if let Some(registry) = self.registry() {
            registry.client().nudge();
        }
    }

    /// Waits a moment for the view to show what was just changed.
    async fn shown(&self, seen: impl Fn(&RegistryDoc) -> bool) {
        let deadline = tokio::time::Instant::now() + self.inner.pace.shown_wait;
        while tokio::time::Instant::now() < deadline {
            if seen(&lock(&self.inner.doc)) {
                self.refresh_view();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }

    /// Makes one of the team's agents, or changes it: `patch` names the
    /// fields to change, `null` clearing one, as for a person's own agent.
    /// A new agent needs one of the team's devices as its home
    /// (`homeDeviceId`). Moving it changes where new chats run. No
    /// main chat is made: each member has chats of their own with it.
    pub async fn save_agent(&self, agent_id: &str, patch: &Value) -> TeamResult<Agent> {
        let (current, devices) = {
            let doc = lock(&self.inner.doc);
            (doc.agent(agent_id), doc.read_devices().unwrap_or_default())
        };
        let asked = patch.get("homeDeviceId").and_then(Value::as_str);
        let moved = current.as_ref().is_some_and(|current| asked.is_some_and(|home| home != current.home_device_id));
        let home = match &current {
            Some(current) if !moved => current.home_device_id.clone(),
            _ => {
                let home = asked.unwrap_or_default();
                self.team_home(home, &devices, current.is_some())?;
                home.to_owned()
            }
        };
        let mut agent = wavex_proto::patched_agent(current.as_ref(), agent_id, patch, &home, Utc::now())
            .map_err(|error| TeamError::Invalid(error.message().to_owned()))?;
        if let Some(config) = &agent.config {
            MEMBER_HARNESSES.check(config.harness).map_err(|why| TeamError::Invalid(why.into()))?;
        }
        if moved {
            // A new chat runs where the agent now lives; the chats it has
            // keep the device they were started on (`agentHost` at the edge).
            agent.run_device_id = None;
        }
        let saved = self
            .change(move |doc| doc.save_agent(agent).map_err(|error| TeamError::Invalid(error.to_string())))
            .await?;
        let want = saved.clone();
        self.shown(move |doc| {
            doc.agent(&want.id)
                .is_some_and(|agent| agent.name == want.name && agent.home_device_id == want.home_device_id
                    && agent.config == want.config)
        })
        .await;
        Ok(saved)
    }

    /// Whether `home` may be where a team's agent lives, by the edge's
    /// rules: a device of the team's (`UNKEPT_DEVICE_REFUSAL`), and for who
    /// keeps an agent without being an admin one they are told of
    /// (`UNSEEN_DEVICE_REFUSAL`).
    fn team_home(&self, home: &str, devices: &[Device], moving: bool) -> TeamResult<()> {
        let state = self.state();
        let recorded = state.device_records.iter().any(|record| record.device_id == home);
        let seen = devices.iter().any(|device| device.id == home);
        if !home.starts_with(wavex_proto::TEAM_DEVICE_PREFIX) || !(recorded || seen) {
            return Err(TeamError::Invalid(if moving {
                "A team's agent lives and runs on one of the team's devices: pick one of them as its new home".into()
            } else {
                "A team's agent runs on one of the team's devices: pick one as its home".into()
            }));
        }
        if moving && state.role != TeamRole::Admin && !seen {
            return Err(TeamError::Invalid(
                "You can move an agent only to one of the team's devices you are told of".into(),
            ));
        }
        Ok(())
    }

    fn known_agent(&self, agent_id: &str) -> TeamResult<Agent> {
        lock(&self.inner.doc)
            .agent(agent_id)
            .ok_or_else(|| TeamError::NotFound("No such agent in this team".into()))
    }

    pub async fn set_agent_archived(&self, agent_id: &str, archived: bool) -> TeamResult<()> {
        self.known_agent(agent_id)?;
        let id = agent_id.to_owned();
        self.change(move |doc| Ok(doc.set_agent_archived(&id, archived))).await?;
        let id = agent_id.to_owned();
        self.shown(move |doc| doc.agent(&id).is_none_or(|agent| agent.archived == archived)).await;
        Ok(())
    }

    /// Removes an agent from the team. Its members' chats stay where they
    /// are, with no agent.
    pub async fn delete_agent(&self, agent_id: &str) -> TeamResult<()> {
        self.known_agent(agent_id)?;
        let id = agent_id.to_owned();
        self.change(move |doc| Ok(doc.delete_agent(&id))).await?;
        let id = agent_id.to_owned();
        self.shown(move |doc| doc.agent(&id).is_none()).await;
        Ok(())
    }

    pub async fn save_agent_group(&self, group_id: &str, patch: &Value) -> TeamResult<AgentGroup> {
        let current = lock(&self.inner.doc).read_agent_groups().into_iter().find(|group| group.id == group_id);
        let group = wavex_proto::patched_agent_group(current.as_ref(), group_id, patch, Utc::now())
            .map_err(|error| TeamError::Invalid(error.message().to_owned()))?;
        let saved = self
            .change(move |doc| doc.save_agent_group(group).map_err(|error| TeamError::Invalid(error.to_string())))
            .await?;
        let want = saved.clone();
        self.shown(move |doc| doc.read_agent_groups().iter().any(|group| group.id == want.id && group.name == want.name))
            .await;
        Ok(saved)
    }

    /// Removes a group. Its agents stay, in no group: the id each still
    /// names is cleared in the same change, which is why this is an admin's
    /// change over HTTPS and nothing a member's view could queue.
    pub async fn delete_agent_group(&self, group_id: &str) -> TeamResult<()> {
        let id = group_id.to_owned();
        let found = self
            .change(move |doc| {
                if !doc.delete_agent_group(&id) {
                    return Ok(false);
                }
                for mut agent in doc.read_agents() {
                    if agent.group_id.as_deref() != Some(id.as_str()) {
                        continue;
                    }
                    agent.group_id = None;
                    // One that can't be saved is left as it is: the group is
                    // gone either way, and its id reads as no group.
                    if let Err(error) = doc.save_agent(agent) {
                        tracing::warn!(%error, group = %id, "an agent's group wasn't cleared with the group");
                    }
                }
                Ok(true)
            })
            .await?;
        if !found {
            return Err(TeamError::NotFound("No such group in this team".into()));
        }
        let id = group_id.to_owned();
        self.shown(move |doc| doc.read_agent_groups().iter().all(|group| group.id != id)).await;
        Ok(())
    }

    /// Says what `member_id` (or `everyone`) may do with an agent, or with
    /// `None` takes back what they were given.
    pub async fn set_agent_grant(&self, agent_id: &str, member_id: &str, level: Option<GrantLevel>) -> TeamResult<()> {
        self.known_agent(agent_id)?;
        if member_id != team::EVERYONE && !team::is_member_id(member_id) {
            return Err(TeamError::Invalid("That isn't a member's id".into()));
        }
        let (agent, member) = (agent_id.to_owned(), member_id.to_owned());
        self.change(move |doc| match level {
            Some(level) => doc.set_agent_grant(&agent, &member, level, Utc::now()).map(|_| ()).map_err(TeamError::from),
            None => doc.delete_agent_grant(&agent, &member).map(|_| ()).map_err(TeamError::from),
        })
        .await?;
        let (agent, member) = (agent_id.to_owned(), member_id.to_owned());
        self.shown(move |doc| doc.agent_grant(&agent, &member).and_then(|grant| grant.level) == level).await;
        Ok(())
    }

    /// Adds a device to the team: the edge expects it under a new id and
    /// hands back the line it enrolls with, shown once and good once.
    pub async fn add_device(&self, name: Option<&str>) -> TeamResult<AddedTeamDevice> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if name.is_some_and(|name| name.chars().count() > 128) {
            return Err(TeamError::Invalid("A device's name is at most 128 characters".into()));
        }
        let path = devices_path(&self.inner.org_id, None);
        // The id is made here, and the edge refuses one that is somebody's
        // already (`device_taken`): another is tried, a few times.
        for _ in 0..NEW_DEVICE_TRIES {
            let device_id = format!("{}{}", wavex_proto::TEAM_DEVICE_PREFIX, uuid::Uuid::new_v4());
            let mut asked = json!({ "deviceId": device_id });
            if let Some(name) = name {
                asked["name"] = json!(name);
            }
            let (status, body) =
                self.inner.edge.call(reqwest::Method::POST, path.clone(), Some(asked.to_string())).await?;
            if status == 409 && said("team devices", status, &body).0 == "device_taken" {
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(refusal("team devices", status, &body));
            }
            let added: AddedTeamDevice = serde_json::from_str(&body)
                .map_err(|_| TeamError::Internal("the edge's answer for a new device couldn't be read".into()))?;
            self.probe_role().await;
            return Ok(added);
        }
        Err(TeamError::Rejected("no free id was found for the new device. Try again".into()))
    }

    /// Removes one of the team's devices: the edge stops letting it in,
    /// and its row leaves the team's registry. Agents at home on it stay
    /// and run nowhere until they are made again on another device.
    pub async fn remove_device(&self, device_id: &str) -> TeamResult<()> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if !device_id.starts_with(wavex_proto::TEAM_DEVICE_PREFIX) {
            return Err(TeamError::Invalid("That isn't one of the team's devices".into()));
        }
        let path = devices_path(&self.inner.org_id, Some(device_id));
        let (status, body) = self.inner.edge.call(reqwest::Method::DELETE, path, None).await?;
        if !(200..300).contains(&status) {
            return Err(refusal("team devices", status, &body));
        }
        // The edge forgets the device's key; its row in the registry is a
        // row like any other and is an admin's to remove.
        let id = device_id.to_owned();
        self.change(move |doc| doc.delete_device(&id).map_err(TeamError::from)).await?;
        self.probe_role().await;
        Ok(())
    }

    /// Asks one of the team's devices what it says of itself, through the
    /// edge (`POST /team/{org}/devices/{device}/rpc`), which passes the call
    /// on as the person's: which harnesses and models it has, how it is
    /// doing, which Wavex it runs ([`ASKED_OF_A_TEAM_DEVICE`]). An admin
    /// asks any of the team's devices, and who keeps an agent asks the
    /// device it lives or runs on. Answers what the device said.
    pub async fn ask_device(&self, device_id: &str, method: &str, params: Option<Value>) -> TeamResult<Value> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        if !device_id.starts_with(wavex_proto::TEAM_DEVICE_PREFIX) {
            return Err(TeamError::Invalid("That isn't one of the team's devices".into()));
        }
        if !ASKED_OF_A_TEAM_DEVICE.contains(&method) {
            return Err(TeamError::Invalid(format!("{method} {NOT_ASKED}")));
        }
        let params = match params {
            None | Some(Value::Null) => json!({}),
            Some(Value::Object(params)) => Value::Object(params),
            Some(_) => return Err(TeamError::Invalid("A call's params are an object".into())),
        };
        if params.get("targetDeviceId").is_some() {
            return Err(TeamError::Invalid("A call to a team's device names no other device to pass it on to".into()));
        }
        // An older device may still offer every installed provider.
        if method == wavex_rpc::methods::LIST_MODELS {
            let harness = serde_json::from_value(params["harness"].clone())
                .map_err(|_| TeamError::Invalid("Choose a harness to list its models".into()))?;
            MEMBER_HARNESSES.check(harness).map_err(|why| TeamError::Invalid(why.into()))?;
        }
        let path = format!("{}/rpc", devices_path(&self.inner.org_id, Some(device_id)));
        let asked = json!({ "method": method, "params": params }).to_string();
        let (status, body) = self.inner.edge.call(reqwest::Method::POST, path, Some(asked)).await?;
        if (200..300).contains(&status) {
            let value: Value = serde_json::from_str(&body)
                .map_err(|_| TeamError::Internal("the edge's answer from the team's device couldn't be read".into()))?;
            let mut result = value.get("result").cloned().unwrap_or(Value::Null);
            if method == wavex_rpc::methods::LIST_HARNESSES
                && let Some(list) = result.as_array_mut()
            {
                list.retain(|entry| serde_json::from_value(entry["id"].clone())
                    .is_ok_and(|id| MEMBER_HARNESSES.check(id).is_ok()));
            }
            return Ok(result);
        }
        let (code, words) = said("team device", status, &body);
        Err(match code.as_str() {
            "device_offline" => TeamError::Device(DEVICE_OFFLINE.into()),
            "device_timeout" => TeamError::Device(DEVICE_TIMEOUT.into()),
            "device_refused" => TeamError::Device(format!("The team's device refused this: {words}")),
            "reply_too_large" => TeamError::Device("The team's device answered more than the edge passes on".into()),
            "too_many" => TeamError::Device("The team's devices were asked too often just now. Try again in a minute".into()),
            "not_found" => TeamError::NotFound("No such device in this team".into()),
            "forbidden" => TeamError::Rejected(format!(
                "only an admin, or who keeps an agent on that device, asks it what it offers ({words})"
            )),
            "left_team" => TeamError::ClosedOut(words),
            _ => refusal("team device", status, &body),
        })
    }

    /// The people of the organization, as the edge lists them.
    pub async fn members(&self) -> TeamResult<Vec<TeamMemberInfo>> {
        if let Some(closed) = self.closed() {
            return Err(closed);
        }
        let path = members_path(&self.inner.org_id);
        let (status, body) = self.inner.edge.call(reqwest::Method::GET, path, None).await?;
        if !(200..300).contains(&status) {
            return Err(refusal("members", status, &body));
        }
        let value: Value = serde_json::from_str(&body).unwrap_or_default();
        serde_json::from_value(value["members"].clone())
            .map_err(|_| TeamError::Internal("the edge's list of members couldn't be read".into()))
    }
}
