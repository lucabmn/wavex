use chrono::Utc;
use wavex_doc::RegistryDoc;
use wavex_proto::{
    ChangeRequestState, ChangeRequestSummary, Chat, ChatConfig, CheckoutChangeRequestStatus,
    ChatTask, ChildKind, ConversationSourceContext, Device, HarnessId, ReasoningLevel,
    SandboxLevel, Session, SessionStatus, SessionWaiting, SidebarPinChange, SidebarSectionChange,
    Space, TaskLane, WaitingKind, WaitingOn,
};

use crate::client::ms;
use crate::config::DemoFixture;
use crate::rpc::capability;
use crate::workspace::HeldRequests;

use super::team;

pub(crate) const MAC: &str = "dev-mac";
pub(crate) const VPS: &str = "dev-vps";
pub(crate) const STUDIO: &str = "dev-studio";

pub(crate) struct DemoChat {
    pub id: &'static str,
    pub space: Option<&'static str>,
    pub device: &'static str,
    pub title: &'static str,
    pub preview: &'static str,
    pub harness: HarnessId,
    pub model: &'static str,
    pub reasoning: ReasoningLevel,
    pub branch: Option<&'static str>,
    pub pr: Option<(u64, ChangeRequestState, &'static str)>,
    pub status: Option<SessionStatus>,
    pub last_ago_ms: i64,
    pub created_ago_ms: i64,
    pub seen: bool,
    pub archived: bool,
    pub parent: Option<&'static str>,
    pub waiting_on: Option<&'static str>,
    pub sleep: Option<(i64, i64)>,
    pub delegated: bool,
    /// The agent whose chat it is: its main chat, or a task of its.
    pub agent: Option<&'static str>,
    /// The chat that handed the task over; none when the person did.
    pub assigned_by: Option<&'static str>,
    pub lane: Option<TaskLane>,
    /// What the agent said it needs the person for.
    pub needs: Option<&'static str>,
    /// Its last turn ran to the end.
    pub completed: bool,
}

/// A chat nothing is said of but where it is and what it is called.
pub(crate) fn plain(
    id: &'static str,
    space: Option<&'static str>,
    device: &'static str,
    title: &'static str,
    preview: &'static str,
) -> DemoChat {
    DemoChat {
        id,
        space,
        device,
        title,
        preview,
        harness: HarnessId::ClaudeCode,
        model: "claude-fable-5",
        reasoning: ReasoningLevel::XHigh,
        branch: None,
        pr: None,
        status: None,
        last_ago_ms: HOUR,
        created_ago_ms: DAY,
        seen: true,
        archived: false,
        parent: None,
        waiting_on: None,
        sleep: None,
        delegated: false,
        agent: None,
        assigned_by: None,
        lane: None,
        needs: None,
        completed: false,
    }
}

fn waiting_on_children(parent: &str, all: &[DemoChat], now: i64) -> Option<SessionWaiting> {
    let open: Vec<&DemoChat> = all
        .iter()
        .filter(|c| c.delegated && c.parent == Some(parent))
        .filter(|c| matches!(c.status, Some(SessionStatus::Working | SessionStatus::AwaitingInput)))
        .collect();
    let since = open.iter().map(|c| now - c.created_ago_ms).min()?;
    Some(SessionWaiting {
        since: ms(since),
        on: open
            .iter()
            .map(|c| WaitingOn {
                id: format!("task-{}", c.id),
                kind: WaitingKind::SubagentChat,
                label: c.title.into(),
                child_chat_id: Some(c.id.into()),
                device_id: Some(c.device.into()),
                harness: Some(c.harness),
                started_at: Some(ms(now - c.created_ago_ms)),
            })
            .collect(),
    })
}

pub(crate) const MIN: i64 = 60_000;
pub(crate) const HOUR: i64 = 60 * MIN;
pub(crate) const DAY: i64 = 24 * HOUR;

pub(crate) fn chats() -> Vec<DemoChat> {
    use ChangeRequestState::*;
    use HarnessId::*;
    use ReasoningLevel::*;
    let chat = plain;
    vec![
        DemoChat {
            branch: Some("veil-fade"),
            pr: Some((90, Open, "Stream pull request status on every client")),
            status: Some(SessionStatus::Working),
            last_ago_ms: 40_000,
            created_ago_ms: HOUR,
            ..chat(
                "chat-veil",
                Some("space-wavex"),
                MAC,
                "Streaming veil on transcript rows",
                "Opening the PR now. Running the checks first:",
            )
        },
        DemoChat {
            branch: Some("catalog-sync"),
            pr: Some((84, Merged, "Synchronize model catalogs")),
            status: Some(SessionStatus::AwaitingInput),
            last_ago_ms: 2 * MIN,
            created_ago_ms: 2 * HOUR,
            seen: false,
            model: "claude-opus-5",
            ..chat(
                "chat-picker",
                Some("space-wavex"),
                MAC,
                "Model picker catalog sync",
                "Before I wire the RPC, two decisions:",
            )
        },
        DemoChat {
            harness: Codex,
            model: "gpt-5.6-terra",
            reasoning: High,
            branch: Some("fix/tool-colors"),
            pr: Some((77, Closed, "Refine tool group colors")),
            last_ago_ms: 15 * MIN,
            seen: false,
            ..chat(
                "chat-tabs",
                Some("space-wavex"),
                MAC,
                "Tool group header colors",
                "Done — failed children stay quiet.",
            )
        },
        DemoChat {
            status: Some(SessionStatus::Errored),
            last_ago_ms: 33 * MIN,
            seen: false,
            ..chat(
                "chat-errored",
                Some("space-edge"),
                VPS,
                "Durable Object hibernation flush",
                "Harness exited with status 1: rate limited",
            )
        },
        DemoChat {
            last_ago_ms: DAY,
            created_ago_ms: 2 * DAY,
            ..chat(
                "chat-deploy",
                Some("space-edge"),
                VPS,
                "Wrangler deploy hygiene",
                "Hibernation-safe flush timer",
            )
        },
        DemoChat {
            branch: Some("scroll-pinning"),
            pr: Some((
                102,
                Open,
                "Clamp transcript offset on every geometry change",
            )),
            last_ago_ms: 80 * MIN,
            seen: false,
            sleep: Some((-30 * MIN, DAY)),
            harness: Codex,
            model: "gpt-6-astra",
            reasoning: Ultra,
            ..chat(
                "chat-ios-scroll",
                Some("space-mobile"),
                MAC,
                "Transcript scroll pinning",
                "Clamp the invariant on every geometry change",
            )
        },
        DemoChat {
            last_ago_ms: 5 * HOUR,
            status: Some(SessionStatus::Idle),
            waiting_on: Some("xcodebuild test -scheme Wavex"),
            ..chat(
                "chat-ios-keyboard",
                Some("space-mobile"),
                MAC,
                "Keyboard avoidance for composer",
                "Tracking keyboardLayoutGuide fixes it",
            )
        },
        DemoChat {
            last_ago_ms: 2 * HOUR,
            model: "claude-sonnet-5",
            reasoning: Medium,
            ..chat(
                "chat-home",
                None,
                MAC,
                "Clean up ~/Downloads",
                "Found 412 items older than 90 days.",
            )
        },
        DemoChat {
            last_ago_ms: 2 * MIN,
            ..chat(
                "chat-visuals",
                None,
                MAC,
                "Agent visuals",
                "A dashboard, a canvas, a scene and a shader.",
            )
        },
        DemoChat {
            last_ago_ms: 10 * MIN,
            ..chat(
                "chat-cjk",
                Some("space-wavex-vps"),
                VPS,
                "多言語テキストのレイアウト 🌏",
                "日本語の長い段落です。",
            )
        },
        DemoChat {
            last_ago_ms: 5 * DAY,
            created_ago_ms: 6 * DAY,
            sleep: Some((3 * HOUR, 2 * HOUR)),
            model: "",
            ..chat(
                "chat-blog",
                Some("space-blog"),
                STUDIO,
                "Draft the launch post",
                "## Outline",
            )
        },
        DemoChat {
            last_ago_ms: 3 * MIN,
            created_ago_ms: 20 * MIN,
            status: Some(SessionStatus::Idle),
            ..chat(
                "chat-release",
                Some("space-wavex"),
                MAC,
                "Release check",
                "Four subagents are on it; I'll summarise when they report back.",
            )
        },
        DemoChat {
            parent: Some("chat-release"),
            delegated: true,
            harness: Codex,
            model: "gpt-5.6-terra",
            reasoning: High,
            status: Some(SessionStatus::AwaitingInput),
            last_ago_ms: MIN,
            created_ago_ms: 4 * MIN,
            ..chat(
                "chat-release-audit",
                Some("space-wavex-vps"),
                VPS,
                "Audit the parser",
                "Codex wants to run a fuzz target.",
            )
        },
        DemoChat {
            parent: Some("chat-release"),
            delegated: true,
            model: "claude-haiku-5-5",
            reasoning: Medium,
            status: Some(SessionStatus::Working),
            last_ago_ms: 20_000,
            created_ago_ms: 4 * MIN - 1_000,
            ..chat(
                "chat-release-notes",
                Some("space-wavex"),
                MAC,
                "Draft the release notes",
                "Reading the commits since 0.3.19.",
            )
        },
        DemoChat {
            parent: Some("chat-release"),
            delegated: true,
            model: "claude-haiku-5-5",
            reasoning: Medium,
            status: Some(SessionStatus::AwaitingInput),
            last_ago_ms: 40_000,
            created_ago_ms: 4 * MIN - 1_500,
            ..chat(
                "chat-release-branch",
                Some("space-wavex"),
                MAC,
                "Cut the release branch",
                "Which branch should 0.3.21 be cut from?",
            )
        },
        DemoChat {
            parent: Some("chat-release"),
            delegated: true,
            model: "claude-haiku-5-5",
            reasoning: Medium,
            last_ago_ms: 2 * MIN,
            created_ago_ms: 4 * MIN - 2_000,
            ..chat(
                "chat-release-bench",
                Some("space-wavex"),
                MAC,
                "Time the benchmark",
                "bench.py: 0.90s for 60 runs.",
            )
        },
        DemoChat {
            parent: Some("chat-veil"),
            last_ago_ms: 30 * MIN,
            ..chat(
                "chat-side",
                Some("space-wavex"),
                MAC,
                "Side chat: veil timing",
                "α = 0.2 over inter-append gaps",
            )
        },
        DemoChat {
            parent: Some("chat-veil"),
            harness: Codex,
            model: "gpt-5.6-terra",
            reasoning: High,
            last_ago_ms: 6 * MIN,
            ..chat(
                "chat-side-easing",
                Some("space-wavex"),
                MAC,
                "Spring vs. power curve for the veil",
                "Keep the curve; use the spring only for the follow scroll.",
            )
        },
        DemoChat {
            archived: true,
            last_ago_ms: 3 * DAY,
            created_ago_ms: 4 * DAY,
            ..chat(
                "chat-oklch",
                Some("space-wavex"),
                MAC,
                "OKLCH conversion drift",
                "Gamma encode matches now.",
            )
        },
        DemoChat {
            archived: true,
            harness: Codex,
            model: "gpt-5.5",
            reasoning: High,
            last_ago_ms: 6 * DAY,
            created_ago_ms: 7 * DAY,
            ..chat(
                "chat-presence",
                Some("space-edge"),
                VPS,
                "Presence beat coalescing",
                "Batched to one beat per 25s.",
            )
        },
    ]
}

pub(crate) fn spaces(now: i64) -> Vec<Space> {
    let space =
        |id: &str, device: &str, path: &str, name: Option<&str>, git: bool, ago: i64| Space {
            id: id.into(),
            device_id: device.into(),
            path: path.into(),
            name: name.map(str::to_owned),
            git_detected: git,
            git_checked_at: git.then(|| ms(now)),
            checkout_id: git.then(|| format!("co-{id}")),
            repository_id: None,
            github_repo: None,
            icon: None,
            created_at: ms(now - ago),
        };
    let wavex = |mut space: Space| {
        space.repository_id = Some("github.com/lucabmn/wavex".into());
        space.github_repo = Some("acme/web".into());
        space
    };
    vec![
        space(
            "space-blog",
            STUDIO,
            "/Users/dev/Projects/blog",
            None,
            false,
            20 * DAY,
        ),
        wavex(space(
            "space-wavex",
            MAC,
            "/Users/dev/wavex",
            None,
            true,
            9 * DAY,
        )),
        wavex(space(
            "space-wavex-vps",
            VPS,
            "/srv/src/wavex",
            None,
            true,
            6 * DAY,
        )),
        space("space-edge", VPS, "/srv/deploys/edge", None, true, 4 * DAY),
        space(
            "space-mobile",
            MAC,
            "/Users/dev/wavex-ios",
            Some("Wavex iOS"),
            true,
            2 * DAY,
        ),
    ]
}

pub(crate) fn devices(self_id: &str, self_name: &str, now: i64) -> Vec<Device> {
    let device =
        |id: &str, name: &str, platform: &str, version: &str, caps: bool, seen: i64| Device {
            id: id.into(),
            name: name.into(),
            platform: platform.into(),
            last_seen_at: Some(ms(seen)),
            created_at: Some(ms(now - 30 * DAY)),
            version: Some(version.into()),
            cursor_sdk_version: None,
            capabilities: match (caps, id == MAC) {
                // The MacBook runs sandbox machines for the agents at home on it.
                (true, true) => {
                    let mut caps = host_capabilities();
                    caps.push(wavex_proto::capabilities::SANDBOX_DEVICE_V1.to_owned());
                    caps
                }
                (true, false) => host_capabilities(),
                (false, _) => Vec::new(),
            },
            placement: Default::default(),
        };
    vec![
        device(
            MAC,
            "MacBook Pro",
            "macos",
            env!("CARGO_PKG_VERSION"),
            true,
            now,
        ),
        device(
            VPS,
            "hetzner-01",
            "linux",
            env!("CARGO_PKG_VERSION"),
            true,
            now,
        ),
        device(
            STUDIO,
            "Mac Studio",
            "macos",
            "0.2.80",
            false,
            now - 3 * DAY,
        ),
        device(
            self_id,
            self_name,
            "ios",
            env!("CARGO_PKG_VERSION"),
            false,
            now,
        ),
    ]
}

/// What a demo computer on a current build says it can do.
pub(crate) fn host_capabilities() -> Vec<String> {
    capability::ALL_QUEUE
        .iter()
        .chain([&capability::PROVIDER_SWITCH_V1])
        .chain(&team::REQUEST_CAPABILITIES)
        .chain([&wavex_proto::capabilities::AGENTS_V1])
        .map(|c| (*c).to_owned())
        .collect()
}

pub(crate) const ONLINE: &[&str] = &[MAC, VPS, team::SANDBOX, team::SERVER];

#[derive(Default)]
pub(crate) struct Seeded {
    pub change_requests: Vec<CheckoutChangeRequestStatus>,
    /// What the computers hold for the person to answer.
    pub requests: HeldRequests,
}

pub(crate) fn seed(
    doc: &mut RegistryDoc,
    fixture: DemoFixture,
    self_id: &str,
    self_name: &str,
) -> Result<Seeded, wavex_doc::DocError> {
    let now = crate::now_ms();
    let all_devices = devices(self_id, self_name, now);
    let mut change_requests = Vec::new();
    match fixture {
        DemoFixture::IosOnly => {
            if let Some(phone) = all_devices.iter().find(|d| d.id == self_id) {
                doc.upsert_device(phone)?;
            }
            doc.reconcile_sidebar_pins(true)?;
            return Ok(Seeded::default());
        }
        DemoFixture::NoProjects => {
            for device in &all_devices {
                doc.upsert_device(device)?;
            }
            doc.reconcile_sidebar_pins(true)?;
            return Ok(Seeded::default());
        }
        DemoFixture::Standard => {}
    }
    for device in &all_devices {
        doc.upsert_device(device)?;
    }
    let spaces = spaces(now);
    for space in &spaces {
        doc.upsert_space(space)?;
    }
    team::seed(doc, host_capabilities(), now)?;
    let all: Vec<DemoChat> = chats().into_iter().chain(team::chats()).collect();
    for demo in &all {
        let space = demo.space.and_then(|id| spaces.iter().find(|s| s.id == id));
        let last = now - demo.last_ago_ms;
        let source_context = match (demo.branch, space) {
            (Some(branch), Some(space)) => Some(ConversationSourceContext {
                checkout_id: format!("co-{}", demo.id),
                repo_root: space.path.clone(),
                cwd: space.path.clone(),
                branch: branch.into(),
                head_sha: None,
                observed_at: ms(last),
            }),
            _ => None,
        };
        let chat = Chat {
            id: demo.id.into(),
            device_id: demo.device.into(),
            title: Some(demo.title.into()),
            archived: demo.archived,
            cwd: Some(space.map_or_else(|| "~".to_owned(), |s| s.path.clone())),
            branch: demo
                .branch
                .map(str::to_owned)
                .or_else(|| space.filter(|s| s.git_detected).map(|_| "main".to_owned())),
            checkout_id: source_context.as_ref().map(|s| s.checkout_id.clone()),
            source_context: source_context.clone(),
            config: Some(ChatConfig {
                harness: demo.harness,
                model: (!demo.model.is_empty()).then(|| demo.model.into()),
                reasoning: Some(demo.reasoning),
                model_options: Default::default(),
                sandbox: SandboxLevel::WorkspaceWrite,
                access: Default::default(),
                plan: false,
            }),
            last_message_preview: Some(demo.preview.into()),
            last_message_at: Some(ms(last)),
            created_at: ms(now - demo.created_ago_ms.max(demo.last_ago_ms + MIN)),
            harness_session_id: None,
            harness_session_cwd: None,
            harness_session_harness: None,
            space_id: demo.space.map(str::to_owned),
            last_seen_at: Some(ms(if demo.seen { last } else { last - MIN })),
            room_gen: Some(2),
            parent_chat_id: demo.parent.map(str::to_owned),
            child_kind: demo.delegated.then_some(ChildKind::Subagent),
            sleep: None,
            agent_id: None,
            task: None,
            member_id: None,
        };
        doc.upsert_chat(&chat)?;
        // Each its own write, as on a computer: a chat's upsert names none
        // of them.
        if let Some(agent) = demo.agent {
            doc.set_chat_agent(demo.id, Some(agent))?;
        }
        if demo.assigned_by.is_some() || demo.lane.is_some() {
            doc.set_chat_task(
                demo.id,
                &ChatTask { assigned_by: demo.assigned_by.map(str::to_owned), lane: demo.lane, ..Default::default() },
            )?;
        }
        if demo.needs.is_some() {
            doc.set_chat_needs(demo.id, demo.needs)?;
        }
        let status = demo.status.or(demo.completed.then_some(SessionStatus::Idle));
        if let Some(status) = status {
            doc.upsert_session(&Session {
                last_completed_turn: demo.completed.then(|| format!("turn-{}", demo.id)),
                last_turn_outcome: None,
                terminal_activity: None,
                running_subagents: 0,
                background_tasks: Vec::new(),
                chat_id: demo.id.into(),
                device_id: demo.device.into(),
                status,
                started_at: Some(ms(now - 95_000)),
                updated_at: Utc::now(),
                waiting: demo
                    .waiting_on
                    .map(|command| SessionWaiting {
                        since: ms(last),
                        on: vec![WaitingOn::runtime(format!("bg-{}", demo.id), WaitingKind::Process, command)],
                    })
                    .or_else(|| waiting_on_children(demo.id, &all, now)),
                blocked_on_wait: false,
            })?;
        }
        if let Some((until_in, slept_ago)) = demo.sleep {
            doc.set_chat_sleep(demo.id, Some(ms(now + until_in)), ms(now - slept_ago))?;
        }
        if let (Some((number, state, title)), Some(source)) = (demo.pr, &source_context) {
            change_requests.push(CheckoutChangeRequestStatus {
                checkout_id: source.checkout_id.clone(),
                device_id: demo.device.into(),
                cwd: source.repo_root.clone(),
                branch: source.branch.clone(),
                change_request: Some(ChangeRequestSummary {
                    provider: "github".into(),
                    number,
                    title: title.into(),
                    url: format!("https://github.com/wavex-codes/wavex/pull/{number}"),
                    state,
                    base_ref: "main".into(),
                    head_ref: source.branch.clone(),
                    signals: None,
                }),
                updated_at: Utc::now(),
            });
        }
    }
    doc.reconcile_sidebar_pins(true)?;
    let mut after: Option<String> = None;
    for id in ["chat-veil", "chat-picker"] {
        doc.change_sidebar_pin(&SidebarPinChange::Pin {
            session_id: id.into(),
            after: after.clone(),
            before: None,
        })?;
        after = Some(id.into());
    }
    for (section, name, members) in [
        ("section-p0", "P0", &["chat-tabs", "chat-errored"][..]),
        (
            "section-mobile",
            "Mobile",
            &["chat-ios-scroll", "chat-ios-keyboard"][..],
        ),
    ] {
        doc.change_sidebar_pin(&SidebarPinChange::Section {
            change: SidebarSectionChange::Create {
                id: section.into(),
                name: name.into(),
            },
        })?;
        for member in members {
            doc.change_sidebar_pin(&SidebarPinChange::Section {
                change: SidebarSectionChange::Assign {
                    session_id: (*member).into(),
                    section_id: Some(section.into()),
                    after: None,
                    before: None,
                },
            })?;
        }
    }
    Ok(Seeded { change_requests, requests: team::requests(now) })
}
