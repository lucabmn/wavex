use serde::Serialize;
use serde_json::{Value, json};
use wavex_doc::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry};
use wavex_proto::ToolCall;
use wavex_proto::view::{InputOutcome, input_outcome};

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub include_reasoning: bool,
    pub include_tools: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            include_reasoning: false,
            include_tools: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RenderedMessage {
    pub id: String,
    pub role: MessageRole,
    pub created_at: i64,
    pub created_at_iso: String,
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<MessageStatus>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_input: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

pub fn render_entries(
    entries: &[SessionMessageEntry],
    options: RenderOptions,
) -> Vec<RenderedMessage> {
    render_window(entries, options, false)
}

/// Bound successful tool summaries across a whole read/wait, newest first.
/// Explicit reads and other callers of render_entries retain the full ledger.
pub(crate) fn render_context(
    entries: &[SessionMessageEntry],
    options: RenderOptions,
) -> Vec<RenderedMessage> {
    render_window(entries, options, true)
}

fn render_window(
    entries: &[SessionMessageEntry],
    options: RenderOptions,
    compact: bool,
) -> Vec<RenderedMessage> {
    let mut budget = 2048usize;
    let mut messages = Vec::with_capacity(entries.len());
    for entry in entries.iter().rev() {
        let mut eligible = Vec::new();
        let mut message = render_one(entry, options, &mut eligible);
        if compact && entry.role == MessageRole::Assistant {
            let mut seen = std::collections::HashSet::new();
            let mut omitted = 0;
            for index in eligible.into_iter().rev() {
                let line = &mut message.tools[index];
                if line.len() > budget || !seen.insert(line.clone()) {
                    line.clear();
                    omitted += 1;
                } else {
                    budget -= line.len();
                }
            }
            if omitted > 0 {
                message.tools.retain(|line| !line.is_empty());
                message.tools.insert(0, format!(
                    "{omitted} tool rows omitted. read_chat with include_tools=true for all."
                ));
            }
        }
        messages.push(message);
    }
    let mut rendered: Vec<RenderedMessage> = Vec::with_capacity(entries.len());
    for (entry, mut message) in entries.iter().zip(messages.into_iter().rev()) {
        if let Some(parent_id) = &entry.continuation_of
            && let Some(parent) = rendered.iter_mut().find(|m| &m.id == parent_id)
        {
            fold_into(parent, message);
            continue;
        }
        message.id = entry.id.clone();
        rendered.push(message);
    }
    rendered
}

fn fold_into(parent: &mut RenderedMessage, child: RenderedMessage) {
    if !child.text.is_empty() {
        if !parent.text.is_empty() {
            parent.text.push_str("\n\n");
        }
        parent.text.push_str(&child.text);
    }
    match (&mut parent.reasoning, child.reasoning) {
        (Some(existing), Some(more)) => {
            existing.push_str("\n\n");
            existing.push_str(&more);
        }
        (slot @ None, Some(more)) => *slot = Some(more),
        _ => {}
    }
    parent.tools.extend(child.tools);
    parent.errors.extend(child.errors);
    if child.pending_input.is_some() {
        parent.pending_input = child.pending_input;
    }
    if child.status.is_some() {
        parent.status = child.status;
    }
}

fn render_one(entry: &SessionMessageEntry, options: RenderOptions, eligible: &mut Vec<usize>) -> RenderedMessage {
    let mut text_parts: Vec<&str> = Vec::new();
    let mut reasoning_parts: Vec<&str> = Vec::new();
    let mut tools = Vec::new();
    let mut pending_input = None;
    let mut errors = Vec::new();
    for part in &entry.parts {
        match part {
            MessagePart::Text { text, .. } => {
                if !text.trim().is_empty() {
                    text_parts.push(text.as_str());
                }
            }
            MessagePart::Image { name, .. } => tools.push(format!("image: {name}")),
            MessagePart::Visual { title, .. } => tools.push(format!("visual: {title}")),
            MessagePart::Reasoning { text, .. } => {
                if options.include_reasoning && !text.trim().is_empty() {
                    reasoning_parts.push(text.as_str());
                }
            }
            MessagePart::Tool {
                call,
                is_error,
                resolved,
                output,
                chats,
                subagent_ref,
                subagent_status,
                exit_code,
                ..
            } => {
                if options.include_tools {
                    if *resolved && !*is_error && chats.is_empty() && subagent_ref.is_none() && subagent_status.is_none()
                        && exit_code.is_none_or(|code| code == 0)
                    {
                        eligible.push(tools.len());
                    }
                    tools.push(tool_line(call, *is_error, *resolved, output.as_deref()));
                }
            }
            MessagePart::Input {
                request_id,
                questions,
                resolved,
                answers,
                ..
            } => {
                if !*resolved {
                    pending_input = Some(json!({
                        "requestId": request_id,
                        "questions": questions,
                    }));
                } else if options.include_tools {
                    match input_outcome(questions, *resolved, answers.as_deref()) {
                        InputOutcome::Answered(lines) => {
                            tools.extend(lines.iter().map(|line| format!("question: {line}")));
                        }
                        InputOutcome::Closed(line) => tools.push(format!("question: {line}")),
                        InputOutcome::Pending | InputOutcome::Unrecorded => {}
                    }
                }
            }
            MessagePart::Error { message, .. } => errors.push(message.clone()),
            MessagePart::Fork { .. } | MessagePart::Switch { .. } => {}
        }
    }
    RenderedMessage {
        id: entry.id.clone(),
        role: entry.role,
        created_at: entry.created_at,
        created_at_iso: iso(entry.created_at),
        device_id: entry.device_id.clone(),
        status: entry.status,
        text: text_parts.join("\n\n"),
        reasoning: (!reasoning_parts.is_empty()).then(|| reasoning_parts.join("\n\n")),
        tools,
        pending_input,
        errors,
    }
}

fn tool_line(call: &ToolCall, is_error: bool, resolved: bool, output: Option<&str>) -> String {
    let mut line = match call {
        ToolCall::Exec { command } => format!("exec: {}", clip(command, 160)),
        ToolCall::ReadFile { path } => format!("read: {path}"),
        ToolCall::WriteFile { path, .. } => format!("write: {path}"),
        ToolCall::EditFile { path, .. } => format!("edit: {path}"),
        ToolCall::ApplyPatch { path } => match path {
            Some(path) => format!("patch: {path}"),
            None => "patch".into(),
        },
        ToolCall::Search { pattern, path } => match path {
            Some(path) => format!("search: {pattern} in {path}"),
            None => format!("search: {pattern}"),
        },
        ToolCall::Glob { pattern } => format!("glob: {pattern}"),
        ToolCall::WebFetch { url, .. } => format!("fetch: {url}"),
        ToolCall::WebSearch { query } => format!("web search: {query}"),
        ToolCall::Todo { items } => {
            let done = items.iter().filter(|i| i.done).count();
            format!("todo: {done}/{} done", items.len())
        }
        ToolCall::Mcp { server, tool, .. } => format!("mcp: {server}/{tool}"),
        ToolCall::Unknown { name, .. } => name.clone(),
    };
    if let Some(output) = output.map(str::trim).filter(|o| !o.is_empty()) {
        let first = output.lines().next().unwrap_or_default();
        line.push_str(" → ");
        line.push_str(&clip(first, 200));
    }
    if is_error {
        line.push_str(" (error)");
    } else if !resolved {
        line.push_str(" (running)");
    }
    line
}

fn clip(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn iso(millis: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(millis)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, role: MessageRole, parts: Vec<MessagePart>) -> SessionMessageEntry {
        SessionMessageEntry {
            duration_ms: None,
            id: id.into(),
            role,
            parts,
            created_at: 1_700_000_000_000,
            device_id: "dev-a".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
        }
    }

    #[test]
    fn context_bounds_successes_and_preserves_user_messages_and_diagnostics() {
        let tool = |id: usize, failed: bool, resolved: bool| {
            serde_json::from_value::<MessagePart>(json!({
                "kind": "tool", "id": id.to_string(), "isError": failed, "resolved": resolved,
                "call": {"kind":"exec", "command":"check"},
                "output": format!("{} {}", id % 32, "detail ".repeat(24))
            })).unwrap()
        };
        let mut parts: Vec<_> = (0..128).map(|id| tool(id, false, true)).collect();
        parts.push(tool(128, true, true));
        parts.push(tool(129, false, false));
        parts.push(MessagePart::Error { id: "err".into(), message: "lost link".into() });
        parts.push(MessagePart::Input {
            parent_tool_use_id: None,
            id: "i".into(), request_id: "req-1".into(), questions: vec![], resolved: false, answers: None,
        });
        let user = MessagePart::Text { id: "u".into(), text: "repeat verbatim ".repeat(100) };
        let entries = [
            entry("u1", MessageRole::User, vec![user.clone(), user]),
            entry("a1", MessageRole::Assistant, parts),
        ];
        let full = render_entries(&entries, RenderOptions::default());
        let compact = render_context(&entries, RenderOptions::default());
        assert_eq!(compact[0], full[0]);
        assert_eq!(compact[1].id, "a1");
        assert_eq!(compact[1].pending_input.as_ref().unwrap()["requestId"], "req-1");
        assert_eq!(compact[1].errors, ["lost link"]);
        assert_eq!(full[1].tools.len(), 130);
        assert!(compact[1].tools.ends_with(&full[1].tools[127..]));
        assert!(compact[1].tools[0].contains("include_tools=true"));
        let before = serde_json::to_vec(&full).unwrap().len();
        let after = serde_json::to_vec(&compact).unwrap().len();
        assert!(after * 4 < before, "{before} -> {after} bytes");
    }

    #[test]
    fn folds_text_tools_and_pending_input() {
        let entries = vec![
            entry(
                "u1",
                MessageRole::User,
                vec![MessagePart::Text {
                    id: "t".into(),
                    text: "hello".into(),
                }],
            ),
            entry(
                "a1",
                MessageRole::Assistant,
                vec![
                    MessagePart::Reasoning {
                        id: "r".into(),
                        text: "thinking".into(),
                    },
                    MessagePart::Tool {
                        id: "x".into(),
                        call: ToolCall::Exec {
                            command: "cargo test".into(),
                        },
                        is_error: false,
                        resolved: true,
                        output: Some("ok\nmore".into()),
                        diff: None,
                        output_ref: None,
                        output_bytes: None,
                        diff_ref: None,
                        diff_stats: None,
                        subagent_ref: None,
                        subagent_status: None,
                        subagent_tail: None,
                        preview_paths: Vec::new(),
                        exit_code: None,
                        output_truncated: false,
                        output_lines: None,
                        review: None,
                        chats: Vec::new(),
                        privacy_suppressed: false,
                        execution_key: None,
                    },
                    MessagePart::Text {
                        id: "t2".into(),
                        text: "done".into(),
                    },
                    MessagePart::Input {
                        parent_tool_use_id: None,
                        id: "i".into(),
                        request_id: "req-1".into(),
                        questions: vec![],
                        resolved: false,
                        answers: None,
                    },
                ],
            ),
        ];
        let rendered = render_entries(&entries, RenderOptions::default());
        assert_eq!(rendered.len(), 2);
        assert_eq!(rendered[0].text, "hello");
        assert_eq!(rendered[1].text, "done");
        assert_eq!(rendered[1].tools, vec!["exec: cargo test → ok"]);
        assert!(rendered[1].reasoning.is_none(), "reasoning is opt-in");
        assert_eq!(
            rendered[1]
                .pending_input
                .as_ref()
                .and_then(|v| v["requestId"].as_str()),
            Some("req-1")
        );
        assert_eq!(rendered[1].created_at_iso, "2023-11-14T22:13:20Z");
    }

    #[test]
    fn answered_questions_join_the_tool_ledger() {
        let question = |id: &str, header: &str| wavex_proto::UserInputQuestion {
            note: None,
            id: id.into(),
            header: header.into(),
            question: format!("{header}?"),
            options: vec!["Deep dive".into()],
            multi_select: false,
            prefill: None,
            multiline: false,
            ..Default::default()
        };
        let input =
            |id: &str, answers: Option<Vec<wavex_proto::UserInputAnswer>>| MessagePart::Input {
                parent_tool_use_id: None,
                id: id.into(),
                request_id: id.into(),
                questions: vec![question("q", "Recherche")],
                resolved: true,
                answers,
            };
        let entries = vec![entry(
            "a1",
            MessageRole::Assistant,
            vec![
                input(
                    "answered",
                    Some(vec![wavex_proto::UserInputAnswer {
                        question_id: "q".into(),
                        labels: vec!["Deep dive".into()],
                    }]),
                ),
                input("closed", Some(vec![])),
                input("legacy", None),
            ],
        )];
        let rendered = render_entries(&entries, RenderOptions::default());
        assert_eq!(
            rendered[0].tools,
            vec![
                "question: Recherche → Deep dive",
                "question: Recherche → Not answered",
            ]
        );
        assert!(rendered[0].pending_input.is_none());
    }

    #[test]
    fn continuations_fold_into_their_parent() {
        let mut tail = entry(
            "a1-cont",
            MessageRole::Assistant,
            vec![MessagePart::Text {
                id: "t".into(),
                text: "second half".into(),
            }],
        );
        tail.continuation_of = Some("a1".into());
        tail.status = Some(MessageStatus::Streaming);
        let entries = vec![
            entry(
                "a1",
                MessageRole::Assistant,
                vec![MessagePart::Text {
                    id: "t".into(),
                    text: "first half".into(),
                }],
            ),
            tail,
        ];
        let rendered = render_entries(&entries, RenderOptions::default());
        assert_eq!(rendered.len(), 1);
        assert_eq!(rendered[0].text, "first half\n\nsecond half");
        assert_eq!(rendered[0].status, Some(MessageStatus::Streaming));
    }
}
