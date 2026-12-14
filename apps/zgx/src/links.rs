use std::cell::{Cell, RefCell};

use zgx_script::{ScriptHost, Shared, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Chat(String),
    Settings(&'static str),
    /// An agent's own page, and what needs the person: where the dock sends the app.
    Agent(String),
    NeedsYou,
    /// Nowhere in particular: the app comes forward as it is.
    Front,
}

/// The longest link read at all: a chat's link is a fraction of it.
const LONGEST: usize = 512;

/// Where a `wavex://` link leads, and the workspace it says it is for. A link comes from outside the app (a toast
/// kept in the notification centre, a web page, a command line), so only the forms Wavex writes itself are read:
///
/// - `wavex://open`: the app, as it is (a toast that belongs to no chat)
/// - `wavex://notification/<chat>` and `wavex://notification/__wavex_agent_updates__`: what a toast was about
/// - `wavex://open/chat/<chat>?workspace=<locator>`: a chat's copied link
///
/// What it names is an id the interface looks up among the chats it has: it is never run, and never part of a path.
/// An id that couldn't be one of Wavex's is no link.
pub fn parse(url: &str) -> Option<(Target, Option<String>)> {
    if url.len() > LONGEST {
        return None;
    }
    if url == wavex_notify::FRONT_LINK {
        return Some((Target::Front, None));
    }
    if let Some(target) = wavex_notify::link_target(url) {
        return if target == wavex_notify::AGENT_UPDATES_TARGET {
            Some((Target::Settings("providers"), None))
        } else {
            an_id(target).then(|| (Target::Chat(target.to_owned()), None))
        };
    }
    let link = wavex_notify::links::parse_conversation_link(url).ok()?;
    (an_id(&link.chat_id) && an_id(&link.workspace)).then_some((Target::Chat(link.chat_id), Some(link.workspace)))
}

/// Whether `text` could be an id of Wavex's: letters, digits and the marks ids are written with, of a length one
/// has. Nothing that walks a folder or ends a word in a command passes.
fn an_id(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        && text.bytes().any(|b| b.is_ascii_alphanumeric())
}

thread_local! {
    static WINDOWS: RefCell<Vec<Shared>> = const { RefCell::new(Vec::new()) };
    static SEQ: Cell<u64> = const { Cell::new(0) };
    static LAST: RefCell<Value> = RefCell::new(Value::record([("seq", Value::from(0.0))]));
}

pub fn install(host: &ScriptHost) {
    let last = LAST.with(|l| l.borrow().clone());
    WINDOWS.with(|w| w.borrow_mut().push(host.shared("app.link", last)));
}

/// A link the system handed the app while it runs: a toast's click, a link in a browser, a second launch with one.
/// One Wavex knows brings the app forward and goes where it says; any other is left alone, and nothing moves.
pub fn arrived(url: &str) {
    arrived_with(url, crate::front);
}

fn arrived_with(url: &str, front: impl FnOnce()) {
    if parse(url).is_none() {
        eprintln!("wavex-zgx: links: not a Wavex link, left alone: {}", shown(url));
        return;
    }
    front();
    open(url);
}

/// A link for the log: its start, on one line.
fn shown(url: &str) -> String {
    url.chars().filter(|c| !c.is_control()).take(80).collect()
}

pub fn open(url: &str) {
    let Some((target, workspace)) = parse(url) else {
        eprintln!("wavex-zgx: links: not a Wavex link: {}", shown(url));
        return;
    };
    let Some(workspace) = workspace else {
        tell(target);
        return;
    };
    crate::engine::get().spawn(async move {
        match crate::sessions::current_locator().await {
            Some(current) if current == workspace => tell(target),
            Some(_) => eprintln!("wavex-zgx: links: this conversation link belongs to another workspace"),
            None => eprintln!("wavex-zgx: links: the workspace isn't known yet; the link wasn't opened"),
        }
    });
}

pub fn take_banner_clicks() {
    wavex_notify::on_click(|target| {
        activate();
        clicked(&target);
    });
}

fn clicked(target: &str) {
    open(&wavex_notify::link(target));
}

#[cfg(target_os = "macos")]
fn activate() {
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let app: *mut objc::runtime::Object = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn activate() {}

/// Sends the app's windows to `target`, a window opened after this too.
pub fn show(target: Target) {
    tell(target);
}

/// A window opened from here on follows no link told before it: that one
/// was for the window there then.
pub fn settle() {
    let seq = SEQ.with(Cell::get);
    LAST.with(|l| *l.borrow_mut() = Value::record([("seq", Value::from(seq as f64))]));
}

fn tell(target: Target) {
    // The app coming forward is all there is to it: no window goes anywhere.
    if target == Target::Front {
        return;
    }
    let seq = SEQ.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    let mut fields = vec![("seq", Value::from(seq as f64))];
    match target {
        Target::Chat(id) => fields.push(("chat", Value::from(id.as_str()))),
        Target::Settings(page) => fields.push(("settings", Value::from(page))),
        Target::Agent(id) => fields.push(("agent", Value::from(id.as_str()))),
        Target::NeedsYou => fields.push(("needs_you", Value::from(true))),
        Target::Front => {}
    }
    let value = Value::record(fields);
    LAST.with(|l| *l.borrow_mut() = value.clone());
    WINDOWS.with(|w| {
        for shared in w.borrow().iter() {
            shared.set(value.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn last() -> (Option<String>, Option<String>) {
        LAST.with(|l| {
            let l = l.borrow();
            let text = |k: &str| match l.field(k) {
                Some(Value::Str(s)) => Some(s.to_string()),
                Some(Value::Text(s)) => Some(s.to_string()),
                _ => None,
            };
            (text("chat"), text("settings"))
        })
    }

    #[test]
    fn a_clicked_banner_opens_its_chat() {
        clicked("chat-42");
        assert_eq!(last(), (Some("chat-42".into()), None));
        clicked(wavex_notify::AGENT_UPDATES_TARGET);
        assert_eq!(last(), (None, Some("providers".into())));
    }

    #[test]
    fn banners_and_chat_links_open_where_wavex_s_do() {
        assert_eq!(parse(&wavex_notify::link("chat-1")), Some((Target::Chat("chat-1".into()), None)));
        assert_eq!(
            parse(&wavex_notify::link(wavex_notify::AGENT_UPDATES_TARGET)),
            Some((Target::Settings("providers"), None))
        );
        let link = wavex_notify::links::conversation_link("c-1", "abc");
        assert_eq!(parse(&link), Some((Target::Chat("c-1".into()), Some("abc".into()))));
        assert_eq!(parse("https://example.com"), None);
        assert_eq!(parse("wavex://open/chat/id"), None);
    }

    #[test]
    fn the_forms_wavex_writes_are_read() {
        let chat = "7537a754-dbb5-499d-a927-8138507e44ff";
        assert_eq!(parse(&format!("wavex://notification/{chat}")), Some((Target::Chat(chat.into()), None)));
        assert_eq!(
            parse(&format!("wavex://open/chat/{chat}?workspace=0123456789abcdef")),
            Some((Target::Chat(chat.into()), Some("0123456789abcdef".into())))
        );
        // A toast that belongs to no chat brings the app forward and goes nowhere.
        assert_eq!(parse(wavex_notify::FRONT_LINK), Some((Target::Front, None)));
        assert_eq!(parse(&wavex_notify::link(wavex_notify::AGENT_UPDATES_TARGET)), Some((Target::Settings("providers"), None)));
    }

    #[test]
    fn a_link_from_outside_that_wavex_didnt_write_is_no_link() {
        for url in [
            "",
            "wavex:",
            "wavex://",
            "wavex://settings",
            "wavex://open/",
            "wavex://open/settings/providers",
            "wavex://run?command=calc.exe",
            "wavex://notification/",
            "wavex://notification/..",
            "wavex://notification/../../etc/passwd",
            "wavex://notification/a/b",
            "wavex://notification/a\\b",
            "wavex://notification/a b",
            "wavex://notification/a%20b",
            "wavex://notification/a?x=1",
            "wavex://notification/a\" --safe-mode",
            "wavex://notification/a&calc",
            "wavex://notification/chat\n1",
            "wavex://open/chat/..%2F..%2Fsecret?workspace=abc",
            "wavex://open/chat/a%20b?workspace=abc",
            "wavex://open/chat/a?workspace=..%2Fx",
            "wavex://open/chat/a?workspace=",
            "WAVEX://notification/chat-1",
            "wavex://Notification/chat-1",
            "file:///C:/Windows/System32/calc.exe",
            "https://wavex.codes/notification/chat-1",
        ] {
            assert_eq!(parse(url), None, "{url:?}");
        }
        // An id longer than any of Wavex's, and a link longer than any it writes.
        assert_eq!(parse(&format!("wavex://notification/{}", "a".repeat(129))), None);
        assert!(parse(&format!("wavex://notification/{}", "a".repeat(128))).is_some());
        assert_eq!(parse(&format!("wavex://open/chat/a?workspace=b&pad={}", "x".repeat(600))), None);
    }

    #[test]
    fn a_link_that_arrives_brings_the_app_forward_and_one_wavex_doesnt_know_moves_nothing() {
        let came = std::cell::Cell::new(0);
        // A toast's click, handed over by the launch Windows made for it.
        arrived_with(&wavex_notify::link("chat-7"), || came.set(came.get() + 1));
        assert_eq!(came.get(), 1);
        assert_eq!(last(), (Some("chat-7".into()), None));
        // A toast that belongs to no chat: forward, and the window stays where it is.
        arrived_with(wavex_notify::FRONT_LINK, || came.set(came.get() + 1));
        assert_eq!(came.get(), 2);
        assert_eq!(last(), (Some("chat-7".into()), None));
        // Anything else: nothing comes forward and nothing is opened.
        for url in ["wavex://run?command=calc.exe", "wavex://notification/../x", "https://example.com"] {
            arrived_with(url, || came.set(came.get() + 1));
        }
        assert_eq!(came.get(), 2);
        assert_eq!(last(), (Some("chat-7".into()), None));
    }

    #[test]
    fn a_toasts_click_leads_to_its_chat() {
        // The toast as Windows keeps it, and the link Windows launches Wavex with when it is clicked.
        let xml = wavex_notify::toast_xml("Scout", "Needs your answer", Some("chat-42"));
        let launch = xml.split("launch=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("the toast names a link");
        assert_eq!(parse(launch), Some((Target::Chat("chat-42".into()), None)));
        let came = std::cell::Cell::new(false);
        arrived_with(launch, || came.set(true));
        assert!(came.get(), "the app comes forward");
        assert_eq!(last(), (Some("chat-42".into()), None));
        // One with no chat still brings the app forward.
        let xml = wavex_notify::toast_xml("Wavex", "Done", None);
        let launch = xml.split("launch=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("the toast names a link");
        assert_eq!(parse(launch), Some((Target::Front, None)));
    }
}
