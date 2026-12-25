//! A team's registry as one of its members syncs it.
//!
//! A team's rooms belong to the team (`team-{org}`); a member reaches them
//! only by the edge's `/team/{org}/…` routes (`edge/src/team-routes.ts`),
//! as a guest. The sync itself is [`RegistryClient`]'s: what differs is in
//! the doc and at the edge. The doc is a member's view
//! (`RegistryDoc::guest`): a full state replaces what it holds, and it
//! queues only what a member may write, so nothing else is ever pushed. The
//! edge answers a member's hello and pull with a full state every time, and
//! says in its ack which writes it refused.
//!
//! What this adds on top: the routes, one answer for "does the room still
//! let this member in" ([`GuestRegistry::access`]), and a write that waits
//! for the room's word ([`GuestRegistry::write`]), so that who asked for it
//! hears a refusal by name instead of watching the write disappear.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use wavex_doc::{DocError, GuestRefusal, RegistryDoc};

use super::{PushRejection, RegistryClient, RegistryTransport, RegistryTuning, RejectedOp};
use crate::types::{SyncError, UrlProvider};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The path every route of a team's starts with: `/team/{org}`. A chat's
/// room is under it as a person's own is under the root
/// (`{team_base}/chat2/{chat}/…`), and so are its blobs.
pub fn team_base(org_id: &str) -> String {
    format!("/team/{}", segment(org_id))
}

/// The team's registry as its member reads it: `ws`, `rows` or `push`.
pub fn team_registry_path(org_id: &str, leaf: &str) -> String {
    format!("{}/registry/{leaf}", team_base(org_id))
}

/// The agents a member lets read their connected accounts (`GET`), or with
/// an agent's id the member's yes for that one (`PUT`) and its taking back
/// (`DELETE`). Not under `/team`: it is the member's own word, kept beside
/// what they may use.
pub fn team_consents_path(org_id: &str, agent_id: Option<&str>) -> String {
    match agent_id {
        Some(agent) => format!("/integrations/{}/consents/{}", segment(org_id), segment(agent)),
        None => format!("/integrations/{}/consents", segment(org_id)),
    }
}

/// What a team's route answered that wasn't a success, as the sync reads
/// it. A [`RegistryTransport`] for a team's registry maps its statuses with
/// this, so that being closed out reads the same over every transport:
/// 401 is the login's, 403 is the room refusing who asks
/// ([`SyncError::JoinRefused`]: no longer in the team, or signed in to
/// another), 400 and 413 refuse what was sent, and the rest may pass.
pub fn team_http_error(what: &str, status: u16, body: &str) -> SyncError {
    let said = || {
        serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["message"].as_str().or(v["error"].as_str()).map(str::to_owned))
            .unwrap_or_else(|| format!("{what} http {status}"))
    };
    match status {
        401 => SyncError::Auth(said()),
        403 => SyncError::JoinRefused(said()),
        400 | 413 => SyncError::Refused(if body.is_empty() {
            format!("{what} http {status}")
        } else {
            body.to_owned()
        }),
        _ => SyncError::Protocol(format!("{what} http {status}")),
    }
}

/// Whether the team's room lets this member in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestAccess {
    /// It does, or hasn't been asked yet.
    Member,
    /// It refused them, in the edge's words: they left the team, were
    /// removed from it, or are signed in to another organization. The doc
    /// holds nothing of the team's while this stands.
    Refused(String),
}

/// Why a member's write was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuestWriteError {
    /// The member's doc refused it before it was queued: nothing was sent.
    #[error("{0}")]
    Refused(GuestRefusal),
    /// The room refused it, in its own words. The doc reads again as the
    /// room has it.
    #[error("{}", .0.error)]
    Rejected(RejectedOp),
    /// The room no longer lets this member in ([`GuestAccess::Refused`]).
    #[error("{0}")]
    Closed(String),
    /// The room gave no answer in time. The write was taken back out of the
    /// queue, so the doc reads as the room last had it; whether the room
    /// got it is not known, and its next state says.
    #[error("the team's registry gave no answer")]
    Unanswered,
    #[error("{0}")]
    Doc(String),
}

impl From<DocError> for GuestWriteError {
    fn from(error: DocError) -> Self {
        match error {
            DocError::Guest(refusal) => GuestWriteError::Refused(refusal),
            other => GuestWriteError::Doc(other.to_string()),
        }
    }
}

/// The sync of a team's registry into a member's view of it.
pub struct GuestRegistry {
    client: RegistryClient,
    /// One awaited write at a time: a refusal is told apart by the row it
    /// names, and the queue is taken back whole when the room stays silent.
    writes: tokio::sync::Mutex<()>,
}

impl GuestRegistry {
    /// Joins the team's registry room for the member whose view `doc` is.
    /// `provider` gives the socket's URL ([`team_registry_path`] with
    /// `ws`), `transport` the same room over HTTPS (`rows`, `push`), with
    /// its statuses read by [`team_http_error`]. Returns at once: the room
    /// is pulled over HTTPS while the socket is dialed, and redialed for as
    /// long as this lives. A doc that is not a member's view is refused,
    /// since an owner's doc would send the team's rows back as its own.
    pub async fn connect(
        provider: Arc<dyn UrlProvider>,
        doc: Arc<Mutex<RegistryDoc>>,
        device_id: &str,
        tuning: RegistryTuning,
        transport: Arc<dyn RegistryTransport>,
    ) -> Result<Self, SyncError> {
        if !lock(&doc).is_guest() {
            return Err(SyncError::Protocol(
                "a team's registry is synced into a member's view of it".into(),
            ));
        }
        let client =
            RegistryClient::connect_via_transport(provider, doc, device_id, tuning, transport)
                .await?;
        Ok(Self {
            client,
            writes: tokio::sync::Mutex::new(()),
        })
    }

    /// The sync underneath: its events, its refusals
    /// ([`RegistryClient::rejections`]), its nudge and its stats.
    pub fn client(&self) -> &RegistryClient {
        &self.client
    }

    pub fn doc(&self) -> &Arc<Mutex<RegistryDoc>> {
        self.client.doc()
    }

    pub fn access(&self) -> GuestAccess {
        match self.client.join_refusal() {
            Some(reason) => GuestAccess::Refused(reason),
            None => GuestAccess::Member,
        }
    }

    /// Makes a write the caller doesn't wait on (how far a chat was read):
    /// queued, sent when the room is reachable, and a refusal of it is said
    /// on [`RegistryClient::rejections`] alone.
    pub fn write_queued<T>(
        &self,
        write: impl FnOnce(&mut RegistryDoc) -> Result<T, DocError>,
    ) -> Result<T, GuestWriteError> {
        let result = self.write_if_open(write)?;
        self.client.nudge();
        Ok(result)
    }

    fn write_if_open<T>(
        &self,
        write: impl FnOnce(&mut RegistryDoc) -> Result<T, DocError>,
    ) -> Result<T, GuestWriteError> {
        // The room clears the view under the same lock on refusal.
        let mut doc = lock(self.doc());
        if let Some(reason) = self.client.join_refusal() {
            return Err(GuestWriteError::Closed(reason));
        }
        Ok(write(&mut doc)?)
    }

    /// Makes a write to the row `kind`/`id` and waits for the room's word
    /// on it, at most `patience`. `Ok` is the room having taken it (or
    /// `write` having queued nothing). Every other outcome leaves the doc
    /// reading as the room has it: a write the doc refused was never
    /// queued, one the room refused left the queue with its ack, and one
    /// left unanswered is taken back ([`GuestWriteError::Unanswered`]).
    pub async fn write<T>(
        &self,
        kind: &str,
        id: &str,
        patience: Duration,
        write: impl FnOnce(&mut RegistryDoc) -> Result<T, DocError>,
    ) -> Result<T, GuestWriteError> {
        let _one = self.writes.lock().await;
        let mut rejections = self.client.rejections();
        let mut events = self.client.events();
        // The batches this write queues. The row may have others waiting (how
        // far a chat was read): a refusal of those is not an answer to it.
        let mut own = HashSet::new();
        let result = self.write_if_open(|doc| {
            let before = doc.batches_writing(kind, id);
            let result = write(doc)?;
            own = doc.batches_writing(kind, id);
            own.retain(|batch| !before.contains(batch));
            Ok(result)
        })?;
        self.client.nudge();
        let refusal = |rejection: PushRejection| -> Option<GuestWriteError> {
            if !own.contains(&rejection.batch) {
                return None;
            }
            let whole_batch = rejection.whole_batch;
            let op = rejection.ops.into_iter().find(|op| op.kind == kind && op.id == id)?;
            // A batch refused whole because the room lets the member in no
            // more is told apart by that, not by its wording.
            Some(match self.client.join_refusal().filter(|_| whole_batch) {
                Some(reason) => GuestWriteError::Closed(reason),
                None => GuestWriteError::Rejected(op),
            })
        };
        let deadline = tokio::time::Instant::now() + patience;
        loop {
            // Read first: a refusal is said before its batch leaves the
            // queue, so a queue seen empty has every refusal said already.
            let answered = lock(self.doc()).pending_len() == 0;
            loop {
                match rejections.try_recv() {
                    Ok(rejection) => {
                        if let Some(error) = refusal(rejection) {
                            return Err(error);
                        }
                    }
                    Err(TryRecvError::Lagged(_)) => continue,
                    Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                }
            }
            if answered {
                return Ok(result);
            }
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    self.withdraw("unanswered");
                    return Err(match self.client.join_refusal() {
                        Some(reason) => GuestWriteError::Closed(reason),
                        None => GuestWriteError::Unanswered,
                    });
                }
                event = events.recv() => {
                    if matches!(event, Err(RecvError::Closed)) {
                        self.withdraw("closed");
                        return Err(GuestWriteError::Unanswered);
                    }
                }
                rejection = rejections.recv() => {
                    if let Ok(rejection) = rejection
                        && let Some(error) = refusal(rejection)
                    {
                        return Err(error);
                    }
                }
            }
        }
    }

    /// Takes back everything this member's doc still has queued; how many
    /// batches that was. A member's queue holds their own writes alone, so
    /// what is dropped is what nobody answered. A batch that was already on
    /// its way may still reach the room: its rows then come back as the
    /// room's, like anyone's.
    pub fn withdraw(&self, reason: &str) -> usize {
        withdraw(&mut lock(self.doc()), reason, |_| {})
    }

    pub async fn shutdown(self) {
        self.client.shutdown().await;
    }
}

/// Include held writes and writes in flight on either transport. Announce
/// each refusal before dropping its batch, just as for an ordinary ack.
pub(super) fn withdraw(
    doc: &mut RegistryDoc,
    reason: &str,
    mut before_drop: impl FnMut(&wavex_doc::PendingBatch),
) -> usize {
    let mut dropped = 0;
    loop {
        doc.mark_disconnected();
        doc.release_https();
        let taken = doc.take_pushable();
        if taken.is_empty() {
            return dropped;
        }
        for batch in taken {
            before_drop(&batch);
            if doc.reject_batch(&batch.batch, reason) {
                dropped += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_teams_routes_are_the_edges() {
        assert_eq!(team_base("org_01H"), "/team/org_01H");
        assert_eq!(team_registry_path("org_01H", "ws"), "/team/org_01H/registry/ws");
        assert_eq!(team_registry_path("org_01H", "rows"), "/team/org_01H/registry/rows");
        assert_eq!(team_registry_path("org_01H", "push"), "/team/org_01H/registry/push");
        assert_eq!(team_consents_path("org_01H", None), "/integrations/org_01H/consents");
        assert_eq!(
            team_consents_path("org_01H", Some("research")),
            "/integrations/org_01H/consents/research"
        );
        // An id is never a path of its own.
        assert_eq!(team_base("a/b"), "/team/a%2Fb");
    }

    #[test]
    fn a_status_reads_the_same_over_every_transport() {
        let gone = team_http_error(
            "registry pull",
            403,
            r#"{"error":"forbidden","message":"You are no longer in this team."}"#,
        );
        assert!(matches!(gone, SyncError::JoinRefused(reason) if reason == "You are no longer in this team."));
        assert!(matches!(team_http_error("registry pull", 403, ""), SyncError::JoinRefused(reason) if reason == "registry pull http 403"));
        assert!(matches!(team_http_error("registry push", 401, "{}"), SyncError::Auth(_)));
        let refused = team_http_error("registry push", 400, r#"{"error":"invalid_op"}"#);
        assert!(matches!(refused, SyncError::Refused(body) if body == r#"{"error":"invalid_op"}"#));
        assert!(matches!(team_http_error("registry push", 503, "busy"), SyncError::Protocol(_)));
    }
}
