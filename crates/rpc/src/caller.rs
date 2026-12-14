use std::future::Future;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Local,
    Agent { chat: Option<String> },
    /// Another device, over the relay. Each field is what the edge checked
    /// and stamped, never what the caller wrote: `device` is the device that
    /// proved itself, `user` the account the call was signed in as, and
    /// `runner` whether a machine made it (a Cloud machine or a sandbox)
    /// rather than a person's own app. An edge from before the stamps sends
    /// none: `user` is then unknown and `runner` false.
    Peer { device: Option<String>, user: Option<String>, runner: bool },
}

impl Caller {
    /// A relayed call of which only the device is known.
    pub fn peer(device: Option<String>) -> Self {
        Caller::Peer { device, user: None, runner: false }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Caller::Local)
    }

    /// Whether a person's own app made the call: this device's window, or
    /// one of their other devices. Never an agent, and never a machine.
    pub fn is_person(&self) -> bool {
        matches!(self, Caller::Local | Caller::Peer { runner: false, .. })
    }

    pub fn record(&self) -> Option<serde_json::Value> {
        match self {
            Caller::Local => None,
            Caller::Agent { chat } => Some(serde_json::json!({ "agent": true, "chat": chat })),
            Caller::Peer { device, user, runner } => {
                let mut record = serde_json::json!({ "peer": true, "device": device });
                if let Some(user) = user {
                    record["user"] = serde_json::json!(user);
                }
                if *runner {
                    record["runner"] = serde_json::json!(true);
                }
                Some(record)
            }
        }
    }
}

tokio::task_local! {
    static CALLER: Caller;
}

pub fn caller() -> Caller {
    CALLER.try_with(Clone::clone).unwrap_or(Caller::Local)
}

pub async fn with_caller<F: Future>(caller: Caller, f: F) -> F::Output {
    CALLER.scope(caller, f).await
}
