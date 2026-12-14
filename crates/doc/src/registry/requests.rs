//! What waits for the person on one of their devices, said in their own
//! registry so that the edge can tell their phone (`requests` rows,
//! `edge/src/registry-requests.ts`). A row says what kind of request waits
//! (`ask`), on which device and since when, and nothing of what it asks:
//! the device that holds it shows that itself. The device writes its own
//! rows alone, makes each once, and deletes it once the request is answered
//! or gone.

use super::*;

pub const KIND_REQUESTS: &str = "requests";

/// A request that waits on this device for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingRequest {
    /// Unique across the kinds of request (`agent:…`, `mcp:…`).
    pub id: String,
    /// What it asks of the person: `agent` or `mcp`.
    pub ask: &'static str,
    pub created_at: i64,
}

fn valid_request_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:@/-".contains(&b))
}

impl RegistryDoc {
    /// The ids of the request rows `device` wrote that are still there.
    pub fn request_rows_of(&self, device: &str) -> Vec<String> {
        self.overlay_rows(KIND_REQUESTS)
            .into_iter()
            .filter(|row| row.fields.get("deviceId").and_then(Value::as_str) == Some(device))
            .map(|row| row.id)
            .collect()
    }

    /// Makes `device`'s request rows what `waiting` says: a row for each
    /// request that has none yet, and none for what no longer waits. A row
    /// that is there is never written again. Answers whether anything was
    /// written.
    pub fn sync_request_rows(&mut self, device: &str, waiting: &[WaitingRequest]) -> Result<bool, DocError> {
        let had = self.request_rows_of(device);
        let gone: Vec<String> = had.iter().filter(|id| !waiting.iter().any(|w| w.id == **id)).cloned().collect();
        let mut wrote = false;
        if !gone.is_empty() {
            let keys: Vec<(&str, &str)> = gone.iter().map(|id| (KIND_REQUESTS, id.as_str())).collect();
            self.delete_row_ops(&keys)?;
            wrote = true;
        }
        for request in waiting.iter().filter(|w| !had.contains(&w.id) && valid_request_id(&w.id)) {
            self.write(
                KIND_REQUESTS,
                &request.id,
                OpKind::Upsert,
                fields([
                    ("ask", json!(request.ask)),
                    ("deviceId", json!(device)),
                    ("createdAt", json!(request.created_at)),
                ]),
            )?;
            wrote = true;
        }
        Ok(wrote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(id: &str, ask: &'static str) -> WaitingRequest {
        WaitingRequest { id: id.into(), ask, created_at: 1_800_000_000_000 }
    }

    #[test]
    fn a_device_says_what_waits_on_it_once_and_takes_back_what_no_longer_does() {
        let mut doc = RegistryDoc::new("desk");
        let both = [waiting("agent:r1", "agent"), waiting("mcp:m1", "mcp")];
        assert!(doc.sync_request_rows("desk", &both).unwrap());
        let row = doc.overlay_row(KIND_REQUESTS, "agent:r1").unwrap();
        assert_eq!(
            row.fields,
            fields([("ask", json!("agent")), ("deviceId", json!("desk")), ("createdAt", json!(1_800_000_000_000i64))])
        );
        let pending = doc.pending_ops_len();
        assert!(!doc.sync_request_rows("desk", &both).unwrap(), "a row that is there is not written again");
        assert_eq!(doc.pending_ops_len(), pending);

        // Answered: its row goes. Another device's rows are its own.
        doc.write(
            KIND_REQUESTS,
            "agent:phone-1",
            OpKind::Upsert,
            fields([("ask", json!("agent")), ("deviceId", json!("phone")), ("createdAt", json!(1))]),
        )
        .unwrap();
        assert!(doc.sync_request_rows("desk", &both[1..]).unwrap());
        assert!(doc.overlay_row(KIND_REQUESTS, "agent:r1").is_none());
        assert_eq!(doc.request_rows_of("desk"), ["mcp:m1"]);
        assert_eq!(doc.request_rows_of("phone"), ["agent:phone-1"]);
        assert!(doc.sync_request_rows("desk", &[]).unwrap());
        assert!(doc.request_rows_of("desk").is_empty());
        assert!(!doc.sync_request_rows("desk", &[waiting("agent:no spaces", "agent")]).unwrap(), "an id the edge refuses is not sent");
    }
}
