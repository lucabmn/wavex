//! Setup as the script draws it (ui/screens/onboarding): the order of its
//! steps, and the steps 3.0 added, each on the host answers a test gives it.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value, testing::TestApp};

use crate::plugins::{json_value, value_json};

/// What the script asked of the host, in order.
type Asked = Rc<RefCell<Vec<(String, Json)>>>;

fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// What a test's host says: the step setup opens on, and what the engine
/// would answer there.
struct Given {
    step: &'static str,
    /// Setup opened only for what 3.0 added (main.rs, `Opening::News`).
    news: bool,
    roster: Json,
    harnesses: Json,
    apps: Json,
    /// The agent whose save fails, by name.
    refused: Option<&'static str>,
    /// The dock as the host says it (src/dock.rs): none on a system without one.
    dock: Option<Json>,
    /// Whether Wavex starts at sign-in (src/autostart.rs): none where this build can't.
    autostart: Option<Json>,
    /// The system won't have how Wavex starts changed.
    autostart_refused: bool,
}

impl Default for Given {
    fn default() -> Self {
        Self {
            step: "signin",
            news: false,
            roster: json!({ "state": "ready", "agents": [], "groups": [] }),
            harnesses: json!({ "state": "ready", "list": [] }),
            apps: json!({ "available": false, "apps": [] }),
            refused: None,
            dock: None,
            autostart: None,
            autostart_refused: false,
        }
    }
}

fn codex(installed: bool, accounts: Json) -> Json {
    json!({ "state": "ready", "list": [{
        "id": "codex", "name": "Codex", "mark": "openai", "installed": installed, "can_install": true,
        "enabled": true, "installing": false, "login": "idle", "accounts": accounts,
    }] })
}

fn setup(given: Given, asked: &Asked) -> TestApp {
    let asked = asked.clone();
    let mut app = TestApp::new(move |runtime| {
        let host = ScriptHost::new(runtime, ui_dir().join("app.luau"));
        host.shared("onboarding.start", given.step);
        if given.news {
            host.shared("onboarding.news", true);
        }
        host.shared("roster", json_value(&given.roster));
        host.shared("agents", json_value(&given.harnesses));
        if let Some(dock) = &given.dock {
            host.shared("dock", json_value(dock));
        }
        if let Some(autostart) = &given.autostart {
            host.shared("autostart", json_value(autostart));
        }
        // The entry itself, as the host would read and write it.
        let entry = Rc::new(std::cell::Cell::new(given.autostart.as_ref().is_some_and(|a| a["on"] == true)));
        let (reads, read) = (asked.clone(), entry.clone());
        host.async_action("autostart.read", move |_| {
            reads.borrow_mut().push(("autostart.read".to_owned(), Json::Null));
            let on = Value::from(read.get());
            async move { Ok(on) }
        });
        let (sets, refused) = (asked.clone(), given.autostart_refused);
        host.async_action("autostart.set", move |on| {
            sets.borrow_mut().push(("autostart.set".to_owned(), value_json(&on)));
            let now = if refused {
                Err("refused".to_owned())
            } else {
                entry.set(on.truthy());
                Ok(Value::from(entry.get()))
            };
            async move { now }
        });
        for name in ["appearance", "agents.load", "agents.cancel", "agents.dismiss", "open_url", "app.open_main", "dock.set"] {
            let asked = asked.clone();
            host.action(name, move |args| asked.borrow_mut().push((name.to_owned(), value_json(&args))));
        }
        for (name, reply) in [
            ("integrations.connect", json!("https://connect.test/sharepoint")),
            ("account.onboarded", json!({})),
            ("agents.install", Json::Null),
            ("agents.sign_in", Json::Null),
            ("agents.set_enabled", Json::Null),
        ] {
            let asked = asked.clone();
            host.async_action(name, move |args| {
                asked.borrow_mut().push((name.to_owned(), value_json(&args)));
                let reply = json_value(&reply);
                async move { Ok(reply) }
            });
        }
        let apps = given.apps.clone();
        host.async_action("integrations.list", move |_| {
            let reply = json_value(&apps);
            async move { Ok(reply) }
        });
        let (saves, refused) = (asked.clone(), given.refused);
        host.async_action("roster.save", move |args| {
            let args = value_json(&args);
            let name = args["agent"]["name"].as_str().unwrap_or_default().to_owned();
            let reply = if refused == Some(name.as_str()) {
                Err("offline".to_owned())
            } else {
                saves.borrow_mut().push(("roster.save".to_owned(), args));
                Ok(json_value(&json!({ "id": format!("made-{}", name.to_lowercase()), "name": name })))
            };
            async move { reply }
        });
        host
    });
    app.ui.scene.borrow_mut().resize(800., 520.);
    app.frames(40);
    assert_eq!(app.error(), None, "setup failed to load");
    app
}

/// What the scripts were warned about in setup's own files.
fn warned(app: &TestApp) -> Vec<String> {
    const OWN: [&str; 11] = [
        "dock.luau",
        "autostart.luau",
        "purpose.luau",
        "voice.luau",
        "team.luau",
        "tick.luau",
        "harness_card.luau",
        "integration_apps.luau",
        "integrations.luau",
        "onboarding/",
        "onboarding\\",
    ];
    app.host
        .warnings()
        .into_iter()
        .filter(|w| w.contains("design lint") || OWN.iter().any(|file| w.contains(file)))
        .collect()
}

fn has(app: &mut TestApp, text: &str) -> bool {
    app.texts().iter().any(|t| t == text)
}

/// The agents the script asked the host to make, by name, with whether each is the chief.
fn made(asked: &Asked) -> Vec<(String, bool)> {
    asked
        .borrow()
        .iter()
        .filter(|(name, _)| name == "roster.save")
        .map(|(_, args)| {
            assert!(args["id"].is_null(), "a new agent has no id yet: {args}");
            let agent = &args["agent"];
            assert!(agent["role"].as_str().is_some_and(|r| !r.is_empty()), "{agent}");
            assert!(agent["instructions"].as_str().is_some_and(|i| !i.is_empty()), "{agent}");
            (agent["name"].as_str().unwrap_or_default().to_owned(), agent["chief"].as_bool().unwrap_or(false))
        })
        .collect()
}

fn named(list: &[(&str, bool)]) -> Vec<(String, bool)> {
    list.iter().map(|(name, chief)| ((*name).to_owned(), *chief)).collect()
}

/// The rail's steps, top to bottom.
fn rail(app: &mut TestApp) -> Vec<String> {
    const STEPS: [&str; 14] = [
        "Account",
        "Appearance",
        "Purpose",
        "Username",
        "Member card",
        "Organization",
        "Teammates",
        "GitHub",
        "Agents",
        "Voice",
        "Integrations",
        "Starting team",
        "Dock",
        "Ready",
    ];
    let texts = app.texts();
    STEPS.iter().filter(|step| texts.iter().any(|t| t == *step)).map(|step| (*step).to_owned()).collect()
}

#[test]
fn the_setup_order_luau_suite_passes() {
    let filter = "setup goes through its steps in order for every kind of account";
    let mut said = Vec::new();
    let report = zgx_script::test_runner::run(&ui_dir(), Some(filter), |outcome| {
        if let Some(failure) = &outcome.failure {
            said.push(format!("{}: {failure}", outcome.name));
        }
    })
    .expect("the setup suite runs");
    assert!(!report.outcomes.is_empty(), "no test matched {filter:?}");
    assert_eq!(report.failed(), 0, "{}", said.join("\n"));
}

#[test]
fn what_wavex_is_for_leaves_steps_out_of_the_rail_as_it_is_answered() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "purpose", ..Given::default() }, &asked);
    assert!(has(&mut app, "What will you use Wavex for?"), "{:?}", app.texts());
    let all = ["Account", "Appearance", "Purpose", "Agents", "Voice", "Integrations", "Starting team", "Ready"];
    assert_eq!(rail(&mut app), all, "unanswered, every step is in");
    assert!(app.find("role:button \"Skip for now\"").is_some(), "{}", app.tree());

    app.click("role:switch \"Building software\"");
    app.frames(40);
    assert_eq!(rail(&mut app), ["Account", "Appearance", "Purpose", "Agents", "Voice", "Starting team", "Ready"]);
    assert!(app.find("role:button \"Skip for now\"").is_none(), "an answer is continued with:\n{}", app.tree());

    app.click("role:switch \"Assistants for everyday work\"");
    app.frames(40);
    assert_eq!(rail(&mut app), all);

    app.click("role:button \"Continue\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(!has(&mut app, "What will you use Wavex for?"), "Continue went on: {:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn onboarding_skips_a_preferred_computer_that_does_not_run_agents() {
    let asked = Asked::default();
    let mut app = setup(Given { step: "agents", ..Given::default() }, &asked);
    app.host.shared("sessions", Value::Nil).set(json_value(&json!({
        "state": "ready", "here": "local", "chats": [], "devices": [
            {"id": "local", "here": true, "online": true, "platform": "windows", "agents": true},
            {"id": "older", "here": false, "online": true, "platform": "linux", "agents": false, "placement": "preferred"}
        ]
    })));
    app.frames(20);
    app.click("role:button \"Create 3 agents\"");
    assert!(app.wait_until(|app| has(app, "Your team is ready")));
    let saves = asked_for(&asked, "roster.save");
    assert_eq!(saves.len(), 3);
    for save in saves {
        assert_eq!(save["agent"]["homeDeviceId"], "local");
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_starting_team_is_made_when_the_person_says_so_and_only_once() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "agents", ..Given::default() }, &asked);
    assert!(has(&mut app, "Start with a team"), "{:?}", app.texts());
    for agent in ["Chief", "Research", "Developer", "Office"] {
        assert!(app.find(&format!("role:switch \"{agent}\"")).is_some(), "no switch for {agent}:\n{}", app.tree());
    }
    assert!(made(&asked).is_empty(), "showing the step makes no one");

    // Unanswered, the offer is a chief, Research and Developer. The person adds Office and drops the chief.
    assert!(app.find("role:button \"Create 3 agents\"").is_some(), "{}", app.tree());
    app.click("role:switch \"Office\"");
    app.click("role:switch \"Chief\"");
    app.frames(20);
    assert!(made(&asked).is_empty(), "switching makes no one");
    app.click("role:button \"Create 3 agents\"");
    assert!(app.wait_until(|app| has(app, "Your team is ready")), "{:?} {:?}", app.error(), app.texts());
    assert_eq!(made(&asked), named(&[("Research", false), ("Developer", false), ("Office", false)]));

    // The step is settled: Continue goes on and makes no one again.
    assert!(app.find("role:button \"Skip for now\"").is_none(), "{}", app.tree());
    app.click("role:button \"Continue\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "You're all set"), "{:?}", app.texts());
    app.click("role:button \"Back\"");
    app.frames(40);
    assert!(has(&mut app, "Your team is ready"), "{:?}", app.texts());
    assert!(app.find("role:switch \"Research\"").is_none(), "nothing is offered a second time:\n{}", app.tree());
    assert_eq!(made(&asked).len(), 3);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_chief_is_made_first_and_a_failure_leaves_only_the_rest_to_try_again() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "agents", refused: Some("Research"), ..Given::default() }, &asked);
    app.click("role:button \"Create 3 agents\"");
    assert!(app.wait_until(|app| app.find("role:button \"Try again\"").is_some()), "{:?} {:?}", app.error(), app.texts());
    assert_eq!(made(&asked), named(&[("Chief", true)]), "the chief first, and no one past the failure");
    assert!(app.texts().iter().any(|t| t.starts_with("Couldn't create Research.")), "{:?}", app.texts());
    assert!(app.find("role:switch \"Chief\"").is_none(), "the one that is made stays made:\n{}", app.tree());

    // The person gives up on Research: trying again makes Developer, and the chief isn't made twice.
    app.click("role:switch \"Research\"");
    app.frames(20);
    app.click("role:button \"Try again\"");
    assert!(app.wait_until(|app| has(app, "Your team is ready")), "{:?} {:?}", app.error(), app.texts());
    assert_eq!(made(&asked), named(&[("Chief", true), ("Developer", false)]));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn someone_with_agents_sees_them_and_is_offered_no_second_set() {
    let asked: Asked = Rc::default();
    let roster = json!({ "state": "ready", "groups": [], "agents": [
        { "id": "inbox", "name": "Inbox", "role": "Sorts the mail", "homeDeviceId": "d1" },
        { "id": "ada", "name": "Ada", "role": "Runs the team", "chief": true, "homeDeviceId": "d1" },
        { "id": "old", "name": "Retired", "archived": true, "homeDeviceId": "d1" },
    ] });
    let mut app = setup(Given { step: "agents", roster, ..Given::default() }, &asked);
    assert!(has(&mut app, "Your team is here"), "{:?}", app.texts());
    assert!(has(&mut app, "Ada") && has(&mut app, "Inbox") && !has(&mut app, "Retired"), "{:?}", app.texts());
    assert!(app.find("role:switch \"Research\"").is_none(), "{}", app.tree());
    assert!(app.find("role:button \"Skip for now\"").is_none(), "{}", app.tree());
    app.click("role:button \"Continue\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "You're all set"), "{:?}", app.texts());
    assert!(made(&asked).is_empty());
}

#[test]
fn no_team_is_offered_until_the_roster_is_known() {
    let asked: Asked = Rc::default();
    let roster = json!({ "state": "loading", "agents": [], "groups": [] });
    let mut app = setup(Given { step: "agents", roster, ..Given::default() }, &asked);
    assert!(has(&mut app, "Looking for your agents…"), "{:?}", app.texts());
    assert!(app.find("role:switch \"Research\"").is_none(), "{}", app.tree());
    // It can still be passed over.
    app.click("role:button \"Skip for now\"");
    app.frames(40);
    assert!(has(&mut app, "You're all set"), "{:?}", app.texts());
    assert!(made(&asked).is_empty());
}

#[test]
fn voice_is_ready_with_codex_signed_in_to_chatgpt_and_says_what_is_missing_otherwise() {
    let asked: Asked = Rc::default();
    let chatgpt = json!([{ "id": "c1", "email": "ada@example.com", "plan": "Pro", "session": 0.1, "week": 0.2, "active": true, "key": false }]);
    let mut app = setup(Given { step: "voice", harnesses: codex(true, chatgpt), ..Given::default() }, &asked);
    assert!(has(&mut app, "Voice is ready"), "{:?}", app.texts());
    assert!(has(&mut app, "Codex is signed in with ChatGPT as ada@example.com."), "{:?}", app.texts());
    assert!(app.find("role:button \"Skip for now\"").is_none(), "{}", app.tree());
    assert!(asked.borrow().iter().any(|(name, _)| name == "agents.load"), "the step asks how Codex stands");

    // A key reaches Codex's models but not the one that speaks.
    let key = json!([{ "id": "k1", "email": "sk-…abcd", "plan": "", "session": 0.0, "week": 0.0, "active": true, "key": true }]);
    let mut app = setup(Given { step: "voice", harnesses: codex(true, key), ..Given::default() }, &asked);
    assert!(has(&mut app, "Voice runs on Codex, signed in with ChatGPT. Sign in below and you can call any agent."), "{:?}", app.texts());
    assert!(!has(&mut app, "Voice is ready"));
    assert!(app.find("role:button \"Skip for now\"").is_some(), "{}", app.tree());

    let mut app = setup(Given { step: "voice", harnesses: codex(false, json!([])), ..Given::default() }, &asked);
    assert!(has(&mut app, "Voice runs on Codex, signed in with ChatGPT. Codex isn't on this computer yet."), "{:?}", app.texts());

    // Nothing here places a call.
    assert!(asked.borrow().iter().all(|(name, _)| name != "voice.call"), "{:?}", asked.borrow());
    app.click("role:button \"Skip for now\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(!has(&mut app, "Talk to your agents"), "Skip went on: {:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_app_is_connected_from_setup_and_the_step_says_so_where_there_are_none() {
    let asked: Asked = Rc::default();
    let apps = json!({ "available": true, "apps": [
        { "id": "outlook", "name": "Outlook", "connection": { "id": "ca_1", "state": "connected" } },
        { "id": "sharepoint", "name": "SharePoint" },
    ] });
    let mut app = setup(Given { step: "integrations", apps, ..Given::default() }, &asked);
    assert!(app.wait_until(|app| has(app, "SharePoint")), "{:?} {:?}", app.error(), app.texts());
    assert!(has(&mut app, "Connect your apps") && has(&mut app, "Outlook"), "{:?}", app.texts());
    // Disconnecting is Settings' to offer.
    assert!(app.find("role:button \"Disconnect\"").is_none(), "{}", app.tree());
    app.click("role:button \"Connect\"");
    assert!(
        app.wait_until(|_| asked.borrow().iter().any(|(name, _)| name == "open_url")),
        "{:?} {:?}",
        app.error(),
        asked.borrow()
    );
    let asked_now = asked.borrow().clone();
    assert!(asked_now.contains(&("integrations.connect".to_owned(), json!({ "app": "sharepoint" }))), "{asked_now:?}");
    assert!(asked_now.contains(&("open_url".to_owned(), json!("https://connect.test/sharepoint"))), "{asked_now:?}");

    // Signed out, there is nothing to connect: the step says why and lets the person on.
    let mut app = setup(Given { step: "integrations", ..Given::default() }, &asked);
    assert!(app.wait_until(|app| has(app, "Sign in to connect apps")), "{:?} {:?}", app.error(), app.texts());
    assert!(app.find("role:button \"Skip for now\"").is_none(), "{}", app.tree());
    app.click("role:button \"Continue\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "Start with a team"), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn someone_who_finished_setup_before_3_0_lands_on_what_is_new() {
    let asked: Asked = Rc::default();
    // No session: the short pass asks for no sign-in, and starts at the first new step.
    let mut app = setup(Given { news: true, ..Given::default() }, &asked);
    assert!(app.wait_until(|app| has(app, "What will you use Wavex for?")), "{:?} {:?}", app.error(), app.texts());
    assert_eq!(rail(&mut app), ["Account", "Purpose", "Voice", "Integrations", "Starting team", "Ready"]);

    for (skipped, next) in [
        ("What will you use Wavex for?", "Talk to your agents"),
        ("Talk to your agents", "Connect your apps"),
    ] {
        assert!(has(&mut app, skipped), "{:?}", app.texts());
        app.click("role:button \"Skip for now\"");
        assert!(app.wait_until(|app| has(app, next)), "after {skipped}: {:?} {:?}", app.error(), app.texts());
        // The step before is still leaving: let it go before pressing anything on this one.
        app.frames(40);
    }
    assert!(app.wait_until(|app| has(app, "Sign in to connect apps")), "{:?}", app.texts());
    app.click("role:button \"Continue\"");
    assert!(app.wait_until(|app| has(app, "Start with a team")), "{:?} {:?}", app.error(), app.texts());
    app.frames(40);
    app.click("role:button \"Skip for now\"");
    assert!(app.wait_until(|app| has(app, "You're all set")), "{:?} {:?}", app.error(), app.texts());
    app.frames(40);
    app.click("role:button \"Open Wavex\"");
    app.frames(10);
    assert!(asked.borrow().iter().any(|(name, _)| name == "app.open_main"), "{:?}", asked.borrow());
    assert!(made(&asked).is_empty(), "every step was passed over, and no one was made");
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// Whether the switch named `label` is on, as the window's tree says it; none if there is no such switch.
fn switched(app: &mut TestApp, label: &str) -> Option<bool> {
    let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, None, &options);
    let tree = zgx_script::driver::tree_lines_text(&lines, hidden);
    let named = format!("\"{label}\"");
    tree.lines().find(|line| line.contains("switch") && line.contains(&named)).map(|line| line.contains(" checked"))
}

/// What the script asked under `name`, in order.
fn asked_for(asked: &Asked, name: &str) -> Vec<Json> {
    asked.borrow().iter().filter(|(said, _)| said == name).map(|(_, with)| with.clone()).collect()
}

const DOCK_SWITCH: &str = "Show the agent dock";
const AUTOSTART_SWITCH: &str = "Start Wavex when you sign in";

fn a_dock(on: bool) -> Option<Json> {
    Some(json!({ "on": on, "available": true }))
}

fn an_autostart(on: bool) -> Option<Json> {
    Some(json!({ "on": on, "available": true }))
}

#[test]
fn the_dock_is_shown_and_offered_and_stays_off_until_the_person_turns_it_on() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "dock", dock: a_dock(false), autostart: an_autostart(false), ..Given::default() }, &asked);
    assert!(has(&mut app, "Keep your agents in view"), "{:?}", app.texts());
    assert!(app.find("#onboarding-dock-picture").is_some(), "the step shows the dock:\n{}", app.tree());
    assert_eq!(rail(&mut app), ["Account", "Appearance", "Purpose", "Agents", "Voice", "Integrations", "Starting team", "Dock", "Ready"]);

    // Showing the step turns nothing on: it only asks how the start at sign-in stands.
    assert_eq!(switched(&mut app, DOCK_SWITCH), Some(false), "{}", app.tree());
    assert_eq!(switched(&mut app, AUTOSTART_SWITCH), Some(false), "{}", app.tree());
    assert!(asked_for(&asked, "dock.set").is_empty() && asked_for(&asked, "autostart.set").is_empty(), "{:?}", asked.borrow());
    assert_eq!(asked_for(&asked, "autostart.read").len(), 1, "{:?}", asked.borrow());

    app.click(&format!("role:switch \"{DOCK_SWITCH}\""));
    app.frames(10);
    assert_eq!(asked_for(&asked, "dock.set"), [json!(true)]);
    app.click(&format!("role:switch \"{AUTOSTART_SWITCH}\""));
    assert!(app.wait_until(|_| !asked_for(&asked, "autostart.set").is_empty()), "{:?} {:?}", app.error(), asked.borrow());
    app.frames(10);
    assert_eq!(asked_for(&asked, "autostart.set"), [json!(true)]);
    assert_eq!(switched(&mut app, AUTOSTART_SWITCH), Some(true), "{}", app.tree());

    // Continue goes on whatever was chosen, and asks for nothing more.
    app.click("role:button \"Continue\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "You're all set"), "{:?}", app.texts());
    assert_eq!(asked_for(&asked, "dock.set").len(), 1);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_dock_step_passed_untouched_leaves_the_dock_off() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "dock", dock: a_dock(false), autostart: an_autostart(true), ..Given::default() }, &asked);
    // The start at sign-in is shown as it stands (the installer turned it on); the dock is off.
    assert_eq!(switched(&mut app, DOCK_SWITCH), Some(false), "{}", app.tree());
    assert_eq!(switched(&mut app, AUTOSTART_SWITCH), Some(true), "{}", app.tree());
    app.click("role:button \"Continue\"");
    app.frames(40);
    assert!(has(&mut app, "You're all set"), "{:?}", app.texts());
    assert!(asked_for(&asked, "dock.set").is_empty() && asked_for(&asked, "autostart.set").is_empty(), "{:?}", asked.borrow());
    // Back shows it again, and asks the system once more how the start stands: it can change outside Wavex.
    app.click("role:button \"Back\"");
    app.frames(40);
    assert!(has(&mut app, "Keep your agents in view"), "{:?}", app.texts());
    assert_eq!(asked_for(&asked, "autostart.read").len(), 2, "{:?}", asked.borrow());
}

#[test]
fn a_build_that_cant_start_at_sign_in_offers_the_dock_alone() {
    let asked: Asked = Rc::default();
    // macOS, and a development build: a dock, and no start at sign-in to offer.
    let mut app = setup(Given { step: "dock", dock: a_dock(true), ..Given::default() }, &asked);
    assert_eq!(switched(&mut app, DOCK_SWITCH), Some(true), "a dock that is on shows as on:\n{}", app.tree());
    assert_eq!(switched(&mut app, AUTOSTART_SWITCH), None, "{}", app.tree());
    assert!(asked_for(&asked, "autostart.read").is_empty(), "nothing is asked of a system that has no answer");
    app.click(&format!("role:switch \"{DOCK_SWITCH}\""));
    app.frames(10);
    assert_eq!(asked_for(&asked, "dock.set"), [json!(false)]);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_start_at_sign_in_the_system_refuses_goes_back_and_says_so() {
    let asked: Asked = Rc::default();
    let given = Given { step: "dock", dock: a_dock(false), autostart: an_autostart(false), autostart_refused: true, ..Given::default() };
    let mut app = setup(given, &asked);
    app.click(&format!("role:switch \"{AUTOSTART_SWITCH}\""));
    // Setup has no toasts: the row says it, where it said what the switch does.
    assert!(app.wait_until(|app| has(app, "Wavex couldn't change this setting. Check your computer's login settings.")), "{:?} {:?}", app.error(), app.texts());
    assert!(!has(&mut app, "Wavex starts in the background, so your routines run after a restart."), "{:?}", app.texts());
    assert_eq!(switched(&mut app, AUTOSTART_SWITCH), Some(false), "{}", app.tree());
    assert_eq!(asked_for(&asked, "autostart.set"), [json!(true)]);
    assert_eq!(app.error(), None);
}

#[test]
fn a_system_without_a_dock_has_no_step_for_it() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { step: "agents", ..Given::default() }, &asked);
    assert!(!rail(&mut app).contains(&"Dock".to_owned()), "{:?}", rail(&mut app));
    app.click("role:button \"Skip for now\"");
    app.frames(40);
    assert!(has(&mut app, "You're all set"), "the team is followed by the end: {:?}", app.texts());
    // With one, the team is followed by the dock.
    let mut app = setup(Given { step: "agents", dock: a_dock(false), ..Given::default() }, &asked);
    app.click("role:button \"Skip for now\"");
    app.frames(40);
    assert!(has(&mut app, "Keep your agents in view"), "{:?}", app.texts());
}

#[test]
fn someone_who_finished_setup_before_3_0_is_shown_the_dock_too() {
    let asked: Asked = Rc::default();
    let mut app = setup(Given { news: true, dock: a_dock(false), autostart: an_autostart(false), ..Given::default() }, &asked);
    assert!(app.wait_until(|app| has(app, "What will you use Wavex for?")), "{:?} {:?}", app.error(), app.texts());
    assert_eq!(rail(&mut app), ["Account", "Purpose", "Voice", "Integrations", "Starting team", "Dock", "Ready"]);
}
