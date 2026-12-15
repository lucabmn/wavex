use std::{cell::RefCell, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_script::testing::TestApp;

use super::*;

const AT: i64 = 1_800_000_000;

fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).expect("a moment").to_rfc3339()
}

/// A team as the engine says it: one agent with a chat of the member's and
/// one the agent started from it, a device that signed in and one expected.
fn said() -> Json {
    json!({
        "orgId": "org-1",
        "memberId": "u-mara",
        "revision": 7,
        "access": { "state": "member" },
        "synced": true,
        "role": "admin",
        "agents": [{
            "id": "t-atlas",
            "name": "Atlas",
            "homeDeviceId": "tdev-1",
            "right": "use",
            "canChat": true,
            "canManage": false,
            "consented": true,
            "consentedAtMs": 1_700_000_000_123_i64,
            "integrationsKnown": false,
            "canCall": false,
            "somethingNew": { "kept": true },
            "chats": [
                { "id": "tc-1", "title": "Q3 numbers", "threadId": "tc-1", "readOnly": false, "createdAt": stamp(AT - 900), "lastMessageAt": stamp(AT - 60) },
                { "id": "tc-2", "title": "Sources", "threadId": "tc-1", "readOnly": true, "readOnlyReason": "startedByAgent", "memberName": "Mara", "createdAt": stamp(AT - 800) },
            ],
        }],
        "groups": [{ "id": "desk", "name": "Desk" }],
        "devices": [{ "id": "tdev-1", "name": "Team box", "platform": "linux", "version": "3.0.0", "lastSeenAt": stamp(AT - 5) }],
        "deviceRecords": [
            { "deviceId": "tdev-1", "name": "Rack 1", "enrolled": true, "createdAt": 1_700_000_000_000_i64 },
            { "deviceId": "tdev-2", "enrolled": false, "createdAt": 1_700_000_500_000_i64 },
        ],
        "grants": [{ "agentId": "t-atlas", "memberId": "everyone", "level": "use" }],
        "sessions": [],
    })
}

#[test]
fn nothing_is_shown_of_a_team_until_the_engine_said_something() {
    let shown = shown(&Json::Null, AT);
    assert_eq!((shown["state"].as_str(), shown["access"].as_str()), (Some("loading"), Some("none")));
    assert_eq!((shown["agents"].clone(), shown["devices"].clone(), shown["admin"].clone()), (json!([]), json!([]), json!(false)));
}

#[test]
fn a_team_is_shown_as_the_engine_said_it_with_its_chats_as_rows() {
    let shown = shown(&said(), AT);
    assert_eq!((shown["state"].as_str(), shown["access"].as_str(), shown["synced"].as_bool(), shown["admin"].as_bool()), (Some("ready"), Some("member"), Some(true), Some(true)));
    assert_eq!((shown["org"].as_str(), shown["member"].as_str()), (Some("org-1"), Some("u-mara")));
    let atlas = &shown["agents"][0];
    // What the engine says of a right is passed on as said, and so is what this build doesn't know yet.
    assert_eq!((atlas["canChat"].clone(), atlas["canManage"].clone(), atlas["right"].clone()), (json!(true), json!(false), json!("use")));
    assert_eq!(atlas["somethingNew"], json!({ "kept": true }));
    assert_eq!(atlas["consentedAt"], json!(1_700_000_000), "seconds, as a script counts them");
    assert!(atlas.get("consentedAtMs").is_none());
    let own = &atlas["chats"][0];
    assert_eq!((own["id"].as_str(), own["agent"].as_str(), own["thread"].as_str()), (Some("tc-1"), Some("t-atlas"), Some("tc-1")));
    assert_eq!((own["readOnly"].clone(), own["archived"].clone(), own["created"].clone(), own["updated"].clone()), (json!(false), json!(false), json!(AT - 900), json!(AT - 60)));
    let child = &atlas["chats"][1];
    assert_eq!((child["thread"].as_str(), child["readOnly"].as_bool(), child["memberName"].as_str()), (Some("tc-1"), Some(true), Some("Mara")));
    // Why nothing is written to it is passed on where the engine says, and left out where it doesn't.
    assert_eq!(child["readOnlyReason"], json!("startedByAgent"));
    assert!(own.get("readOnlyReason").is_none(), "{own}");
    assert_eq!(child["updated"], json!(AT - 800), "a chat nothing was said in is as old as it is");
    assert_eq!(shown["grants"], said()["grants"]);
    assert_eq!(shown["groups"], said()["groups"]);
}

#[test]
fn a_member_closed_out_is_told_why_in_the_teams_words() {
    let mut now = said();
    now["access"] = json!({ "state": "closedOut", "reason": "You were removed from this organization" });
    let shown = shown(&now, AT);
    assert_eq!((shown["access"].as_str(), shown["reason"].as_str()), (Some("closed"), Some("You were removed from this organization")));
    now["access"] = json!({ "state": "noTeam" });
    assert_eq!(super::shown(&now, AT)["access"], json!("none"));
}

#[test]
fn the_teams_devices_are_one_list_of_what_the_edge_keeps_and_what_each_says() {
    let devices = devices_shown(&said(), AT);
    let devices = devices.as_array().expect("a list");
    assert_eq!(devices.len(), 2);
    let (box1, expected) = (&devices[0], &devices[1]);
    assert_eq!((box1["id"].as_str(), box1["name"].as_str(), box1["enrolled"].as_bool()), (Some("tdev-1"), Some("Rack 1"), Some(true)), "the name the admin gave it");
    assert_eq!((box1["platform"].as_str(), box1["version"].as_str(), box1["online"].as_bool()), (Some("linux"), Some("3.0.0"), Some(true)));
    assert_eq!(box1["created"], json!(1_700_000_000));
    assert_eq!((expected["id"].as_str(), expected["enrolled"].as_bool()), (Some("tdev-2"), Some(false)));
    assert!(expected.get("online").is_none() && expected.get("name").is_none(), "nothing says whether one still expected can be reached: {expected}");

    // A member is told only where the agents they may see run: no record, and the device as it says itself.
    let mut now = said();
    now["deviceRecords"] = json!([]);
    now["devices"][0]["lastSeenAt"] = json!(stamp(AT - ONLINE_SECS - 30));
    let devices = devices_shown(&now, AT);
    assert_eq!((devices[0]["name"].as_str(), devices[0]["enrolled"].as_bool(), devices[0]["online"].as_bool()), (Some("Team box"), Some(true), Some(false)));
    assert_eq!(devices[0]["seen"], json!(AT - ONLINE_SECS - 30));
    assert!(devices[0].get("listed").is_none());

    // An engine that says which devices it heard from just now is taken at its word, however long ago one was seen.
    now["liveDevices"] = json!(["tdev-1"]);
    assert_eq!(devices_shown(&now, AT)[0]["online"], json!(true));
    now["liveDevices"] = json!([]);
    now["devices"][0]["lastSeenAt"] = json!(stamp(AT - 5));
    let devices = devices_shown(&now, AT);
    assert_eq!((devices[0]["online"].clone(), devices[0]["seen"].clone()), (json!(false), json!(AT - 5)));
    // Not heard from isn't away: before the team's view is in step nothing is said of it but when it was last seen.
    now["synced"] = json!(false);
    let devices = devices_shown(&now, AT);
    assert!(devices[0].get("online").is_none(), "{}", devices[0]);
    assert_eq!(devices[0]["seen"], json!(AT - 5));
}

#[test]
fn a_teams_chats_are_marked_so_nothing_is_asked_of_the_machine_they_run_on() {
    let rows = chat_rows(&said());
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["team"] == true), "{rows:?}");
    assert_eq!(rows[1]["id"], json!("tc-2"));
}

#[test]
fn an_agents_patch_never_names_what_only_a_persons_own_agent_has() {
    let patch = agent_asked(json!({
        "name": "Atlas", "role": " ", "groupId": "", "config": "", "voice": "cedar", "place": "sandbox", "chief": true, "mainChatId": "x",
        "homeDeviceId": "tdev-1", "allowedIntegrations": {}, "allowedServers": ["linear"],
    }));
    assert_eq!(patch, json!({
        "name": "Atlas", "role": null, "groupId": null, "config": null,
        "homeDeviceId": "tdev-1", "allowedIntegrations": [], "allowedServers": ["linear"],
    }));
}

#[test]
fn the_line_that_signs_a_device_in_is_a_command_to_paste_in_any_shell() {
    // What the edge issues: `{org}.team-{org}.{device}.{code}`, the code in base64url. Bare, it is one word to cmd, PowerShell, bash and zsh alike.
    let enroll = "org_01HZX4T9.team-org_01HZX4T9.tdev-4f1c9a27-d0b8-4e6f-9a1c-2d3e4f5a6b7c.Qm9v_dHN0-cmFw";
    assert_eq!(login_command(enroll), format!("wavex login --code {enroll}"));
    // Anything else in it is quoted the one way all four read alike, never in single quotes cmd keeps as part of the word.
    assert_eq!(login_command("a b"), "wavex login --code \"a b\"");
    assert_eq!(login_command("-x.y"), "wavex login --code \"-x.y\"", "a line that would read as an option");
    assert_eq!(login_command(""), "wavex login --code \"\"");
    let added = added_device_shown(&json!({ "deviceId": "tdev-3", "name": "Rack 2", "enrolled": false, "createdAt": 1_700_000_000_000_i64, "enroll": "org-1.team-org-1.tdev-3.wxe_abc", "expiresAt": 1_700_000_900_000_i64 }));
    assert_eq!(added, json!({ "id": "tdev-3", "name": "Rack 2", "enrolled": false, "created": 1_700_000_000, "command": "wavex login --code org-1.team-org-1.tdev-3.wxe_abc", "expires": 1_700_000_900 }));
}

#[test]
fn a_member_the_team_names_by_no_id_is_shown_without_one() {
    let named = member_shown(&json!({ "id": "m-1", "memberId": "u-1", "name": "Mara Lindqvist", "email": "mara@example.test", "role": "admin", "you": true }));
    assert_eq!(named, json!({ "id": "m-1", "memberId": "u-1", "name": "Mara Lindqvist", "email": "mara@example.test", "role": "admin", "you": true }));
    let by_user = member_shown(&json!({ "id": "m-2", "userId": "u-2", "name": "Jonas Petrov" }));
    assert_eq!((by_user["memberId"].as_str(), by_user["you"].as_bool()), (Some("u-2"), Some(false)));
    let unnamed = member_shown(&json!({ "id": "m-3", "memberId": "", "name": "Ines Okafor" }));
    assert!(unnamed.get("memberId").is_none(), "{unnamed}");
}

type Asked = Rc<RefCell<Vec<(String, Json)>>>;

thread_local! {
    /// The sentence the team refuses everything with, in the test that is running.
    static REFUSED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The organizations the account names, in the test that is running.
    static ORGS: RefCell<Json> = RefCell::new(northwind());
    /// What each of the team's devices answers when asked what it offers, in the test that is running: its harnesses, or the team's sentence for why it can't be asked. One not named here isn't connected.
    static OFFERS: RefCell<Vec<(String, Result<Json, String>)>> = RefCell::new(Vec::new());
}

const OFFLINE: &str = "The team's device isn't connected right now, so it can't be asked. Try again once it is online";

/// What the team's box offers: two harnesses that run a member's chat, and one that knows only full access.
fn box_offers() -> Json {
    json!([
        { "id": "claude-code", "label": "Claude Code", "fits": true },
        { "id": "codex", "label": "Codex", "fits": true },
        { "id": "yolo", "label": "Yolo", "fits": false },
    ])
}

fn box_models(harness: &str) -> Json {
    match harness {
        "codex" => json!([{ "id": "gpt-5.5", "label": "GPT-5.5" }]),
        _ => json!([{ "id": "opus", "label": "Opus" }, { "id": "sonnet", "label": "Sonnet" }]),
    }
}

fn offers(of: &[(&str, Result<Json, String>)]) {
    OFFERS.with(|offers| *offers.borrow_mut() = of.iter().map(|(device, said)| ((*device).to_owned(), said.clone())).collect());
}

/// The team's organization as the account lists it, beside another of the person's.
fn northwind() -> Json {
    json!([
        { "id": "om_1", "organization_id": "org-1", "name": " Northwind ", "role": "admin" },
        { "id": "om_2", "organization_id": "org-2", "name": "Elsewhere", "role": "member" },
    ])
}

fn members() -> Json {
    json!([
        { "id": "m-mara", "memberId": "u-mara", "name": "Mara Lindqvist", "email": "mara@example.test", "role": "admin", "you": true },
        { "id": "m-jonas", "memberId": "u-jonas", "name": "Jonas Petrov", "email": "jonas@example.test", "role": "member", "you": false },
        { "id": "m-ines", "name": "Ines Okafor", "email": "ines@example.test", "role": "member", "you": false },
    ])
}

/// The agents pages with a team in them (ui/team_page_fixture.luau), and a team that answers.
fn pages(asked: Asked, listed: Json) -> TestApp {
    pages_in(asked, listed, false)
}

/// The same, in a window or not: a window has a clipboard a test reads through the app's `desktop`.
fn pages_in(asked: Asked, listed: Json, window: bool) -> TestApp {
    REFUSED.with(|refused| *refused.borrow_mut() = None);
    offers(&[("tdev-1", Ok(box_offers()))]);
    crate::roster::tests::pages_at("ui/team_page_fixture.luau", asked, listed, window, |host, asked| {
        // Where a link and a toast's click lead: the app's own way in.
        crate::links::install(host);
        let named = asked.clone();
        host.async_action("account.orgs", move |_| {
            named.borrow_mut().push(("account.orgs".to_owned(), Json::Null));
            let reply = json_value(&ORGS.with(|orgs| orgs.borrow().clone()));
            async move { Ok(reply) }
        });
        // What a team's device offers, as each device of the test answers.
        let heard = asked.clone();
        host.async_action("team.device_harnesses", move |args| {
            let args = value_json(&args);
            heard.borrow_mut().push(("team.device_harnesses".to_owned(), args.clone()));
            let device = args["device"].as_str().unwrap_or_default().to_owned();
            let said = OFFERS.with(|offers| offers.borrow().iter().find(|(d, _)| *d == device).map(|(_, said)| said.clone()));
            let reply = said.unwrap_or_else(|| Err(OFFLINE.to_owned())).map(|list| json_value(&list));
            async move { reply }
        });
        let heard = asked.clone();
        host.async_action("team.device_models", move |args| {
            let args = value_json(&args);
            heard.borrow_mut().push(("team.device_models".to_owned(), args.clone()));
            let device = args["device"].as_str().unwrap_or_default().to_owned();
            let reachable = OFFERS.with(|offers| offers.borrow().iter().any(|(d, said)| *d == device && said.is_ok()));
            let reply = if reachable { Ok(json_value(&box_models(args["harness"].as_str().unwrap_or_default()))) } else { Err(OFFLINE.to_owned()) };
            async move { reply }
        });
        for (name, reply) in [
            ("team.refresh", Json::Null),
            ("team.start_chat", json!("tc-new")),
            ("team.send", json!("q-sent")),
            ("team.rename_chat", Json::Null),
            ("team.set_chat_archived", Json::Null),
            ("team.delete_chat", Json::Null),
            ("team.seen", Json::Null),
            ("team.set_consent", Json::Null),
            ("team.save_agent", json!({ "id": "t-new" })),
            ("team.set_agent_archived", Json::Null),
            ("team.delete_agent", Json::Null),
            ("team.save_group", json!("g-new")),
            ("team.delete_group", Json::Null),
            ("team.set_grant", Json::Null),
            ("team.members", members()),
            (
                "team.add_device",
                json!({ "id": "tdev-3", "enrolled": false, "created": 3, "command": "wavex login --code org-1.team-org-1.tdev-3.wxe_abc", "expires": chrono::Utc::now().timestamp() + 600 }),
            ),
            ("team.remove_device", Json::Null),
            // Stopping a chat is the chat's own call: kept here so a test sees whether it was made.
            ("chat.interrupt", Json::Null),
        ] {
            let asked = asked.clone();
            host.async_action(name, move |args| {
                asked.borrow_mut().push((name.to_owned(), value_json(&args)));
                let reply = match REFUSED.with(|refused| refused.borrow().clone()) {
                    Some(why) => Err(why),
                    None => Ok(json_value(&reply)),
                };
                async move { reply }
            });
        }
    })
}

fn no_apps() -> Json {
    json!({ "available": false, "apps": [] })
}

/// The pages with the person's own agents and the team as `state` has it, on the agents page.
fn opened(asked: &Asked, state: &str) -> TestApp {
    let mut app = pages(asked.clone(), no_apps());
    app.host.run_command("agents_page.team");
    app.host.run_command(&format!("team_page.{state}"));
    app.host.run_command("team_page.open");
    app.frames(40);
    assert_eq!(app.error(), None);
    app
}

fn run(app: &mut TestApp, command: &str) {
    app.host.run_command(command);
    app.frames(40);
    assert_eq!(app.error(), None, "after {command}");
}

fn has(app: &mut TestApp, text: &str) -> bool {
    app.texts().iter().any(|t| t == text)
}

/// Whether some text on the page says `part`: a tree cuts a long sentence short, the texts never do.
fn says(app: &mut TestApp, part: &str) -> bool {
    app.texts().iter().any(|t| t.contains(part))
}

/// Everything under `under`, however long the page is: `TestApp::tree` stops after its first lines.
fn tree_under(app: &mut TestApp, under: &str) -> String {
    let root = app.find(under).unwrap_or_else(|| panic!("no {under}:\n{}", app.tree()));
    let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(root), &options);
    zgx_script::driver::tree_lines_text(&lines, hidden)
}

fn last(asked: &Asked) -> (String, Json) {
    asked.borrow().last().cloned().expect("something was asked of the team")
}

fn asked_of_team(asked: &Asked) -> Vec<(String, Json)> {
    asked.borrow().iter().filter(|(name, _)| name.starts_with("team.")).cloned().collect()
}

/// What the scripts were warned about in the team pages' own files.
fn warned(app: &TestApp) -> Vec<String> {
    app.host
        .warnings()
        .into_iter()
        .filter(|w| w.contains("design lint") || w.contains("team") || w.contains("agents/") || w.contains("composer.luau") || w.contains("session.luau"))
        .collect()
}

fn menu_row(app: &mut TestApp, label: &str) {
    let row = [format!("role:menuitem \"{label}\""), format!("role:menu >> role:button \"{label}\""), format!("role:menu >> \"{label}\"")]
        .into_iter()
        .find(|row| app.find(row).is_some())
        .unwrap_or_else(|| panic!("no {label} in the menu: {}", app.tree()));
    app.click(&row);
    app.frames(20);
}

#[test]
fn a_member_sees_the_teams_agents_in_a_list_under_their_own() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    let section = tree_under(&mut app, "#team-agents");
    assert!(section.contains("Atlas") && section.contains("Ledger"), "{section}");
    assert!(section.contains("View only"), "one they may only see says so: {section}");
    assert!(!section.contains("Showing the last saved state"), "{section}");
    assert!(app.find("role:button \"New team agent\"").is_none(), "making one is an admin's: {section}");
    // The office is the person's own: nobody of the team sits in it.
    let office = tree_under(&mut app, "#agents-overview");
    assert!(!office.contains("Atlas"), "{office}");
    assert_eq!(warned(&app), Vec::<String>::new());
    assert!(asked_of_team(&asked).is_empty(), "looking asks nothing of the team: {:?}", asked.borrow());
}

#[test]
fn the_teams_section_says_how_the_team_stands_and_is_away_without_one() {
    let asked = Asked::default();
    let mut app = opened(&asked, "none");
    assert!(app.find("#team-agents").is_none(), "no organization, nothing of a team: {}", app.tree());
    run(&mut app, "team_page.empty_member");
    assert!(app.find("#team-agents").is_none(), "a team that shares nothing with a member shows nothing");

    run(&mut app, "team_page.empty_admin");
    let section = tree_under(&mut app, "#team-agents");
    assert!(section.contains("No team agents yet"), "{section}");
    assert!(app.find("role:button \"New team agent\"").is_some(), "{section}");

    run(&mut app, "team_page.unheard");
    assert!(app.find("#team-agents").is_some(), "not heard from yet: the section waits");
    assert!(app.find("#team-agents-list").is_none());

    run(&mut app, "team_page.unsynced");
    let section = tree_under(&mut app, "#team-agents");
    assert!(section.contains("Showing the last saved state") && section.contains("Atlas"), "{section}");

    run(&mut app, "team_page.closed");
    let section = tree_under(&mut app, "#team-agents");
    assert!(says(&mut app, "You're no longer in this team.") && says(&mut app, "You were removed from this organization"), "{section}");
    assert!(app.find("#team-agents-list").is_none(), "{section}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_team_agents_page_lists_the_members_chats_and_starts_one() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    app.click("#team-agents >> role:button \"Atlas, Research desk\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(page.contains("Q3 numbers") && page.contains("Offsite plan"), "{page}");
    assert!(page.contains("Collect the sources") && page.contains("Started by Atlas · Read only"), "what the agent started is read only: {page}");
    assert!(!page.contains("Last year's audit"), "what was put away stays away until asked for: {page}");
    assert!(app.find("role:button \"More\"").is_none(), "who doesn't keep it changes nothing about it: {page}");
    assert!(!page.contains("Setup"), "how it is set up is told to who keeps it: {page}");
    app.click("role:button \"Show archived (1)\"");
    app.frames(20);
    assert!(tree_under(&mut app, "#team-agent-page").contains("Last year's audit"));

    app.click("role:button \"Start a chat\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.start_chat".to_owned(), json!({ "agent": "t-atlas" })));
    assert!(app.find("#chat-team-bar").is_some(), "the new chat opens in the chat view, as a team's: {}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_agent_the_member_may_only_see_says_who_gives_the_right_to_use_it() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.agent.t-ledger");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(says(&mut app, "A team admin has to give you the right to use this agent before you can chat with it."), "{page}");
    assert!(app.find("role:button \"Start a chat\"").is_none(), "{page}");
    // Which apps it may read is told to who may only see it too: the list, never "Not known".
    assert!(page.contains("netsuite") && !page.contains("Not known"), "{page}");
    assert!(app.find("#team-agent-page >> role:switch \"May read my connected accounts\"").is_none(), "the team takes no yes from who may only see it: {page}");

    // One the team shows the member no more.
    run(&mut app, "team_page.agent.t-gone");
    assert!(has(&mut app, "This agent is no longer shared with you."), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_member_says_whether_an_agent_may_read_their_connected_accounts() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.agent.t-atlas");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(says(&mut app, "Atlas only reads from your connected accounts and never changes anything there, and only in your own chats with it."), "{page}");
    assert!(page.contains("outlook, sharepoint"), "the apps by their ids where this computer lists none: {page}");
    app.click("#team-agent-page >> role:switch \"May read my connected accounts\"");
    app.frames(20);
    assert_eq!(last(&asked), ("team.set_consent".to_owned(), json!({ "agent": "t-atlas", "consent": false })));

    // What the team refuses is shown in its own words.
    REFUSED.with(|refused| *refused.borrow_mut() = Some("The team is being moved: try again in a minute".to_owned()));
    app.click("#team-agent-page >> role:switch \"May read my connected accounts\"");
    app.frames(30);
    assert!(has(&mut app, "The team is being moved: try again in a minute"), "{:?}", app.texts());
    REFUSED.with(|refused| *refused.borrow_mut() = None);

    // An app the agent was given since the member agreed is theirs to allow, by name where this computer knows it.
    run(&mut app, "team_page.apps");
    run(&mut app, "team_page.pending");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(page.contains("New since you agreed") && says(&mut app, "Notion. It doesn't read these until you allow it."), "{page}");
    assert!(page.contains("Outlook, SharePoint"), "{page}");
    app.click("#team-agent-page >> role:button \"Allow\"");
    app.frames(20);
    assert_eq!(last(&asked), ("team.set_consent".to_owned(), json!({ "agent": "t-atlas", "consent": true, "apps": ["outlook", "sharepoint", "notion"] })));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn who_keeps_an_agent_archives_it_and_only_an_admin_deletes_it() {
    let asked = Asked::default();
    let mut app = opened(&asked, "manager");
    run(&mut app, "team_page.agent.t-atlas");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(page.contains("Setup") && page.contains("claude-code · opus") && page.contains("linear"), "{page}");
    app.click("#team-agent-page >> role:button \"More\"");
    app.frames(20);
    assert!(app.find("role:menu >> \"Delete\"").is_none(), "deleting is an admin's: {}", app.tree());
    menu_row(&mut app, "Archive");
    // Asked first, since every member's yes to it reading their connected accounts goes with it.
    assert!(says(&mut app, "Every member's permission to read their connected accounts ends: after you bring it back, each of them has to give it again."), "{:?}", app.texts());
    assert!(asked_of_team(&asked).iter().all(|(name, _)| name != "team.set_agent_archived"), "nothing before it is confirmed");
    app.click("role:dialog >> role:button \"Archive\"");
    app.frames(30);
    assert_eq!(last(&asked), ("team.set_agent_archived".to_owned(), json!({ "id": "t-atlas", "archived": true })));

    // One put away: nobody starts a chat with it, and who keeps it brings it back.
    run(&mut app, "team_page.agent.t-retired");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(says(&mut app, "Nobody can start a new chat with it."), "{page}");
    assert!(app.find("role:button \"Start a chat\"").is_none(), "{page}");
    // The person's own chat with it is read only now, and still theirs: not one the agent started.
    assert!(page.contains("Monday stand-up") && !page.contains("Started by Scribe"), "{page}");
    app.click("#team-agent-page >> role:button \"More\"");
    app.frames(20);
    menu_row(&mut app, "Bring back");
    assert_eq!(last(&asked), ("team.set_agent_archived".to_owned(), json!({ "id": "t-retired", "archived": false })));

    run(&mut app, "team_page.admin");
    run(&mut app, "team_page.agent.t-atlas");
    app.click("#team-agent-page >> role:button \"More\"");
    app.frames(20);
    menu_row(&mut app, "Delete");
    app.click("role:dialog >> role:button \"Delete agent\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.delete_agent".to_owned(), json!({ "id": "t-atlas" })));

    // One whose device was removed from the team: no chat is started, and who keeps it is told what to do.
    run(&mut app, "team_page.agent.t-stranded");
    let page = tree_under(&mut app, "#team-agent-page");
    assert!(page.contains("No reachable device") && says(&mut app, "Edit it and pick another team device before it can work again."), "{page}");
    // That nobody chats with it is its device's doing, not a right this person lacks.
    assert!(!page.contains("View only"), "{page}");
    assert!(app.find("role:button \"Start a chat\"").is_none(), "{page}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admin_makes_a_team_agent_on_one_of_the_teams_devices() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    app.click("role:button \"New team agent\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let editor = tree_under(&mut app, "#agent-edit");
    assert!(app.find("#agent-edit-team-where").is_some() && app.find("#agent-edit-where").is_none(), "its home is one of the team's devices: {editor}");
    assert!(app.find("#agent-edit-model").is_none() && app.find("#agent-edit-team-model").is_some(), "{editor}");
    assert!(!editor.contains("Chief") || !editor.contains("Make it the chief"), "a team has no chief: {editor}");
    assert!(!editor.lines().any(|line| line.contains("More options") && !line.contains("hidden")), "what it may reach is never folded away: {editor}");
    assert!(app.find("#agent-edit-team-reach").is_some(), "{editor}");
    app.fill("role:textbox \"Name\"", "Desk bot");
    // Harness and model are picked from what the device it will live on says it offers.
    app.frames(20);
    assert!(app.find("role:textbox \"Harness\"").is_none(), "{editor}");
    pick(&mut app, "Harness", "Codex");
    pick(&mut app, "Model for new chats", "GPT-5.5");
    app.click("role:dialog >> role:button \"Create agent\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let (name, args) = last(&asked);
    assert_eq!(name, "team.save_agent");
    assert!(args["id"].is_null(), "{args}");
    let agent = &args["agent"];
    assert_eq!((agent["name"].as_str(), agent["homeDeviceId"].as_str()), (Some("Desk bot"), Some("tdev-1")), "the one that signed in, never the one still expected: {args}");
    assert_eq!(agent["config"], json!({ "harness": "codex", "model": "gpt-5.5", "sandbox": "workspace-write" }));
    for only_ones_own in ["voice", "place", "chief"] {
        assert!(agent.get(only_ones_own).is_none(), "{only_ones_own}: {args}");
    }
    // What it may reach is always said: with nothing named it reaches nothing.
    assert!(agent.get("allowedIntegrations").is_some() && agent.get("allowedServers").is_some(), "{args}");
    assert!(asked.borrow().iter().all(|(name, _)| name != "roster.save"), "never among the person's own: {:?}", asked.borrow());
    let of_device: Vec<(String, Json)> = asked.borrow().iter().filter(|(name, _)| name.starts_with("team.device_")).cloned().collect();
    assert_eq!(
        of_device,
        vec![
            ("team.device_harnesses".to_owned(), json!({ "device": "tdev-1" })),
            ("team.device_models".to_owned(), json!({ "device": "tdev-1", "harness": "codex" })),
        ]
    );
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// Opens the editor's select called `label` and picks the option called `option`.
fn pick(app: &mut TestApp, label: &str, option: &str) {
    let select = format!("#agent-edit >> role:button \"{label}\"");
    assert!(app.find(&select).is_some(), "no {label}: {}", tree_under(app, "#agent-edit-team-model"));
    app.click(&select);
    app.frames(20);
    let row = [format!("role:option \"{option}\""), format!("role:listbox >> \"{option}\""), format!("\"{option}\"")]
        .into_iter()
        .find(|row| app.find(row).is_some())
        .unwrap_or_else(|| panic!("no {option} in {label}: {}", app.tree()));
    app.click(&row);
    app.frames(20);
    assert_eq!(app.error(), None);
}

/// The options the editor's select called `label` offers, each with whether it can be picked and what it says of itself.
fn options_of(app: &mut TestApp, label: &str) -> String {
    app.click(&format!("#agent-edit >> role:button \"{label}\""));
    app.frames(20);
    let listed = app.texts().join("|");
    let tree = app.tree();
    app.key(zgx::input::Key::Escape);
    app.frames(20);
    format!("{listed}\n{tree}")
}

#[test]
fn team_policy_rejects_an_old_devices_offer_on_create_and_edit() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    let mut legacy = box_offers();
    legacy.as_array_mut().unwrap().push(json!({"id":"muse", "label":"Muse", "fits":true}));
    offers(&[("tdev-1", Ok(legacy))]);
    run(&mut app, "team_page.new");
    app.fill("role:textbox \"Name\"", "Desk bot");
    app.frames(20);
    app.click("role:dialog >> role:button \"Create agent\"");
    app.frames(20);
    assert!(asked.borrow().iter().all(|(name, _)| name != "team.save_agent"), "an old device's default could be any harness");
    let listed = options_of(&mut app, "Harness");
    assert!(listed.contains("Only Codex and Muse") && listed.contains("Muse"), "{listed}");
    pick(&mut app, "Harness", "Claude Code");
    assert_ne!(state_of(&app, "agent_edit_team_harness"), "claude-code");
    app.key(zgx::input::Key::Escape);
    app.frames(20);
    pick(&mut app, "Harness", "Muse");
    app.click("role:dialog >> role:button \"Create agent\"");
    app.frames(40);
    assert_eq!(last(&asked).1["agent"]["config"]["harness"], "muse");
    run(&mut app, "team_page.edit");
    assert!(says(&mut app, "Only Codex and Muse"));
    assert_eq!(state_of(&app, "agent_edit_team_harness"), "claude-code");
    assert_eq!(state_of(&app, "agent_edit_team_model"), "opus");
    assert!(asked.borrow().iter().all(|(name, args)| name != "team.device_models" || args["harness"] != "claude-code"));
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    assert_eq!(last(&asked).1["agent"]["config"], json!({"harness":"claude-code","model":"opus","sandbox":"workspace-write"}));
}

#[test]
fn a_team_agents_harness_and_model_are_what_its_device_offers_and_what_was_set_stays() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.edit");
    let editor = tree_under(&mut app, "#agent-edit-team-model");
    assert!(editor.contains("Claude Code") && editor.contains("opus"), "the old model shown without asking to run it: {editor}");
    assert!(says(&mut app, "Only Codex and Muse"), "{:?}", app.texts());
    // One that would run a member's chat with full access is there, and not to be picked.
    let listed = options_of(&mut app, "Harness");
    assert!(listed.contains("Device default") && listed.contains("Codex") && listed.contains("Yolo"), "{listed}");
    assert!(listed.contains("Runs only with full access, which a team's agent never has."), "{listed}");
    // Another harness clears the model that was the other's.
    pick(&mut app, "Harness", "Codex");
    let editor = tree_under(&mut app, "#agent-edit-team-model");
    assert!(!editor.contains("Opus") && !editor.contains("opus"), "{editor}");
    pick(&mut app, "Model for new chats", "GPT-5.5");
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    let (name, args) = last(&asked);
    assert_eq!(name, "team.save_agent");
    assert_eq!(args["agent"]["config"], json!({ "harness": "codex", "model": "gpt-5.5", "sandbox": "workspace-write" }), "{args}");

    // A harness the device doesn't list (any more) is kept, shown as such, and its model is written out.
    offers(&[("tdev-1", Ok(json!([{ "id": "codex", "label": "Codex", "fits": true }])))]);
    run(&mut app, "team_page.edit");
    app.frames(20);
    let editor = tree_under(&mut app, "#agent-edit-team-model");
    assert!(editor.contains("claude-code"), "{editor}");
    assert!(says(&mut app, "Not listed by Team box. Kept as it is.") || options_of(&mut app, "Harness").contains("Not listed by Team box. Kept as it is."), "{editor}");
    assert!(says(&mut app, "Team box doesn't list this harness, so its models aren't known here."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Model for new chats\"").is_some(), "{editor}");
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    let (_, args) = last(&asked);
    assert_eq!(args["agent"]["config"], json!({ "harness": "claude-code", "model": "opus", "sandbox": "workspace-write" }), "kept as it was: {args}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_device_that_cant_be_asked_leaves_harness_and_model_written_out_and_says_why() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    let forbidden = "The team doesn't allow this: only an admin, or who keeps an agent on that device, asks it what it offers";
    offers(&[("tdev-1", Err(forbidden.to_owned()))]);
    run(&mut app, "team_page.edit");
    app.frames(20);
    assert!(says(&mut app, &format!("Couldn't ask Team box what it offers: {forbidden}.")), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Harness\"").is_some() && app.find("role:textbox \"Model for new chats\"").is_some(), "{}", tree_under(&mut app, "#agent-edit-team-model"));
    assert!(says(&mut app, "Written as the team device names them"), "{:?}", app.texts());
    app.fill("role:textbox \"Model for new chats\"", "sonnet");
    app.frames(20);
    assert!(says(&mut app, "Only Codex and Muse"));
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    assert!(asked.borrow().iter().all(|(name, _)| name != "team.save_agent"));
    app.fill("role:textbox \"Harness\"", "codex");
    app.fill("role:textbox \"Model for new chats\"", "gpt-5.5");
    app.frames(20);
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    let (_, args) = last(&asked);
    assert_eq!(args["agent"]["config"], json!({ "harness": "codex", "model": "gpt-5.5", "sandbox": "workspace-write" }), "{args}");

    // Another device picked for a new agent is asked again; one that isn't connected leaves them written out.
    offers(&[("tdev-1", Ok(box_offers()))]);
    run(&mut app, "team_page.two_devices");
    run(&mut app, "team_page.new");
    assert!(app.find("#agent-edit >> role:button \"Harness\"").is_some(), "{}", tree_under(&mut app, "#agent-edit-team-model"));
    pick(&mut app, "Team device", "Mac mini");
    assert!(says(&mut app, &format!("Couldn't ask Mac mini what it offers: {OFFLINE}.")), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Harness\"").is_some(), "{}", tree_under(&mut app, "#agent-edit-team-model"));
    app.fill("role:textbox \"Name\"", "Desk bot");
    app.fill("role:textbox \"Harness\"", "claude-code");
    app.frames(20);
    app.click("role:dialog >> role:button \"Create agent\"");
    app.frames(20);
    assert_eq!(asked.borrow().iter().filter(|(name, _)| name == "team.save_agent").count(), 1);
    let devices: Vec<Json> = asked.borrow().iter().filter(|(name, _)| name == "team.device_harnesses").map(|(_, args)| args["device"].clone()).collect();
    assert_eq!(devices, vec![json!("tdev-1"), json!("tdev-1"), json!("tdev-4")]);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_new_home_for_a_stranded_agent_says_what_becomes_of_its_chats() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.edit_stranded");
    let editor = tree_under(&mut app, "#agent-edit-team-where");
    assert!(says(&mut app, "Chats it already has stay on the device it ran on, and there they no longer read members' connected accounts. New chats run on the device picked here."), "{editor}");
    // The device it would move to is the one asked what it offers.
    assert_eq!(asked.borrow().iter().filter(|(name, _)| name == "team.device_harnesses").last().map(|(_, args)| args.clone()), Some(json!({ "device": "tdev-1" })));
    // One that keeps its home is told nothing of a move.
    run(&mut app, "team_page.edit");
    assert!(!says(&mut app, "New chats run on the device picked here."), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admin_moves_a_team_agent_to_another_device_and_a_refusal_is_said_at_the_field() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.two_devices");
    run(&mut app, "team_page.edit");
    let note = "New chats run on the device picked here.";
    assert!(!says(&mut app, note), "{:?}", app.texts());
    pick(&mut app, "Team device", "Mac mini");
    assert!(says(&mut app, note), "what becomes of its chats is said before it is saved: {:?}", app.texts());
    // The team refuses it, in its words (as the engine words a home that is no team device it tells of): said at the field, and the editor stays open on it.
    let fixed = "You can move an agent only to one of the team's devices you are told of";
    REFUSED.with(|refused| *refused.borrow_mut() = Some(fixed.to_owned()));
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let (name, args) = last(&asked);
    assert_eq!((name.as_str(), args["agent"]["homeDeviceId"].clone()), ("team.save_agent", json!("tdev-4")), "{args}");
    let field = tree_under(&mut app, "#agent-edit-team-where");
    assert!(field.contains(fixed) || says(&mut app, fixed), "{field}");
    assert_eq!(state_of(&app, "agent_edit_open"), json!(true), "the editor stays open on it");
    // Picking another device again takes the refusal back; one the team takes closes the editor.
    REFUSED.with(|refused| *refused.borrow_mut() = None);
    pick(&mut app, "Team device", "Team box");
    assert!(!says(&mut app, fixed), "{:?}", app.texts());
    pick(&mut app, "Team device", "Mac mini");
    assert!(app.find("#select-option-0").is_none(), "the list closed: {}", tree_under(&mut app, "#agent-edit-team-where"));
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let saves: Vec<Json> = asked.borrow().iter().filter(|(name, _)| name == "team.save_agent").map(|(_, args)| args["agent"]["homeDeviceId"].clone()).collect();
    assert_eq!(saves, vec![json!("tdev-4"), json!("tdev-4")], "{:?}\n{}", asked.borrow().iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(), tree_under(&mut app, "#agent-edit-team-where"));
    assert_eq!(state_of(&app, "agent_edit_open"), json!(false), "the editor closed once the team took it");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chat_with_an_agent_the_member_may_only_see_now_says_so_and_is_theirs_to_put_away() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.demoted");
    run(&mut app, "team_page.chat.tc-q3");
    assert!(has(&mut app, "You can't open this chat anymore."), "{:?}", app.texts());
    assert!(says(&mut app, "You may still see Atlas, but no longer use it"), "{:?}", app.texts());
    assert!(!says(&mut app, "Bookings came to 4.2M"), "nothing of the chat is shown: {:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    app.click("role:button \"Archive chat\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(asked_of_team(&asked).contains(&("team.set_chat_archived".to_owned(), json!({ "id": "tc-q3", "archived": true }))), "{:?}", asked.borrow());
    assert_eq!(state_of(&app, "shell_route_path"), json!("/team-agent/t-atlas"), "back to the agent once it is put away");

    run(&mut app, "team_page.chat.tc-plan");
    app.click("role:button \"Delete chat\"");
    app.frames(20);
    app.click("role:dialog >> role:button \"Delete chat\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.delete_chat".to_owned(), json!({ "id": "tc-plan" })));

    // One the agent started from theirs goes with it: there is only the way back.
    run(&mut app, "team_page.chat.tc-q3-sources");
    assert!(says(&mut app, "the chats it started for you are closed to you"), "{:?}", app.texts());
    assert!(app.find("role:button \"Archive chat\"").is_none() && app.find("role:button \"Delete chat\"").is_none(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admins_own_chat_with_an_agent_they_keep_but_may_not_use_is_closed_for_that_reason() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.keeper_no_right");
    run(&mut app, "team_page.chat.tc-q3");
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "You can't open this chat anymore."), "{:?}", app.texts());
    assert!(says(&mut app, "You keep Atlas, but you aren't given it to use"), "the reason is the right, not the sharing: {:?}", app.texts());
    assert!(!says(&mut app, "The team doesn't show it to you anymore."), "{:?}", app.texts());
    assert!(!says(&mut app, "Bookings came to 4.2M"), "nothing of the chat is shown: {:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    app.click("role:button \"Archive chat\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert!(asked_of_team(&asked).contains(&("team.set_chat_archived".to_owned(), json!({ "id": "tc-q3", "archived": true }))), "{:?}", asked.borrow());

    run(&mut app, "team_page.chat.tc-plan");
    app.click("role:button \"Delete chat\"");
    app.frames(20);
    app.click("role:dialog >> role:button \"Delete chat\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.delete_chat".to_owned(), json!({ "id": "tc-plan" })));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_read_only_reason_this_app_does_not_know_yet_reads_as_read_only_and_breaks_nothing() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.unknown_reason");
    run(&mut app, "team_page.chat.tc-q3");
    assert_eq!(app.error(), None);
    assert!(has(&mut app, "This chat can be read, but nothing is written to it."), "{:?}", app.texts());
    assert!(says(&mut app, "Bookings came to 4.2M"), "still the person's to read: {:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    assert!(!has(&mut app, "You can't open this chat anymore."), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chat_whose_agent_lost_its_device_takes_no_words_even_where_the_chat_says_nothing_of_it() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.stranded_open");
    run(&mut app, "team_page.chat.tc-q3");
    assert!(has(&mut app, "This chat's agent has no reachable device right now, so nothing can be written to it."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    // Still the person's to read.
    assert!(says(&mut app, "Bookings came to 4.2M"), "{:?}", app.texts());
    assert!(asked_of_team(&asked).iter().all(|(name, _)| name != "team.send"), "{:?}", asked.borrow());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_team_chat_copies_as_markdown_from_the_palette() {
    let asked = Asked::default();
    let mut app = pages_in(asked.clone(), no_apps(), true);
    app.host.run_command("agents_page.team");
    app.host.run_command("team_page.member");
    app.host.run_command("team_page.open");
    app.frames(40);
    run(&mut app, "team_page.chat.tc-q3");
    assert!(app.host.run_command("shell.palette"));
    app.wait_until(|app| app.find("#palette-search").is_some());
    app.frames(20);
    app.type_text("#palette-search", "Markdown");
    app.frames(20);
    let row = "role:option \"Copy conversation as Markdown\"";
    assert!(app.find(row).is_some(), "{}", app.texts().join("|"));
    app.click(row);
    let desktop = app.desktop.clone().expect("a window");
    assert!(app.wait_until(|_| !desktop.clipboard().is_empty()), "nothing copied: {:?}", app.texts());
    let copied = desktop.clipboard();
    assert!(copied.contains("# Q3 numbers") || copied.contains("Q3 numbers"), "{copied}");
    assert!(copied.contains("What did we book in Q3") && copied.contains("Bookings came to 4.2M"), "{copied}");
}

#[test]
fn a_devices_harnesses_are_those_it_runs_each_said_to_fit_a_members_chat_or_not() {
    let listed = json!([
        { "id": "claude-code", "name": "Claude Code", "installed": true, "enabled": true, "accessModes": ["supervised", "auto-accept-edits", "full-access"] },
        { "id": "codex", "name": "Codex", "accessModes": ["auto", "full-access"] },
        { "id": "yolo", "name": "Yolo", "accessModes": ["full-access"] },
        { "id": "older", "name": "" },
        { "id": "absent", "name": "Absent", "installed": false },
        { "id": "off", "name": "Off", "enabled": false },
        { "id": "mock", "name": "Mock" },
        { "name": "No id" },
    ]);
    assert_eq!(
        device_harnesses_shown(&listed),
        json!([
            { "id": "claude-code", "label": "Claude Code", "fits": false, "restricted": true },
            { "id": "codex", "label": "Codex", "fits": true },
            { "id": "yolo", "label": "Yolo", "fits": false },
            { "id": "older", "label": "older", "fits": false, "restricted": true },
        ])
    );
    let models = json!([{ "id": "opus", "label": "Opus", "default": true }, { "id": "sonnet" }, { "label": "No id" }]);
    assert_eq!(device_models_shown(&models), json!([{ "id": "opus", "label": "Opus", "default": true }, { "id": "sonnet", "label": "sonnet" }]));
    assert_eq!(device_harnesses_shown(&json!({ "not": "a list" })), json!([]));
}

#[test]
fn changing_a_team_agent_keeps_its_home_and_what_it_may_reach() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.edit");
    let editor = tree_under(&mut app, "#agent-edit");
    assert!(editor.contains("Team box"), "where it lives: {editor}");
    app.fill("role:textbox \"Role\"", "Numbers desk");
    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let (name, args) = last(&asked);
    assert_eq!(name, "team.save_agent");
    assert_eq!(args["id"], json!("t-atlas"));
    let agent = &args["agent"];
    assert_eq!(agent["role"], json!("Numbers desk"));
    assert!(agent.get("homeDeviceId").is_none(), "{args}");
    assert_eq!((agent["allowedIntegrations"].clone(), agent["allowedServers"].clone()), (json!(["outlook", "sharepoint"]), json!(["linear"])));
    assert_eq!(agent["config"], json!({ "harness": "claude-code", "model": "opus", "sandbox": "workspace-write" }), "an empty table of options is no field: {args}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admin_names_and_removes_the_teams_groups() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    open_team_groups(&mut app);
    assert_eq!(app.error(), None);
    let dialog = tree_under(&mut app, "#team-groups");
    assert!(dialog.contains("Name of Desk") && dialog.contains("1 agent"), "{dialog}");
    assert!(!dialog.contains("Core team"), "the person's own groups are no team's: {dialog}");

    app.fill("#team-groups >> role:textbox \"New group\"", " Finance ");
    app.click("#team-groups >> role:button \"Add group\"");
    app.frames(20);
    assert_eq!(last(&asked), ("team.save_group".to_owned(), json!({ "group": { "name": "Finance" } })));

    app.fill("#team-groups >> role:textbox \"Name of Desk\"", "Research");
    app.key(zgx::input::Key::Enter);
    app.frames(20);
    assert_eq!(last(&asked), ("team.save_group".to_owned(), json!({ "id": "desk", "group": { "name": "Research" } })));
    assert!(app.find("#team-groups").is_some(), "Enter renames and leaves the dialog open");

    // Deleting says first where its agents go.
    app.click("#team-groups >> role:button \"Delete Desk\"");
    app.frames(20);
    assert!(says(&mut app, "Its agent stays, in no group."), "{:?}", app.texts());
    app.click("#team-groups >> role:button \"Delete group\"");
    app.frames(20);
    assert_eq!(last(&asked), ("team.delete_group".to_owned(), json!({ "id": "desk" })));

    // Nobody but an admin is offered it: neither from the team's heading nor from the office's menu.
    run(&mut app, "team_page.manager");
    assert!(app.find("#team-agents-more").is_none(), "{}", tree_under(&mut app, "#team-agents"));
    app.host.run_command("team_page.open");
    app.frames(30);
    app.click("#office-more");
    app.frames(20);
    assert!(app.find("role:menu >> \"Manage groups\"").is_some(), "the person's own groups stay theirs: {}", app.tree());
    assert!(app.find("role:menu >> \"Team groups\"").is_none(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// The team's groups, as an admin reaches them: the "…" on the team's heading in the sidebar, then "Team groups".
fn open_team_groups(app: &mut TestApp) {
    app.click("#team-agents-head >> #team-agents-more");
    app.frames(20);
    menu_row(app, "Team groups");
    app.frames(10);
}

#[test]
fn an_admin_reaches_the_teams_groups_from_the_office_too() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    app.click("#office-more");
    app.frames(20);
    menu_row(&mut app, "Team groups");
    app.frames(10);
    assert!(tree_under(&mut app, "#team-groups").contains("Name of Desk"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admin_says_who_may_do_what_with_an_agent() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.agent.t-atlas");
    app.click("#team-agent-page >> role:button \"More\"");
    app.frames(20);
    menu_row(&mut app, "Who may use it");
    app.frames(30);
    assert_eq!(app.error(), None);
    let dialog = tree_under(&mut app, "#team-grants");
    assert!(dialog.contains("Everyone in the team") && dialog.contains("Mara Lindqvist") && dialog.contains("Jonas Petrov") && dialog.contains("Ines Okafor"), "{dialog}");
    assert!(says(&mut app, "The team doesn't tell this app who this is, so nothing can be given to them from here."), "{dialog}");
    assert!(asked.borrow().iter().any(|(name, _)| name == "team.members"));

    // Jonas keeps it today; now he may only use it.
    app.click("#team-grants >> role:button \"Jonas Petrov\"");
    app.frames(20);
    app.click("#select-option-3");
    app.frames(20);
    assert_eq!(last(&asked), ("team.set_grant".to_owned(), json!({ "agent": "t-atlas", "member": "u-jonas", "level": "use" })));

    // Everyone loses what they had.
    app.click("#team-grants >> role:button \"Everyone in the team\"");
    app.frames(20);
    app.click("#select-option-1");
    app.frames(20);
    assert_eq!(last(&asked), ("team.set_grant".to_owned(), json!({ "agent": "t-atlas", "member": "everyone", "level": "none" })));

    // The team's refusal is shown as it said it.
    REFUSED.with(|refused| *refused.borrow_mut() = Some("Only an admin may let everyone manage an agent".to_owned()));
    app.click("#team-grants >> role:button \"Everyone in the team\"");
    app.frames(20);
    app.click("#select-option-4");
    app.frames(30);
    assert!(has(&mut app, "Only an admin may let everyone manage an agent"), "{:?}", app.texts());
    REFUSED.with(|refused| *refused.borrow_mut() = None);
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn losing_team_admin_rights_hides_the_members_and_grant_controls() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.agent.t-atlas");
    app.click("#team-agent-page >> role:button \"More\"");
    app.frames(20);
    menu_row(&mut app, "Who may use it");
    app.frames(30);
    assert!(app.find("#team-grants").is_some());
    run(&mut app, "team_page.manager");
    assert_eq!(state_of(&app, "team_grants_open"), false);
    assert!(!shows(&mut app, "#team-grants"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn losing_team_admin_rights_closes_group_management() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    open_team_groups(&mut app);
    assert!(app.find("#team-groups").is_some());
    run(&mut app, "team_page.manager");
    assert_eq!(state_of(&app, "team_groups_open"), false);
    assert!(!shows(&mut app, "#team-groups"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn losing_team_management_rights_cancels_pending_archive_and_delete_confirmations() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.agent.t-atlas");
    for (action, confirm, role) in [("Delete", "Delete agent", "manager"), ("Archive", "Archive", "member")] {
        app.click("#team-agent-page >> role:button \"More\"");
        app.frames(20);
        menu_row(&mut app, action);
        app.frames(20);
        let button = format!("role:dialog >> role:button \"{confirm}\"");
        assert!(app.find(&button).is_some());
        run(&mut app, &format!("team_page.{role}"));
        assert!(!shows(&mut app, &button), "{action}");
    }
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn losing_team_management_rights_closes_the_agent_editor() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.edit");
    run(&mut app, "team_page.manager");
    assert!(app.find("#agent-edit").is_some());
    run(&mut app, "team_page.member");
    assert_eq!(state_of(&app, "agent_edit_open"), false);
    assert!(!shows(&mut app, "#agent-edit"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn losing_team_admin_rights_closes_the_device_command_and_removal_dialog() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.devices");
    app.click("role:button \"Add team device\"");
    app.frames(20);
    app.click("role:dialog >> role:button \"Get the command\"");
    app.frames(40);
    assert!(app.find("#team-device-command").is_some());
    run(&mut app, "team_page.member");
    assert_eq!(state_of(&app, "settings_team_device_command_open"), false);
    assert!(!shows(&mut app, "#team-device-command"));
    assert!(!says(&mut app, "wavex login"));
    run(&mut app, "team_page.admin");
    assert!(!shows(&mut app, "#team-device-command"));
    app.click("role:button \"Remove Team box\"");
    app.frames(20);
    assert!(app.find("role:dialog >> role:button \"Remove device\"").is_some());
    run(&mut app, "team_page.closed");
    assert!(!shows(&mut app, "role:dialog >> role:button \"Remove device\""));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn an_admin_adds_and_removes_the_teams_devices_in_settings() {
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.devices");
    let page = app.texts().join("\n");
    assert!(page.contains("Team devices") && page.contains("Team box") && page.contains("Build server"), "{page}");
    assert!(page.contains("Waiting for it to sign in"), "{page}");
    assert!(page.contains("3 agents"), "who lives on it is counted: {page}");
    let warning = "Team members must trust each other. Without a sandbox, agents can read other members' files and local access keys.";
    assert!(page.contains(warning), "{page}");

    app.click("role:button \"Add team device\"");
    app.frames(20);
    assert!(tree_under(&mut app, "role:dialog").contains("Team members must trust") && has(&mut app, warning));
    assert!(asked.borrow().iter().all(|(name, _)| name != "team.add_device"));
    app.fill("role:dialog >> role:textbox \"Name\"", " Rack 2 ");
    app.click("role:dialog >> role:button \"Get the command\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.add_device".to_owned(), json!({ "name": "Rack 2" })));
    let shown = app.texts().join("\n");
    assert!(shown.contains("wavex login --code org-1.team-org-1.tdev-3.wxe_abc"), "{shown}");
    assert!(shown.contains("The command works once and runs out in 10 minutes."), "{shown}");
    assert!(tree_under(&mut app, "role:dialog").contains("Team members must trust") && has(&mut app, warning));
    assert!(shown.contains("It belongs to no person afterwards") && shown.contains("Give it a data folder of its own"), "{shown}");
    app.click("role:dialog >> role:button \"Done\"");
    app.frames(20);

    // Removing one names who lives there first.
    app.click("role:button \"Remove Team box\"");
    app.frames(20);
    let shown = app.texts().join("\n");
    assert!(shown.contains("Atlas, Ledger, Scribe live on it and need another team device before they can work again"), "{shown}");
    app.click("role:dialog >> role:button \"Remove device\"");
    app.frames(30);
    assert_eq!(last(&asked), ("team.remove_device".to_owned(), json!({ "device": "tdev-1" })));

    // Nobody but an admin is shown them.
    run(&mut app, "team_page.member");
    assert!(!app.texts().iter().any(|t| t == "Team devices"), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_run_the_teams_device_couldnt_start_shows_its_error_and_waits_no_more() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.chat.tc-q3");
    app.fill("role:textbox \"Message\"", "And against last year?");
    app.click("#chat-composer >> role:button \"Queue message\"");
    app.frames(30);
    assert_eq!(last(&asked).0, "team.send");
    let sent = |app: &mut TestApp, text: &str| app.texts().iter().filter(|t| t.as_str() == text).count();
    // In the chat's room, under the id it was sent under: shown once, waiting.
    run(&mut app, "team_page.queued");
    assert_eq!(sent(&mut app, "And against last year?"), 1, "{:?}", app.texts());
    assert!(has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    // The device couldn't start the run: the words left the room, the turn ended in error, and the error is in the chat.
    run(&mut app, "team_page.failed");
    assert!(!has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    assert!(says(&mut app, "can't run with the access a team's agent has in a member's chat"), "{:?}", app.texts());
    assert_eq!(sent(&mut app, "And against last year?"), 1, "{:?}", app.texts());
    assert!(app.find("role:button \"Stop\"").is_none(), "nothing runs: {}", app.tree());
    assert!(app.find("#chat-composer >> role:button \"Queue message\"").is_none(), "a new message is sent, not queued behind a run: {}", tree_under(&mut app, "#chat-composer"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chat_with_a_team_agent_takes_words_alone() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.chat.tc-q3");
    assert!(app.find("#chat-team-bar").is_some(), "{}", app.tree());
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("Q3 numbers") && bar.contains("Atlas · Northwind"), "its name, whose it is and whose team, as the team and the account show them: {bar}");
    let composer = tree_under(&mut app, "#chat-composer");
    assert!(app.find("#chat-composer >> role:button \"Add files\"").is_none() && !composer.contains("Opus"), "nothing attached, no model picked: {composer}");
    assert!(!app.texts().iter().any(|t| t.to_lowercase().contains("claude")), "what it runs with is the team's, and nothing here makes one up: {:?}", app.texts());
    assert!(says(&mut app, "Message Atlas…") || composer.contains("Message Atlas"), "{composer}");
    assert!(app.find("#files-panel").is_none() && app.find("role:button \"Call Atlas\"").is_none());

    app.fill("role:textbox \"Message\"", "And against last year?");
    app.click("#chat-composer >> role:button \"Queue message\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert_eq!(last(&asked), ("team.send".to_owned(), json!({ "chat": "tc-q3", "text": "And against last year?", "running": true })));
    // The words show as waiting at once, before the team's device took them, and once.
    let sent = |app: &mut TestApp, text: &str| app.texts().iter().filter(|t| t.as_str() == text).count();
    assert_eq!(sent(&mut app, "And against last year?"), 1, "{:?}", app.texts());
    assert!(has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    // Taken, they are a message of the chat under the id they waited under: shown once, and waiting no more.
    run(&mut app, "team_page.echo");
    assert_eq!(sent(&mut app, "And against last year?"), 1, "{:?}", app.texts());
    assert!(!has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());

    // What the team refuses comes back with the words still there, and nothing is shown waiting.
    REFUSED.with(|refused| *refused.borrow_mut() = Some("The team doesn't show you this chat anymore".to_owned()));
    app.fill("role:textbox \"Message\"", "Still there?");
    app.click("#chat-composer >> role:button \"Queue message\"");
    app.frames(30);
    assert!(has(&mut app, "The team doesn't show you this chat anymore"), "{:?}", app.texts());
    assert!(!has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    REFUSED.with(|refused| *refused.borrow_mut() = None);

    // The chat itself: renamed, put away, deleted, each said to the team.
    app.click("#chat-team-bar >> role:button \"More\"");
    app.frames(20);
    menu_row(&mut app, "Archive");
    assert_eq!(last(&asked), ("team.set_chat_archived".to_owned(), json!({ "id": "tc-q3", "archived": true })));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chat_that_is_only_read_says_so_where_the_composer_would_stand() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    // One the agent started from the member's own chat.
    run(&mut app, "team_page.chat.tc-q3-sources");
    assert!(has(&mut app, "Atlas started this chat. You can read it, but not write in it."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    assert!(app.find("#chat-team-bar >> role:button \"More\"").is_none(), "nothing of it is the member's to change");
    // It is at work, and there is nothing to stop it with: no button, and Escape asks nothing of anyone.
    assert!(app.find("role:button \"Stop\"").is_none(), "{}", app.tree());
    app.host.set_state("settings_escape_stops", Value::from(true)).expect("the setting");
    app.frames(4);
    let before = asked.borrow().len();
    for _ in 0..3 {
        app.key(zgx::input::Key::Escape);
        app.frames(10);
    }
    assert_eq!(app.error(), None);
    assert_eq!(asked.borrow().len(), before, "{:?}", asked.borrow());

    // One whose agent was put away.
    run(&mut app, "team_page.manager");
    run(&mut app, "team_page.chat.tc-notes");
    assert!(has(&mut app, "This chat's agent was put away: the chat can be read, and nothing is written to it."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none());
    // It is the person's own, so it is named as theirs and they may still put it away.
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("Scribe · Northwind") && !bar.contains("Started by"), "{bar}");
    assert!(app.find("#chat-team-bar >> role:button \"More\"").is_some(), "{bar}");

    // One whose agent is on no device of the team's anymore.
    run(&mut app, "team_page.admin");
    run(&mut app, "team_page.chat.tc-digest");
    assert!(has(&mut app, "This chat's agent has no reachable device right now, so nothing can be written to it."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none());

    // One the team shows no more, and a member the team lets in no more.
    run(&mut app, "team_page.member");
    run(&mut app, "team_page.chat.tc-q3");
    assert!(app.find("role:textbox \"Message\"").is_some(), "{}", app.tree());
    run(&mut app, "team_page.unshared");
    assert!(has(&mut app, "This chat is no longer shared with you."), "{:?}", app.texts());
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("\"Atlas\"") && !bar.contains("New chat"), "a chat the team shows no more is named by whose it was: {bar}");
    assert!(app.find("role:textbox \"Message\"").is_none());
    run(&mut app, "team_page.closed");
    assert!(has(&mut app, "You're no longer in this team."), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none());
    assert!(asked_of_team(&asked).is_empty(), "{:?}", asked.borrow());
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// What the script says of a state of its own, by its name.
fn state_of(app: &TestApp, name: &str) -> Json {
    let found = app.host.states().into_iter().find(|(n, _)| n == name || n.ends_with(&format!("::{name}")));
    found.map(|(_, value)| value_json(&value)).unwrap_or(Json::Null)
}

#[test]
fn a_link_or_a_toasts_click_to_a_team_chat_opens_it_as_the_teams() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    // A toast about the chat, clicked: Windows hands the app the toast's link.
    let xml = wavex_notify::toast_xml("Q3 numbers", "Run finished", Some("tc-q3"));
    let launch = xml.split("launch=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("the toast names a link");
    crate::links::open(launch);
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(state_of(&app, "shell_route_path"), json!("/session/tc-q3"));
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("Q3 numbers") && bar.contains("Atlas · Northwind"), "{bar}");
    assert!(app.find("role:textbox \"Message\"").is_some(), "it is written in as the team's: {}", app.tree());
    assert_eq!(state_of(&app, "shell_team_chats")["tc-q3"], json!("t-atlas"), "known for a team's from now on");

    // One the agent started, by the notification's own form of link: read, never written to.
    crate::links::open(&wavex_notify::link("tc-q3-sources"));
    app.frames(40);
    assert_eq!(state_of(&app, "shell_route_path"), json!("/session/tc-q3-sources"));
    assert!(has(&mut app, "Atlas started this chat. You can read it, but not write in it."), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_link_to_a_team_chat_before_the_team_was_heard_from_opens_it_once_it_is() {
    let asked = Asked::default();
    let mut app = pages(asked.clone(), no_apps());
    run(&mut app, "agents_page.team");
    // Nothing of the team is known yet: the link can't tell the chat for a team's.
    crate::links::open(&wavex_notify::link("tc-q3"));
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(state_of(&app, "shell_route_path"), json!("/session/tc-q3"));
    // Heard from, the team names it: it is shown as the team's, and kept as one for the next start.
    run(&mut app, "team_page.member");
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("Q3 numbers") && bar.contains("Atlas · Northwind"), "{bar}");
    assert_eq!(state_of(&app, "shell_team_chats")["tc-q3"], json!("t-atlas"));
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_team_chat_open_last_is_open_again_after_a_restart() {
    let dir = std::env::temp_dir().join(format!("wavex-team-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    crate::roster::tests::STORAGE.with(|kept| *kept.borrow_mut() = Some(dir.clone()));
    let asked = Asked::default();
    {
        let mut first = opened(&asked, "member");
        run(&mut first, "team_page.chat.tc-q3");
        assert!(first.find("#chat-team-bar").is_some(), "{}", first.tree());
        first.host.save();
    }
    // Started again: the team isn't heard from yet, the person's own chats are there, and the chat it was on is none of theirs.
    let mut again = pages(asked.clone(), no_apps());
    crate::roster::tests::STORAGE.with(|kept| *kept.borrow_mut() = None);
    run(&mut again, "agents_page.team");
    // Longer than the wait for a chat the lists don't know yet: it is never traded for the person's latest.
    again.frames(200);
    assert_eq!(again.error(), None);
    assert_eq!(state_of(&again, "shell_route_path"), json!("/session/tc-q3"), "{}", again.tree());
    assert!(again.find("#chat-team-bar").is_some(), "{}", again.tree());
    run(&mut again, "team_page.member");
    let bar = tree_under(&mut again, "#chat-team-bar");
    assert!(bar.contains("Q3 numbers") && bar.contains("Atlas · Northwind"), "{bar}");
    assert!(again.find("role:textbox \"Message\"").is_some(), "{}", again.tree());
    assert_eq!(warned(&again), Vec::<String>::new());
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_finds_the_members_team_chats_and_opens_one_as_the_teams() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    assert!(app.host.run_command("shell.palette"));
    app.wait_until(|app| app.find("#palette-search").is_some());
    app.frames(20);
    app.type_text("#palette-search", "Q3 numbers");
    app.frames(20);
    let row = "role:option \"Q3 numbers\"";
    assert!(app.find(row).is_some(), "{}", app.texts().join("|"));
    // Found by its agent's name too.
    app.fill("#palette-search", "Atlas");
    app.frames(20);
    assert!(app.find("role:option \"Collect the sources\"").is_some(), "{}", app.texts().join("|"));
    app.fill("#palette-search", "Q3 numbers");
    app.frames(20);
    app.click(row);
    app.frames(40);
    assert_eq!(app.error(), None);
    assert_eq!(state_of(&app, "shell_route_path"), json!("/session/tc-q3"));
    assert!(app.find("#chat-team-bar").is_some(), "{}", app.tree());
    assert_eq!(state_of(&app, "shell_team_chats")["tc-q3"], json!("t-atlas"));
    // The palette's own highlight (ds/command_palette.luau, `rounded = row_corner`) is linted for any row it lights, a team's or not: not this page's.
    let warned: Vec<String> = warned(&app).into_iter().filter(|w| !w.contains("command_palette.luau")).collect();
    assert_eq!(warned, Vec::<String>::new());
}

#[test]
fn the_team_is_named_by_its_organization_where_the_account_names_it() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    let section = tree_under(&mut app, "#team-agents");
    assert!(section.contains("Team · Northwind"), "{section}");
    let orgs = asked.borrow().iter().filter(|(name, _)| name == "account.orgs").count();
    assert_eq!(orgs, 1, "asked once: {:?}", asked.borrow());
    run(&mut app, "team_page.admin");
    run(&mut app, "team_page.member");
    assert_eq!(asked.borrow().iter().filter(|(name, _)| name == "account.orgs").count(), 1, "and not again for the same team");

    // An account that doesn't name the team's organization: the team is the team.
    ORGS.with(|orgs| *orgs.borrow_mut() = json!([{ "id": "om_2", "organization_id": "org-2", "name": "Elsewhere" }]));
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    let section = tree_under(&mut app, "#team-agents");
    assert!(!section.contains("Elsewhere") && !section.contains("Team ·"), "{section}");
    run(&mut app, "team_page.chat.tc-q3");
    let bar = tree_under(&mut app, "#chat-team-bar");
    assert!(bar.contains("Atlas · Team"), "{bar}");
    ORGS.with(|orgs| *orgs.borrow_mut() = northwind());
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// What the editor's select called `label` shows as picked, read off its button.
fn picked_in(app: &mut TestApp, label: &str) -> String {
    tree_under(app, &format!("#agent-edit >> role:button \"{label}\""))
}

/// Whether `target` is there and shows: a closed menu keeps its rows, unseen, and a search finds them too.
fn shows(app: &mut TestApp, target: &str) -> bool {
    let Some(node) = app.find(target) else { return false };
    let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(node), &options);
    let text = zgx_script::driver::tree_lines_text(&lines, hidden);
    !text.lines().next().unwrap_or_default().contains(" hidden")
}

/// Tabs from where the focus is until it is on `target`, as a person would: whether it got there.
fn tab_to(app: &mut TestApp, target: &str) -> bool {
    for _ in 0..40 {
        if app.ui.input.focused().is_some() && app.ui.input.focused() == app.find(target) {
            return true;
        }
        app.key(zgx::input::Key::Tab);
        app.frames(3);
    }
    false
}

#[test]
fn the_team_editors_harness_and_model_are_picked_with_the_keyboard() {
    use zgx::input::Key;
    let asked = Asked::default();
    let mut app = opened(&asked, "admin");
    run(&mut app, "team_page.edit");
    let harness = "#agent-edit >> role:button \"Harness\"";
    let model = "#agent-edit >> role:button \"Model for new chats\"";
    // A closed list is kept, unseen: it is open while its first row shows.
    let open = |app: &mut TestApp| shows(app, "#select-option-1");

    // Tab reaches the harness from the name.
    app.click("#agent-edit >> role:textbox \"Name\"");
    app.frames(5);
    assert!(tab_to(&mut app, harness), "Tab never reached the harness: {}", tree_under(&mut app, "#agent-edit-team-model"));
    assert!(picked_in(&mut app, "Harness").contains("Claude Code"));

    // An arrow opens it; Esc closes it and nothing changes, wherever the arrows went.
    app.key(Key::ArrowDown);
    app.frames(20);
    assert!(open(&mut app), "an arrow opens it: {}", app.tree());
    app.key(Key::ArrowDown);
    app.frames(5);
    app.key(Key::Escape);
    app.frames(30);
    assert!(!open(&mut app), "Esc closes it: {}", app.tree());
    assert!(picked_in(&mut app, "Harness").contains("Claude Code"), "Esc changes nothing: {}", picked_in(&mut app, "Harness"));
    assert!(app.find("role:dialog >> role:textbox \"Name\"").is_some(), "Esc closed the list, not the editor");

    // Open again: the arrows go to the next one and Enter takes it.
    if app.ui.input.focused() != app.find(harness) {
        assert!(tab_to(&mut app, harness));
    }
    app.key(Key::ArrowDown);
    app.frames(20);
    app.key(Key::ArrowDown);
    app.frames(5);
    app.key(Key::Enter);
    app.frames(30);
    assert!(!open(&mut app), "Enter closes it: {}", app.tree());
    assert!(picked_in(&mut app, "Harness").contains("Codex"), "{}", picked_in(&mut app, "Harness"));

    // One the device says doesn't fit a member's chat is passed over: the arrows don't stop on it, Enter can't take it.
    if app.ui.input.focused() != app.find(harness) {
        assert!(tab_to(&mut app, harness));
    }
    app.key(Key::ArrowDown);
    app.frames(20);
    app.key(Key::ArrowDown);
    app.frames(5);
    app.key(Key::Enter);
    app.frames(30);
    let now = picked_in(&mut app, "Harness");
    assert!(!now.contains("Yolo"), "a greyed-out harness was taken: {now}");
    if open(&mut app) {
        app.key(Key::Escape);
        app.frames(30);
    }
    // Back to Codex, whichever way the arrows wrapped.
    if !picked_in(&mut app, "Harness").contains("Codex") {
        pick(&mut app, "Harness", "Codex");
    }

    // The model, the next field on: Tab, an arrow, an arrow, Enter.
    if app.ui.input.focused() != app.find(harness) {
        assert!(tab_to(&mut app, harness));
    }
    assert!(tab_to(&mut app, model), "Tab never reached the model: {}", tree_under(&mut app, "#agent-edit-team-model"));
    app.key(Key::ArrowDown);
    app.frames(20);
    assert!(open(&mut app), "{}", app.tree());
    let mut tries = 0;
    while !picked_in(&mut app, "Model for new chats").contains("GPT-5.5") && tries < 3 {
        if !open(&mut app) {
            app.key(Key::ArrowDown);
            app.frames(20);
        }
        app.key(Key::ArrowDown);
        app.frames(5);
        app.key(Key::Enter);
        app.frames(30);
        tries += 1;
    }
    assert!(picked_in(&mut app, "Model for new chats").contains("GPT-5.5"), "{}", picked_in(&mut app, "Model for new chats"));

    app.click("role:dialog >> role:button \"Save\"");
    app.frames(40);
    let (name, args) = last(&asked);
    assert_eq!(name, "team.save_agent");
    assert_eq!(args["agent"]["config"], json!({ "harness": "codex", "model": "gpt-5.5", "sandbox": "workspace-write" }), "{args}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

/// Pictures of the team's states in the light theme and the dark, for a look by eye:
/// `AUDIT_OUT=<folder> cargo xwin test --bin wavex-zgx --target x86_64-pc-windows-msvc team_shots -- --ignored`.
#[test]
#[ignore = "run on purpose: writes pictures for the visual audit"]
fn team_shots() {
    let out = std::path::PathBuf::from(std::env::var("AUDIT_OUT").expect("AUDIT_OUT: where the pictures go"));
    std::fs::create_dir_all(&out).unwrap();
    let scale: f32 = std::env::var("AUDIT_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.);
    for theme in ["light", "dark"] {
        let dark = theme == "dark";
        let shot = |app: &mut TestApp, name: &str| {
            let path = out.join(format!("team-{theme}-{name}.png"));
            crate::audit_shots::picture(app, (1400., 1000.), scale, dark, None, &path).unwrap();
        };
        let at = |state: &str| {
            let asked = Asked::default();
            let mut app = opened(&asked, state);
            run(&mut app, &format!("theme_{theme}"));
            (app, asked)
        };

        // The editor of an agent there is, its harness list open: one greyed out, with why.
        let (mut app, _asked) = at("admin");
        run(&mut app, "team_page.edit");
        shot(&mut app, "editor");
        app.click("#agent-edit >> role:button \"Harness\"");
        app.frames(30);
        shot(&mut app, "editor-harness-open");

        // Archiving one, asked first.
        let (mut app, _asked) = at("manager");
        run(&mut app, "team_page.agent.t-atlas");
        app.click("#team-agent-page >> role:button \"More\"");
        app.frames(20);
        menu_row(&mut app, "Archive");
        app.frames(30);
        shot(&mut app, "archive-dialog");

        // A chat the member may no longer open.
        let (mut app, _asked) = at("member");
        run(&mut app, "team_page.demoted");
        run(&mut app, "team_page.chat.tc-q3");
        shot(&mut app, "no-right");

        // Words waiting for the team's device.
        let (mut app, _asked) = at("member");
        run(&mut app, "team_page.chat.tc-q3");
        app.fill("role:textbox \"Message\"", "And against last year?");
        app.click("#chat-composer >> role:button \"Queue message\"");
        app.frames(30);
        run(&mut app, "team_page.queued");
        // The queue folds to a pill: opened, its row says what it waits for.
        if let Some(pill) = ["#chat-composer >> role:button \"Queued\"", "role:button \"Queued\"", "\"Queued\""].into_iter().find(|t| app.find(t).is_some()) {
            app.click(pill);
            app.frames(30);
        }
        shot(&mut app, "waiting");

        // An agent's page with apps it was given since the member agreed.
        let (mut app, _asked) = at("member");
        run(&mut app, "team_page.agent.t-atlas");
        run(&mut app, "team_page.apps");
        run(&mut app, "team_page.pending");
        shot(&mut app, "new-since");
    }
}

#[test]
fn words_whose_run_failed_before_the_chat_showed_them_wait_no_more() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.chat.tc-q3");
    app.fill("role:textbox \"Message\"", "And against last year?");
    app.click("#chat-composer >> role:button \"Queue message\"");
    app.frames(30);
    assert!(has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    // The team's device failed the run, and the words never showed in the chat: the line goes with the failure, not 20 seconds on.
    run(&mut app, "team_page.failed_unseen");
    assert!(!has(&mut app, "Waiting for the team's device"), "{:?}", app.texts());
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn the_team_is_named_as_the_engine_heard_it_before_the_accounts_list() {
    assert_eq!(shown(&json!({ "orgId": "org-1", "orgName": " Northwind Traders " }), AT)["orgName"], json!("Northwind Traders"));
    assert_eq!(shown(&json!({ "orgId": "org-1", "orgName": "  " }), AT)["orgName"], Json::Null);
    assert_eq!(shown(&said(), AT)["orgName"], Json::Null);

    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    assert!(tree_under(&mut app, "#team-agents").contains("Team · Northwind"));
    run(&mut app, "team_page.org_named");
    let section = tree_under(&mut app, "#team-agents");
    assert!(section.contains("Team · Northwind Traders"), "the engine's name comes first: {section}");
    assert_eq!(warned(&app), Vec::<String>::new());
}

#[test]
fn a_chat_whose_own_device_is_gone_is_only_read_while_its_agent_lives_on() {
    let asked = Asked::default();
    let mut app = opened(&asked, "member");
    run(&mut app, "team_page.chat_device_gone");
    run(&mut app, "team_page.chat.tc-q3");
    // The chat's reason, not its agent's: Atlas has a home, this chat's device is gone.
    assert!(says(&mut app, "The device this chat ran on is no longer one of the team's"), "{:?}", app.texts());
    assert!(!says(&mut app, "This chat's agent has no reachable device"), "{:?}", app.texts());
    assert!(app.find("role:textbox \"Message\"").is_none(), "{}", app.tree());
    // Its other chats are as they were.
    run(&mut app, "team_page.chat.tc-plan");
    assert!(app.find("role:textbox \"Message\"").is_some(), "{}", app.tree());
    assert_eq!(warned(&app), Vec::<String>::new());
}
