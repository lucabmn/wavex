use wavex_proto::{AccessMode, RunRequest, UserInputAnswer, UserInputQuestion};

pub const ALLOW: &str = "Yes";
pub const DENY: &str = "No";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Edit,
    Other,
}

pub fn allowed_without_asking(access: AccessMode, action: Action) -> bool {
    match access {
        AccessMode::FullAccess => true,
        AccessMode::AutoAcceptEdits => action == Action::Edit,
        AccessMode::Auto | AccessMode::Supervised => false,
    }
}

/// Marks a run as held: it is started with a limit that nothing said in the
/// chat lifts. The engine sets it for a member's chat on a team's device,
/// where the one who answers a question is the one the limit is there for.
/// Every harness reads it where it would ask for more than the run has: a
/// write outside the run's folder, another access mode, leaving a sandbox.
/// Such a request is refused without being put to anybody. What stays
/// inside the limit is asked as ever.
pub const HELD_ENV: &str = "WAVEX_HELD_RUN";

const HELD_TO_PLAN: &str = "plan";

/// Holds `request`. With `plan` it is held to planning as well: the plan is
/// whoever set the run up's to end, not the chat's.
pub fn hold(request: &mut RunRequest, plan: bool) {
    let how = if plan { HELD_TO_PLAN } else { "1" };
    request.env.insert(HELD_ENV.to_owned(), how.to_owned());
}

pub fn held(request: &RunRequest) -> bool {
    request.env.contains_key(HELD_ENV)
}

pub fn held_to_plan(request: &RunRequest) -> bool {
    request.env.get(HELD_ENV).is_some_and(|how| how == HELD_TO_PLAN)
}

/// What a held run is told when it asks for more than it was started with.
pub const HELD_REFUSAL: &str = "This chat runs with the access its agent was given, and nothing said in the chat gives it more: it writes only in its own folder and keeps its access mode. If the member needs more than that, tell them to ask a team admin";

/// What a run held to planning is told when it wants to start on its plan.
pub const HELD_PLAN_REFUSAL: &str = "This agent only plans in a member's chat: it doesn't start implementing from here. If the member wants the plan carried out, tell them to ask a team admin";

/// Whether `path` names a place in the folder `cwd`, read as a harness reads
/// it: absolute, or from `cwd`. By the names alone, so a link is taken for
/// where it sits and not for where it leads. A path nobody can place (empty,
/// or from a home directory) is outside.
pub fn inside(cwd: &str, path: &str) -> bool {
    use std::path::{Component, Path, PathBuf};
    let path = path.trim();
    if path.is_empty() || path.starts_with('~') {
        return false;
    }
    // `\\?\C:\x` is `C:\x`, said so that `..` in it is no longer read.
    let verbatim = |path: &'_ str| -> String { path.strip_prefix(r"\\?\").unwrap_or(path).to_owned() };
    let (cwd, path) = (verbatim(cwd), verbatim(path));
    let (cwd, path) = (cwd.as_str(), path.as_str());
    let plain = |path: &Path| -> Option<PathBuf> {
        let mut out = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    if !out.pop() {
                        return None;
                    }
                }
                part => out.push(part.as_os_str()),
            }
        }
        Some(out)
    };
    let Some(root) = plain(Path::new(cwd)).filter(|root| root.has_root()) else {
        return false;
    };
    let Some(target) = plain(&root.join(path)) else {
        return false;
    };
    let folded = |path: &Path| -> Vec<String> {
        path.components()
            .map(|part| {
                let part = part.as_os_str().to_string_lossy();
                if cfg!(windows) { part.to_lowercase() } else { part.into_owned() }
            })
            .collect()
    };
    folded(&target).starts_with(&folded(&root))
}

pub fn question(header: impl Into<String>, question: impl Into<String>) -> UserInputQuestion {
    UserInputQuestion {
        note: None,
        id: uuid::Uuid::new_v4().to_string(),
        header: header.into(),
        question: question.into(),
        options: vec![ALLOW.into(), DENY.into()],
        multi_select: false,
        prefill: None,
        multiline: false,
        ..Default::default()
    }
}

pub(crate) fn parent(params: &serde_json::Value) -> Option<String> {
    [params, &params["toolCall"], &params["_meta"]].into_iter().find_map(|p| {
        p["parentToolUseId"].as_str().or_else(|| p["parent_tool_use_id"].as_str())
            .or_else(|| p["parentToolCallId"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned)
    })
}

pub(crate) fn details<'a>(options: impl Iterator<Item = &'a serde_json::Value>) -> Option<Vec<Option<String>>> {
    let details: Vec<_> = options.map(|o| o["description"].as_str().map(str::trim)
        .filter(|s| !s.is_empty()).map(str::to_owned)).collect();
    details.iter().any(Option::is_some).then_some(details)
}

pub(crate) fn plan(value: &serde_json::Value) -> Option<String> {
    let text = value.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    const LIMIT: usize = 32 * 1024;
    Some(if text.len() > LIMIT {
        format!("{}...", &text[..text.floor_char_boundary(LIMIT - 3)])
    } else {
        text.to_owned()
    })
}

pub(crate) fn always(question: &UserInputQuestion, answers: &[UserInputAnswer]) -> bool {
    question.can_always == Some(true) && question.plan.is_none()
        && matches!(answers, [answer] if answer.question_id == question.id
            && answer.labels == [wavex_proto::ALWAYS_ALLOW])
}

pub(crate) fn feedback<'a>(question: &UserInputQuestion, answers: &'a [UserInputAnswer]) -> Option<&'a str> {
    let answer = answers.iter().find(|a| a.question_id == question.id)?;
    if let [decision, text, ..] = &answer.labels[..]
        && (decision.eq_ignore_ascii_case(DENY) || decision.eq_ignore_ascii_case("Ask for changes"))
    {
        return Some(text.trim()).filter(|s| !s.is_empty());
    }
    answer.labels.iter().map(|s| s.trim()).find(|s| {
        !s.is_empty() && !s.eq_ignore_ascii_case(DENY) && !s.eq_ignore_ascii_case(ALLOW)
            && !s.eq_ignore_ascii_case("Ask for changes") && !s.eq_ignore_ascii_case(wavex_proto::ALWAYS_ALLOW)
    })
}

pub fn decline_message(question: &UserInputQuestion, answers: &[UserInputAnswer]) -> Option<String> {
    if approved(question, answers) || always(question, answers) {
        return None;
    }
    let text = feedback(question, answers)?;
    Some(if question.plan.is_some() {
        format!("Stay in plan mode and revise the plan with this feedback.\n{text}")
    } else {
        format!("The user declined the action. Their feedback follows.\n{text}")
    })
}

pub fn approved(question: &UserInputQuestion, answers: &[UserInputAnswer]) -> bool {
    answers.iter().any(|a| {
        a.question_id == question.id && a.labels.first().is_some_and(|l| l.eq_ignore_ascii_case(ALLOW))
    })
}

pub fn command(agent: &str, command: &str) -> UserInputQuestion {
    let command = command.trim();
    question(
        "Approve command",
        if command.is_empty() {
            format!("{agent} wants to run a command. Allow it?")
        } else {
            format!("{agent} wants to run `{command}`. Allow it?")
        },
    )
}

pub fn edit(agent: &str, paths: &[&str]) -> UserInputQuestion {
    question(
        "Approve file change",
        if paths.is_empty() {
            format!("{agent} wants to modify files. Allow it?")
        } else {
            format!("{agent} wants to modify {}. Allow it?", paths.join(", "))
        },
    )
}

pub fn tool(agent: &str, tool: &str, detail: Option<&str>) -> UserInputQuestion {
    let detail = detail
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| format!(" ({d})"))
        .unwrap_or_default();
    question(
        "Approve tool",
        format!("{agent} wants to use {tool}{detail}. Allow it?"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cover_what_they_say() {
        use AccessMode::*;
        assert!(allowed_without_asking(FullAccess, Action::Other));
        assert!(allowed_without_asking(AutoAcceptEdits, Action::Edit));
        assert!(!allowed_without_asking(AutoAcceptEdits, Action::Other));
        assert!(!allowed_without_asking(Supervised, Action::Edit));
    }

    #[test]
    fn only_an_explicit_yes_approves() {
        let q = command("Muse", "cargo test");
        assert_eq!(q.question, "Muse wants to run `cargo test`. Allow it?");
        let answer = |labels: &[&str]| {
            vec![UserInputAnswer {
                question_id: q.id.clone(),
                labels: labels.iter().map(|l| l.to_string()).collect(),
            }]
        };
        assert!(approved(&q, &answer(&["Yes"])));
        assert!(!approved(&q, &answer(&["No"])));
        let refused = answer(&["No", "Yes"]);
        assert!(!approved(&q, &refused));
        assert!(decline_message(&q, &refused).unwrap().ends_with("\nYes"));
        assert!(!approved(&q, &answer(&["sure, go ahead"])));
        assert!(!approved(&q, &[]));
    }

    #[test]
    fn a_held_run_says_so_and_how() {
        let mut request: RunRequest =
            serde_json::from_value(serde_json::json!({"prompt": "", "cwd": "/repo", "sandbox": "workspace-write"})).unwrap();
        assert!(!held(&request) && !held_to_plan(&request));
        hold(&mut request, false);
        assert!(held(&request) && !held_to_plan(&request));
        hold(&mut request, true);
        assert!(held(&request) && held_to_plan(&request));
        for told in [HELD_REFUSAL, HELD_PLAN_REFUSAL] {
            assert!(told.ends_with("ask a team admin"), "{told}");
        }
    }

    #[test]
    fn a_path_is_inside_a_folder_by_its_names_alone() {
        let cwd = if cfg!(windows) { r"C:\data\agents\research\members\m-1" } else { "/data/agents/research/members/m-1" };
        for path in ["notes.md", "./notes.md", "sub/deep/notes.md", "sub/../notes.md", " notes.md "] {
            assert!(inside(cwd, path), "{path}");
        }
        assert!(inside(cwd, &format!("{cwd}/notes.md")));
        for path in [
            "",
            "..",
            "../m-2/notes.md",
            "../../memory/MEMORY.md",
            "sub/../../m-2/notes.md",
            "../../../../../../../../etc/passwd",
            "~/.ssh/id_ed25519",
            "/etc/passwd",
        ] {
            assert!(!inside(cwd, path), "{path}");
        }
        // A folder beside it whose name only starts the same.
        assert!(!inside(cwd, &format!("{cwd}-other/notes.md")));
        assert!(!inside("members/m-1", "notes.md"), "a folder nobody can place holds nothing");
        if cfg!(windows) {
            assert!(inside(cwd, r"c:\DATA\agents\research\members\M-1\notes.md"));
            assert!(inside(r"\\?\C:\data\agents\research\members\m-1", r"C:\data\agents\research\members\m-1\notes.md"));
            assert!(!inside(cwd, r"D:\data\agents\research\members\m-1\notes.md"));
        }
    }
}
