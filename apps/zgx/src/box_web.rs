//! A Box's pages keep to themselves: each Box has a web profile of its own,
//! and no page of a Box loads in any other (ui/screens/panel/browser.luau,
//! `docs/preview-networking.md`).
//!
//! The interface picks a tab's profile before it makes the page. The guard
//! here then holds every navigation to it, whoever starts it: the tab, the
//! page, a redirect or a frame. Refused to a page, the address never shows
//! there; WebView2 has by then sent its request, though, so what the tab
//! itself loads is judged before (`box_web.judge`).
//!
//! What a Box's profile kept goes with the Box, and only a Box this computer
//! keeps has one that outlasts the tab: no one would say here that another
//! computer's is gone.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use url::{Host, Url};
use zgx_script::{ScriptHost, Shared, Value};

use crate::auth::text;
use crate::device_ports::{self, Claim};
use crate::engine;
use crate::plugins::json_value;

const PROFILE_PREFIX: &str = "wavex-box-";
/// The longest name WebView2 keeps as it is given; it hashes a longer one,
/// and then its folder couldn't be found again.
const LONGEST_PROFILE: usize = 64;
/// What may stand before its name in its folder's: WebView2 adds the second.
const FOLDER_PREFIXES: [&str; 2] = ["", "WV2Profile_"];
const EPHEMERAL: &str = "ephemeral";
/// A page just closed may still hold its files, so it is tried again.
const ERASE_AFTER: [u64; 3] = [2, 15, 60];
const KEPT_APART: &str = " is kept to its Box's own tabs";

#[derive(Debug, PartialEq)]
enum Verdict {
    Open,
    /// This Box's, so only its own tabs show it.
    Of(String),
    /// At this port another Box's page answers, where the tab means this
    /// computer or another one.
    Taken(String),
    /// A Box's port is being opened or let go here: whose it is will be
    /// known in a moment.
    Settling,
    /// Named like a Box's, and none of the known ones is it.
    Gone,
}

/// Whether the page of `web_box` (none: a page of no Box) may go to `url`.
/// `known` are the Boxes to find a name's among.
fn judge(url: &str, web_box: Option<&str>, claims: &[Claim], known: &[String]) -> Verdict {
    let Ok(url) = Url::parse(url) else { return Verdict::Open };
    if !matches!(url.scheme(), "http" | "https") {
        return Verdict::Open;
    }
    let name = match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            if name != "localhost" && !name.ends_with(".localhost") {
                return Verdict::Open;
            }
            name
        }
        Some(Host::Ipv4(ip)) if ip.is_loopback() || ip.is_unspecified() => "",
        Some(Host::Ipv6(ip))
            if ip.is_loopback()
                || ip.is_unspecified()
                || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback() || ip.is_unspecified()) =>
        {
            ""
        }
        _ => return Verdict::Open,
    };
    let port = url.port_or_known_default();
    let others: Vec<&Claim> =
        claims.iter().filter(|c| Some(c.port) == port && Some(c.device.as_str()) != web_box).collect();
    if let Some(claim) = others.iter().find(|c| c.settled) {
        return Verdict::Taken(claim.device.clone());
    }
    if !others.is_empty() {
        return Verdict::Settling;
    }
    let label = name.rsplit('.').nth(2).unwrap_or_default();
    if !wavex_proto::is_sandbox_preview_label(label) {
        return Verdict::Open;
    }
    let is_its = |id: &str| wavex_proto::sandbox_has_preview_label(id, label);
    if web_box.is_some_and(is_its) {
        return Verdict::Open;
    }
    let mut named = known.iter().filter(|id| is_its(id));
    match (named.next(), named.next()) {
        (Some(id), None) => Verdict::Of(id.clone()),
        _ => Verdict::Gone,
    }
}

/// The profile of a Box, where one can be kept under its id. Nothing but a
/// name made here ever becomes part of a path.
fn profile_name(device: &str) -> Option<String> {
    let plain = wavex_proto::valid_sandbox_device_id(device)
        // Windows reads two names that differ in case as one.
        && device.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let name = format!("{PROFILE_PREFIX}{device}");
    (plain && name.len() <= LONGEST_PROFILE).then_some(name)
}

/// What is kept for a Box, on disk: which workspace's it is, and whether the
/// Box is gone and the rest of it still has to go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    scope: String,
    #[serde(default)]
    gone: bool,
}

/// Where a Box's things are: the list of what is kept, the folders that hold
/// a profile's folder by its name, and the one its sites' icons are in.
#[derive(Clone, Default)]
struct Places {
    ledger: PathBuf,
    profiles: Vec<PathBuf>,
    icons: PathBuf,
}

impl Places {
    fn of_this_computer(data: &Path) -> Self {
        Self { ledger: data.join("box-web.json"), profiles: profile_folders(), icons: icons_in(&data.join("favicons")) }
    }

    /// Deletes all that is kept for `device`. Whether nothing is left.
    fn erase(&self, device: &str) -> bool {
        let Some(name) = profile_name(device) else { return true };
        let named = |root: &PathBuf| FOLDER_PREFIXES.map(|prefix| root.join(format!("{prefix}{name}")));
        let mut folders: Vec<PathBuf> = self.profiles.iter().flat_map(named).collect();
        folders.push(self.icons.join(device));
        let mut clean = true;
        for folder in folders {
            clean &= match std::fs::symlink_metadata(&folder) {
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                Ok(found) if found.is_dir() => std::fs::remove_dir_all(&folder).is_ok(),
                // Not a folder a profile was ever kept in.
                Ok(_) => true,
            };
        }
        clean
    }
}

fn icons_in(favicons: &Path) -> PathBuf {
    favicons.join("boxes")
}

/// The folders zgx keeps named profiles in, each in one of its name
/// (zgx-desktop `webview2.rs` `data_folder`, `webkitgtk.rs` `profile_directories`).
#[cfg(not(target_os = "macos"))]
fn profile_folders() -> Vec<PathBuf> {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.file_stem()?.to_string_lossy().into_owned()));
    let Some(program) = program else { return Vec::new() };
    #[cfg(windows)]
    let found = std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join(&program).join("WebView2").join("EBWebView"))
        .into_iter()
        .collect();
    #[cfg(not(windows))]
    let found = {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into()));
        [("XDG_DATA_HOME", ".local/share"), ("XDG_CACHE_HOME", ".cache")]
            .into_iter()
            .map(|(variable, usual)| {
                let base = std::env::var_os(variable).map(PathBuf::from).filter(|dir| dir.is_absolute());
                base.unwrap_or_else(|| home.join(usual)).join(&program).join("web-profiles")
            })
            .collect()
    };
    found
}

/// macOS keeps a profile where only the system can delete it, so a Box's
/// lasts as long as its tab there.
#[cfg(target_os = "macos")]
fn profile_folders() -> Vec<PathBuf> {
    Vec::new()
}

/// Which Box each page of a window is of, by the id it was made under.
type Pages = RefCell<BTreeMap<String, String>>;

#[derive(Default)]
struct BoxWeb {
    places: Places,
    kept: RefCell<BTreeMap<String, Kept>>,
    /// Which workspace's Boxes this computer keeps now, and which those are.
    here: RefCell<(String, BTreeSet<String>)>,
    /// Those that went while the app ran.
    gone: RefCell<BTreeSet<String>>,
    pages: RefCell<Vec<Weak<Pages>>>,
    said_gone: RefCell<Vec<Shared>>,
}

thread_local! {
    static BOX_WEB: Rc<BoxWeb> = {
        let places = engine::data_dir().map(|data| Places::of_this_computer(&data)).unwrap_or_default();
        let found = Rc::new(BoxWeb::open(places));
        for device in found.to_erase() {
            found.clone().erase(device);
        }
        found
    };
}

impl BoxWeb {
    fn open(places: Places) -> Self {
        let kept = std::fs::read(&places.ledger)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, Kept>>(&bytes).ok())
            .unwrap_or_default();
        let kept = kept.into_iter().filter(|(device, _)| profile_name(device).is_some()).collect();
        Self { places, kept: RefCell::new(kept), ..Self::default() }
    }

    fn to_erase(&self) -> Vec<String> {
        self.kept.borrow().iter().filter(|(_, kept)| kept.gone).map(|(device, _)| device.clone()).collect()
    }

    fn save(&self) -> bool {
        let path = &self.places.ledger;
        let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) else { return false };
        let new = path.with_extension("json.new");
        let written = serde_json::to_vec(&*self.kept.borrow()).map_err(std::io::Error::other).and_then(|bytes| {
            std::fs::create_dir_all(dir)?;
            std::fs::write(&new, bytes)?;
            std::fs::rename(&new, path)
        });
        if let Err(error) = &written {
            eprintln!("wavex-zgx: what is kept for Boxes' pages wasn't written down: {error}");
        }
        written.is_ok()
    }

    /// The name of the profile kept for `device`; none where its pages are
    /// to leave nothing behind.
    fn profile(&self, device: &str) -> Option<String> {
        let name = profile_name(device).filter(|_| !self.places.profiles.is_empty())?;
        let (scope, here) = &*self.here.borrow();
        let usable = !scope.is_empty()
            && here.contains(device)
            && !self.kept.borrow().get(device).is_some_and(|kept| kept.gone);
        usable.then_some(name)
    }

    /// The same, written down first: nothing is kept that couldn't be found
    /// again to delete it.
    fn keep(&self, device: &str) -> Option<String> {
        let name = self.profile(device)?;
        let now = Kept { scope: self.here.borrow().0.clone(), gone: false };
        let before = self.kept.borrow_mut().insert(device.to_owned(), now.clone());
        if before.as_ref() == Some(&now) || self.save() {
            return Some(name);
        }
        let mut kept = self.kept.borrow_mut();
        match before {
            Some(before) => kept.insert(device.to_owned(), before),
            None => kept.remove(device),
        };
        None
    }

    /// The engine's Boxes. Gives those that are gone and were not before.
    fn listed(&self, item: &Json) -> Vec<String> {
        let Some(boxes) = item["boxes"].as_array() else { return Vec::new() };
        let scope = item["scope"].as_str().unwrap_or_default().to_owned();
        let now: BTreeSet<String> = boxes.iter().filter_map(|b| b["deviceId"].as_str()).map(str::to_owned).collect();
        let before = self.here.replace((scope.clone(), now.clone()));
        if scope.is_empty() {
            return Vec::new();
        }
        let mut went: BTreeSet<String> =
            if before.0 == scope { before.1.difference(&now).cloned().collect() } else { BTreeSet::new() };
        for (device, kept) in self.kept.borrow_mut().iter_mut() {
            if kept.scope == scope && !kept.gone && !now.contains(device) {
                kept.gone = true;
                went.insert(device.clone());
            }
        }
        {
            let mut gone = self.gone.borrow_mut();
            gone.retain(|device| !now.contains(device));
            gone.extend(went.iter().cloned());
        }
        if !went.is_empty() {
            self.save();
        }
        went.into_iter().collect()
    }

    fn is_shown(&self, device: &str) -> bool {
        let pages = self.pages.borrow();
        pages.iter().filter_map(Weak::upgrade).any(|pages| pages.borrow().values().any(|shown| shown == device))
    }

    /// Forgets `device`, all of whose things are deleted.
    fn erased(&self, device: &str) {
        let known = self.kept.borrow_mut().remove(device).is_some();
        if known {
            self.save();
        }
    }

    /// Deletes what is kept for a Box that is gone, once no page of it is
    /// open. What can't go yet goes when the app next starts.
    fn erase(self: Rc<Self>, device: String) {
        engine::get().spawn(async move {
            for wait in ERASE_AFTER {
                zgx::timer::sleep(Duration::from_secs(wait)).await;
                if self.is_shown(&device) {
                    continue;
                }
                let (places, id) = (self.places.clone(), device.clone());
                if crate::favicons::off_thread(move || places.erase(&id)).await == Some(true) {
                    self.erased(&device);
                    return;
                }
            }
        });
    }

    fn gone_value(&self) -> Value {
        json_value(&json!(&*self.gone.borrow()))
    }
}

/// What the engine says of the Boxes, before the interface hears it.
pub fn listed(item: &Json) {
    let me = BOX_WEB.with(Rc::clone);
    let before = me.gone.borrow().clone();
    let went = me.listed(item);
    let changed = *me.gone.borrow() != before;
    if changed {
        for shared in me.said_gone.borrow().iter() {
            shared.set(me.gone_value());
        }
    }
    for device in went {
        me.clone().erase(device);
    }
}

/// Where the icons of a Box's sites are kept; none for one that keeps none.
pub fn icons(favicons: &Path, device: &str) -> Option<PathBuf> {
    BOX_WEB.with(|me| me.profile(device)).map(|_| icons_in(favicons).join(device))
}

/// Whether an error is only the guard's own refusal: nothing is broken, and
/// where the page was going is no one else's business.
pub fn refused(error: &str) -> bool {
    error.contains(KEPT_APART)
}

pub fn install(host: &ScriptHost) {
    let me = BOX_WEB.with(Rc::clone);
    me.said_gone.borrow_mut().push(host.shared("box_web_gone", me.gone_value()));
    let pages = Rc::new(Pages::default());
    me.pages.borrow_mut().retain(|pages| pages.strong_count() > 0);
    me.pages.borrow_mut().push(Rc::downgrade(&pages));

    let refusal = host.shared("box_web_refused", Value::Nil);
    let of = pages.clone();
    let count = Cell::new(0u32);
    host.web_guard(move |web, url| {
        crate::plugins::preview::guard(zgx_script::GuardKind::Web, url)?;
        let web_box = web.and_then(|web| of.borrow().get(web).cloned());
        if judge(url, web_box.as_deref(), &device_ports::claims(), &[]) == Verdict::Open {
            return Ok(());
        }
        count.set(count.get().wrapping_add(1));
        let said = json_value(&json!({ "web": web, "url": url, "n": count.get() }));
        let refusal = refusal.clone();
        // The page is in the middle of going there: nothing may move it now.
        engine::get().spawn(async move {
            refusal.set(said);
        });
        Err(format!("This address{KEPT_APART}"))
    });

    let at = me.clone();
    host.function("box_web.profile", move |device| {
        at.profile(&text(&device)).map_or(Value::Nil, |name| Value::from(name.as_str()))
    });
    let at = me.clone();
    host.function("box_web.kept", move |_| json_value(&json!(at.kept.borrow().keys().collect::<Vec<_>>())));
    let of = pages.clone();
    host.function("box_web.page", move |arg| {
        let Some(web) = field(&arg, "web") else { return Value::Nil };
        let Some(device) = field(&arg, "device") else {
            of.borrow_mut().remove(&web);
            return Value::Nil;
        };
        let profile = me.keep(&device);
        of.borrow_mut().insert(web, device);
        Value::from(profile.as_deref().unwrap_or(EPHEMERAL))
    });
    let of = pages.clone();
    host.function("box_web.closed", move |web| {
        of.borrow_mut().remove(&text(&web));
        Value::Nil
    });
    host.function("box_web.judge", move |arg| {
        let known: Vec<String> = match arg.field("devices") {
            Some(devices) => serde_json::from_str(&devices.to_json()).unwrap_or_default(),
            None => Vec::new(),
        };
        let web_box = field(&arg, "web").and_then(|web| pages.borrow().get(&web).cloned());
        let url = field(&arg, "url").unwrap_or_default();
        json_value(&match judge(&url, web_box.as_deref(), &device_ports::claims(), &known) {
            Verdict::Open => json!({ "is": "open" }),
            Verdict::Of(device) => json!({ "is": "box", "device": device }),
            Verdict::Taken(device) => json!({ "is": "taken", "device": device }),
            Verdict::Settling => json!({ "is": "settling" }),
            Verdict::Gone => json!({ "is": "gone" }),
        })
    });
}

fn field(arg: &Value, name: &str) -> Option<String> {
    arg.field(name).map(text).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "sbx-0b6d7c1e-2f0a-4c55-9d1b-7a3e5f0c9d21";
    const TWO: &str = "sbx-9a1f3c5e-7b2d-4e66-8c0a-1d2e3f4a5b6c";

    fn claim(port: u16, device: &str, settled: bool) -> Claim {
        Claim { port, device: device.into(), settled }
    }

    #[test]
    fn a_port_a_box_answers_at_opens_only_in_its_own_tabs() {
        let claims = [claim(3101, ONE, true), claim(50123, TWO, true)];
        for url in [
            "http://localhost:3101/",
            "http://LOCALHOST.:3101/a",
            "http://127.0.0.1:3101/",
            "http://127.1:3101/",
            "http://0.0.0.0:3101/",
            "http://[::1]:3101/",
            "http://[::ffff:127.0.0.1]:3101/",
            "http://a.localhost:3101/",
            "https://localhost:3101/",
        ] {
            assert_eq!(judge(url, Some(ONE), &claims, &[]), Verdict::Open, "{url}");
            for other in [None, Some(TWO)] {
                assert_eq!(judge(url, other, &claims, &[]), Verdict::Taken(ONE.into()), "{url} {other:?}");
            }
        }
        assert_eq!(judge("http://localhost:50123/", Some(ONE), &claims, &[]), Verdict::Taken(TWO.into()));
        // This computer's own pages and everyone's websites are as before.
        for url in ["http://localhost:3000/", "https://example.com:3101/", "about:blank", "data:text/html,x"] {
            for web in [None, Some(ONE)] {
                assert_eq!(judge(url, web, &claims, &[]), Verdict::Open, "{url}");
            }
        }
        assert_eq!(judge("http://localhost/", None, &[claim(80, ONE, true)], &[]), Verdict::Taken(ONE.into()));
    }

    #[test]
    fn a_port_on_its_way_is_waited_for_by_all_but_its_box() {
        let claims = [claim(3101, ONE, false)];
        assert_eq!(judge("http://localhost:3101/", None, &claims, &[]), Verdict::Settling);
        assert_eq!(judge("http://localhost:3101/", Some(TWO), &claims, &[]), Verdict::Settling);
        assert_eq!(judge("http://localhost:3101/", Some(ONE), &claims, &[]), Verdict::Open);
    }

    #[test]
    fn a_boxs_preview_opens_only_in_its_own_tabs() {
        let known = [ONE.to_owned(), TWO.to_owned()];
        let url = "http://box-0b6d7c1e2f0a.app.localhost:7331/x";
        assert_eq!(judge(url, Some(ONE), &[], &known), Verdict::Open);
        assert_eq!(judge(url, None, &[], &known), Verdict::Of(ONE.into()));
        assert_eq!(judge(url, Some(TWO), &[], &known), Verdict::Of(ONE.into()));
        assert_eq!(judge(url, None, &[], &[]), Verdict::Gone);
        for (url, verdict) in [
            ("http://x.box-0b6d7c1e2f0a.app.localhost:7331/", Verdict::Of(ONE.into())),
            ("http://macbook.app.localhost:7331/", Verdict::Open),
            ("http://macbook.box-app.localhost:7331/", Verdict::Open),
        ] {
            let said = judge(url, None, &[], &known);
            assert_eq!(said, verdict, "{url}");
        }
    }

    #[test]
    fn a_profile_is_named_by_a_box_and_nothing_else() {
        assert_eq!(profile_name(ONE).as_deref(), Some("wavex-box-sbx-0b6d7c1e-2f0a-4c55-9d1b-7a3e5f0c9d21"));
        let long = format!("sbx-{}", "a".repeat(80));
        for id in ["", "desk", "sbx-", "sbx-..", "sbx-../../x", "sbx-a/b", "sbx-a\\b", "sbx-ABC", "sbx-a.b", "cloud-1", &long] {
            assert_eq!(profile_name(id), None, "{id}");
        }
    }

    /// Places in a folder of the test's own, and never the real ones.
    fn places(dir: &Path) -> Places {
        Places {
            ledger: dir.join("data/box-web.json"),
            profiles: vec![dir.join("profiles"), dir.join("cache")],
            icons: icons_in(&dir.join("data/favicons")),
        }
    }

    fn list(scope: &str, ids: &[&str]) -> Json {
        json!({ "scope": scope, "boxes": ids.iter().map(|id| json!({ "deviceId": id })).collect::<Vec<_>>() })
    }

    #[test]
    fn deleting_a_box_deletes_its_own_profile_and_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let web = BoxWeb::open(places(dir.path()));
        web.listed(&list("a", &[ONE, TWO]));
        let fill = |path: PathBuf| {
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("Cookies"), b"x").unwrap();
            path
        };
        let (one, two) = (web.keep(ONE).unwrap(), web.keep(TWO).unwrap());
        assert_ne!(one, two);
        let its_own = [
            fill(dir.path().join("profiles").join(&one)),
            fill(dir.path().join("profiles").join(format!("WV2Profile_{one}"))),
            fill(dir.path().join("cache").join(&one)),
            fill(dir.path().join("data/favicons/boxes").join(ONE)),
        ];
        let others = [
            fill(dir.path().join("profiles").join(&two)),
            fill(dir.path().join("profiles").join(format!("WV2Profile_{two}"))),
            fill(dir.path().join("profiles/wavex-local")),
            fill(dir.path().join("profiles/WV2Profile_wavex-local")),
            fill(dir.path().join("profiles/wavex-user_1")),
            fill(dir.path().join("profiles/Default")),
            fill(dir.path().join("data/favicons/boxes").join(TWO)),
            fill(dir.path().join("data/favicons")),
        ];
        assert_eq!(web.listed(&list("a", &[TWO])), [ONE]);
        assert_eq!(web.profile(ONE), None, "nothing more is kept for it");
        assert_eq!(web.to_erase(), [ONE]);
        // What is still to go is known after a restart.
        assert_eq!(BoxWeb::open(places(dir.path())).to_erase(), [ONE]);
        assert!(web.places.erase(ONE));
        web.erased(ONE);
        for path in its_own {
            assert!(!path.exists(), "{}", path.display());
        }
        let after = BoxWeb::open(places(dir.path()));
        assert_eq!(after.kept.borrow().keys().collect::<Vec<_>>(), [TWO]);
        assert!(after.places.erase("sbx-../wavex-local"), "an id that is none names nothing");
        for path in others {
            assert!(path.join("Cookies").is_file(), "{}", path.display());
        }
    }

    #[test]
    fn only_a_list_of_its_own_workspace_says_a_box_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let web = BoxWeb::open(places(dir.path()));
        assert_eq!(web.profile(ONE), None, "before the engine has said");
        web.listed(&list("a", &[ONE]));
        web.keep(ONE).unwrap();
        for said in [list("b", &[]), list("", &[]), json!("outdated"), Json::Null] {
            assert!(web.listed(&said).is_empty(), "{said}");
        }
        assert!(web.to_erase().is_empty());
        assert_eq!(web.profile(ONE), None, "another workspace's Box keeps nothing in this one");
        // It went while the app was away, or while another workspace was open.
        let web = BoxWeb::open(places(dir.path()));
        assert_eq!(web.listed(&list("a", &[])), [ONE]);
        assert!(web.listed(&list("a", &[])).is_empty(), "said once");
    }

    #[test]
    fn a_box_kept_elsewhere_or_not_written_down_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let web = BoxWeb::open(places(dir.path()));
        web.listed(&list("a", &[ONE]));
        assert_eq!(web.keep(TWO), None);
        assert!(!dir.path().join("data").exists());
        // The list's folder can't be made where a file is.
        std::fs::write(dir.path().join("data"), b"").unwrap();
        assert_eq!(web.keep(ONE), None);
        assert!(web.kept.borrow().is_empty());
        // Nowhere to delete a profile from, as on macOS.
        let mac = BoxWeb::open(Places { profiles: Vec::new(), ..places(dir.path()) });
        mac.listed(&list("a", &[ONE]));
        assert_eq!(mac.profile(ONE), None);
        assert_eq!(mac.listed(&list("a", &[])), [ONE], "its open pages still close");
    }

    #[test]
    fn a_box_is_shown_while_any_window_has_a_page_of_it() {
        let web = BoxWeb::default();
        let window = Rc::new(Pages::default());
        web.pages.borrow_mut().push(Rc::downgrade(&window));
        window.borrow_mut().insert("panel-browser-tab1".into(), ONE.into());
        assert!(web.is_shown(ONE) && !web.is_shown(TWO));
        drop(window);
        assert!(!web.is_shown(ONE));
    }
}
