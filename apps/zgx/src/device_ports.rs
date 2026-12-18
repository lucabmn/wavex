//! Ports of the person's other devices, open at `localhost` here for browser
//! tabs (ui/screens/panel/ports.luau). The engine keeps one open for as long as
//! it is watched, and a watch lasts for as long as a tab holds it.

use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::{Duration, Instant},
};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine::{
    self,
    rpc::{Rpc, Watch},
};

type Key = (String, u16);

/// How long a port let go of may still lead to where it led.
const FADES: Duration = Duration::from_millis(1500);

/// A port of this computer behind which a Box answers, or is about to or just
/// did where it isn't `settled`.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub port: u16,
    pub device: String,
    pub settled: bool,
}

pub fn claims() -> Vec<Claim> {
    PORTS.with(|p| p.claims())
}

#[derive(Default)]
struct Held {
    holders: BTreeSet<String>,
    said: Json,
    /// Which watch may speak: one that was replaced ends after its successor began.
    turn: u64,
    watch: Option<Watch>,
}

#[derive(Default)]
struct Ports {
    shared: RefCell<Vec<Shared>>,
    held: RefCell<BTreeMap<Key, Held>>,
    fading: RefCell<Vec<(Instant, Claim)>>,
    turns: Cell<u64>,
    listening: Cell<bool>,
}

thread_local! {
    static PORTS: Rc<Ports> = Rc::new(Ports::default());
}

pub fn install(host: &ScriptHost) {
    let p = PORTS.with(Rc::clone);
    p.shared.borrow_mut().push(host.shared("device_ports", p.value()));
    if !p.listening.replace(true) {
        let weak = Rc::downgrade(&p);
        engine::get().on_connect(move |rpc| {
            let Some(p) = weak.upgrade() else { return };
            let keys: Vec<Key> = p.held.borrow().keys().cloned().collect();
            for key in keys {
                p.watch(rpc, &key);
            }
        });
    }
    let me = p.clone();
    host.action("ports.hold", move |arg| {
        let Some((holder, key)) = named(&arg) else { return };
        let again = arg.field("again").is_some_and(|again| again.truthy());
        me.hold(holder, key, again);
    });
    let me = p.clone();
    host.action("ports.release", move |arg| {
        let holder = arg.field("holder").map(crate::auth::text).unwrap_or_default();
        me.release(&holder);
    });
}

fn named(arg: &Value) -> Option<(String, Key)> {
    let text = |name: &str| arg.field(name).map(crate::auth::text).filter(|text| !text.is_empty());
    let Some(Value::Num(port)) = arg.field("port") else { return None };
    let port = *port;
    let port = (port.fract() == 0.0 && (1.0..=65_535.0).contains(&port)).then_some(port as u16)?;
    Some((text("holder")?, (text("device")?, port)))
}

impl Ports {
    /// `again` asks the device anew even where the port already stands open.
    fn hold(&self, holder: String, key: Key, again: bool) {
        let opening = {
            let mut held = self.held.borrow_mut();
            let entry = held.entry(key.clone()).or_default();
            entry.holders.insert(holder);
            let settled = entry.said["state"] == "open" && !again;
            let asking = entry.said["state"] == "opening";
            !settled && !asking
        };
        if !opening {
            return;
        }
        match engine::get().current() {
            Some(rpc) => self.watch(&rpc, &key),
            // The connection, once there, watches all that is held.
            None => self.say(&key, None, json!({ "state": "opening" })),
        }
    }

    fn release(&self, holder: &str) {
        let mut gone = Vec::new();
        self.held.borrow_mut().retain(|key, entry| {
            entry.holders.remove(holder);
            if entry.holders.is_empty() {
                gone.push((key.clone(), open_at(&entry.said), entry.watch.take()));
            }
            !entry.holders.is_empty()
        });
        for (key, port, watch) in gone {
            self.fade(&key, port);
            drop(watch);
        }
        self.publish();
    }

    fn watch(&self, rpc: &Rpc, key: &Key) {
        let turn = self.turns.get() + 1;
        self.turns.set(turn);
        {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(key) else { return };
            entry.turn = turn;
        }
        self.say(key, Some(turn), json!({ "state": "opening" }));
        let (item, end) = (key.clone(), key.clone());
        let watch = rpc.watch_ending(
            "WatchDevicePort",
            json!({ "deviceId": key.0, "port": key.1 }),
            move |said| PORTS.with(|p| p.say(&item, Some(turn), said)),
            move |why| {
                PORTS.with(|p| {
                    // A refusal is the last thing said, and then the watch ends.
                    let open = p.held.borrow().get(&end).is_some_and(|entry| {
                        entry.said["state"] == "open" || entry.said["state"] == "opening"
                    });
                    if open {
                        p.say(&end, Some(turn), json!({ "state": "failed", "why": why }));
                    }
                })
            },
        );
        let before = match self.held.borrow_mut().get_mut(key) {
            Some(entry) => entry.watch.replace(watch),
            None => Some(watch),
        };
        drop(before);
    }

    fn claims(&self) -> Vec<Claim> {
        let mut claims = Vec::new();
        for ((device, port), entry) in self.held.borrow().iter().filter(|((device, _), _)| is_box(device)) {
            let claim = |port, settled| Claim { port, device: device.clone(), settled };
            match open_at(&entry.said) {
                Some(port) => claims.push(claim(port, true)),
                // It is opened at its own number where that is free.
                None if entry.said["state"] == "opening" => claims.push(claim(*port, false)),
                None => {}
            }
        }
        let mut fading = self.fading.borrow_mut();
        fading.retain(|(until, _)| *until > Instant::now());
        claims.extend(fading.iter().map(|(_, claim)| claim.clone()));
        claims
    }

    fn fade(&self, key: &Key, port: Option<u16>) {
        if let Some(port) = port.filter(|_| is_box(&key.0)) {
            let claim = Claim { port, device: key.0.clone(), settled: false };
            self.fading.borrow_mut().push((Instant::now() + FADES, claim));
        }
    }

    fn say(&self, key: &Key, turn: Option<u64>, said: Json) {
        let (was, is) = {
            let mut held = self.held.borrow_mut();
            let Some(entry) = held.get_mut(key) else { return };
            if turn.is_some_and(|turn| turn != entry.turn) {
                return;
            }
            let was = open_at(&entry.said);
            entry.said = said;
            (was, open_at(&entry.said))
        };
        if was != is {
            self.fade(key, was);
        }
        self.publish();
    }

    fn value(&self) -> Value {
        let ports: serde_json::Map<String, Json> = self
            .held
            .borrow()
            .iter()
            .map(|((device, port), entry)| (format!("{device}:{port}"), entry.said.clone()))
            .collect();
        Value::from_json(&Json::Object(ports).to_string()).unwrap_or(Value::Nil)
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

fn is_box(device: &str) -> bool {
    wavex_proto::is_sandbox_device(device)
}

fn open_at(said: &Json) -> Option<u16> {
    (said["state"] == "open").then(|| said["port"].as_u64()).flatten()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boxs_port_is_claimed_from_before_it_opens_until_after_it_closed() {
        let p = Ports::default();
        for device in ["sbx-1", "server"] {
            let key = (device.to_string(), 3101);
            p.held.borrow_mut().entry(key.clone()).or_default().holders.insert("a".into());
            p.say(&key, None, json!({ "state": "opening" }));
        }
        let claim = |port, settled| Claim { port, device: "sbx-1".into(), settled };
        assert_eq!(p.claims(), [claim(3101, false)], "another computer of the person's claims nothing");
        let key = ("sbx-1".to_string(), 3101);
        p.say(&key, None, json!({ "state": "open", "port": 50123 }));
        assert_eq!(p.claims(), [claim(50123, true)]);
        p.say(&key, None, json!({ "state": "opening" }));
        assert_eq!(p.claims(), [claim(3101, false), claim(50123, false)]);
        p.say(&key, None, json!({ "state": "open", "port": 3101 }));
        p.fading.borrow_mut().clear();
        p.release("a");
        assert_eq!(p.claims(), [claim(3101, false)]);
        p.fading.borrow_mut()[0].0 = Instant::now();
        assert!(p.claims().is_empty());
    }

    fn ask(port: f64) -> Value {
        Value::record([
            ("holder", Value::from("w1:tab1")),
            ("device", Value::from("server")),
            ("port", Value::Num(port)),
        ])
    }

    #[test]
    fn only_a_port_is_held() {
        assert_eq!(named(&ask(3101.0)), Some(("w1:tab1".into(), ("server".into(), 3101))));
        for port in [0.0, -1.0, 80.5, 65_536.0, f64::NAN] {
            assert_eq!(named(&ask(port)), None, "{port}");
        }
        assert_eq!(named(&Value::record([("port", Value::Num(80.0))])), None);
    }

    #[test]
    fn a_port_is_let_go_with_its_last_tab() {
        let p = Ports::default();
        let key = ("server".to_string(), 3101);
        for holder in ["a", "b"] {
            p.held.borrow_mut().entry(key.clone()).or_default().holders.insert(holder.into());
        }
        p.say(&key, None, json!({ "state": "open", "port": 3101 }));
        p.release("a");
        assert!(p.value().to_json().contains("\"server:3101\""));
        p.release("b");
        assert!(p.held.borrow().is_empty());
    }

    #[test]
    fn a_replaced_watch_is_not_heard() {
        let p = Ports::default();
        let key = ("server".to_string(), 3101);
        p.held.borrow_mut().entry(key.clone()).or_default().turn = 2;
        p.say(&key, Some(2), json!({ "state": "open", "port": 3101 }));
        p.say(&key, Some(1), json!({ "state": "closed" }));
        assert_eq!(p.held.borrow()[&key].said["state"], "open");
    }
}
