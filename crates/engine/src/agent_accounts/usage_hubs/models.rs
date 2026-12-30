use crate::hosted_models::{self, HostedHarness, Source};
use wavex_proto::{HarnessId, Model, ModelProvider};

fn bare(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

pub(super) fn family(id: &str) -> HarnessId {
    let name = bare(id).to_ascii_lowercase();
    if name.starts_with("gpt") || name.starts_with("codex") {
        HarnessId::Codex
    } else {
        HarnessId::ClaudeCode
    }
}

fn label(id: &str) -> String {
    let mut name = String::new();
    let mut number = false;
    for word in id.trim_start_matches("claude-").split(['-', '_']).filter(|s| !s.is_empty()) {
        let digit = word.bytes().all(|b| b.is_ascii_digit());
        if !name.is_empty() {
            name.push(if number && digit { '.' } else { ' ' });
        }
        number = digit;
        if word == "gpt" {
            name.push_str("GPT");
        } else {
            let mut chars = word.chars();
            name.extend(chars.next().unwrap().to_uppercase());
            name.push_str(chars.as_str());
        }
    }
    if name.is_empty() { id.into() } else { name }
}

fn provider(id: &str, name: &str) -> ModelProvider {
    let (id, name) = match name.split('-').next().unwrap_or(name) {
        "gemini" | "gemma" => ("google", "Google".into()),
        "grok" => ("xai", "xAI".into()),
        "kimi" => ("moonshot", "Moonshot AI".into()),
        "deepseek" => ("deepseek", "DeepSeek".into()),
        _ => {
            let prefix = id.split(['/', '-']).next().unwrap_or(id);
            (prefix, label(prefix))
        }
    };
    ModelProvider { id: id.into(), name }
}

// Match spellings without changing what is sent to the provider.
fn base(id: &str) -> &str {
    let name = bare(id);
    let name = name.strip_suffix("[1m]").unwrap_or(name);
    wavex_harness::claude::catalog::snapshot_base(name).unwrap_or(name)
}

fn canonical<'a>(id: &'a str, hosted: Option<&'a HostedHarness>) -> &'a str {
    let id = base(id);
    hosted.and_then(|list| list.models.iter().find(|m| {
        m.aliases.iter().any(|a| base(a).eq_ignore_ascii_case(id))
    })).map_or(id, |m| base(&m.id))
}

pub(super) fn resolve<'a>(rows: &'a [Model], id: &str, hosted: Option<&HostedHarness>) -> Option<&'a Model> {
    let plain = id.strip_suffix("[1m]").unwrap_or(id);
    let wanted = canonical(id, hosted);
    rows.iter().filter(|row| canonical(&row.id, hosted).eq_ignore_ascii_case(wanted))
        .min_by_key(|row| (
            row.id != id,
            row.id != plain,
            bare(&row.id) != bare(plain),
            row.id.contains('/'),
            row.id != wanted,
        ))
}

type Version = (u16, u16);

fn version(id: &str) -> Option<(&str, Version)> {
    let mut parts = base(id).split(['-', '.']);
    let vendor = parts.next()?;
    let mut family = if vendor == "gpt" { "gpt" } else { "" };
    let mut numbers = Vec::new();
    for word in parts {
        match (vendor, word) {
            ("claude", "opus" | "sonnet" | "haiku" | "fable")
            | ("gpt", "sol" | "astra" | "luna" | "terra" | "mini") => family = word,
            _ if word.len() <= 3 => numbers.push(word.parse().ok()?),
            _ => return None,
        }
    }
    if family.is_empty() || numbers.len() > 2 {
        return None;
    }
    Some((family, (*numbers.first()?, numbers.get(1).copied().unwrap_or(0))))
}

pub(super) fn catalog(
    harness: HarnessId, hosted: Option<&HostedHarness>, live: Vec<Model>,
) -> Vec<Model> {
    let bundled = match harness {
        HarnessId::ClaudeCode => wavex_harness::claude::catalog::static_models(),
        HarnessId::Codex => wavex_harness::codex_models(),
        _ => return vec![],
    };
    let mut catalog = if let Some(list) = hosted {
        hosted_models::apply(bundled.clone(), list, None, Source::BuiltIn)
    } else {
        bundled.clone()
    };
    for model in bundled {
        if !catalog.iter().any(|m| m.id == model.id) {
            catalog.push(model);
        }
    }
    if live.iter().any(|m| m.default) {
        for row in &mut catalog {
            row.default = false;
        }
    }
    for mut model in live {
        if let Some(row) = catalog.iter_mut().find(|m| {
            canonical(&m.id, hosted) == canonical(&model.id, hosted)
        }) {
            model.default |= row.default;
            *row = model;
        } else {
            catalog.push(model);
        }
    }
    catalog
}

pub(super) fn rows<'a>(
    harness: HarnessId,
    ids: impl Iterator<Item = &'a String>,
    hosted: Option<&HostedHarness>,
    catalog: &[Model],
) -> Vec<Model> {
    let mut ranked = Vec::new();
    for id in ids {
        let name = bare(id).to_ascii_lowercase();
        let key = canonical(&name, hosted);
        let exact = resolve(catalog, id, hosted);
        let mut row = exact.cloned().unwrap_or_else(|| Model {
            id: id.clone(),
            label: label(base(&name)),
            provider: None,
            description: None,
            reasoning_levels: vec![],
            options: vec![],
            default: false,
        });
        row.id.clone_from(id);
        let mut rank = catalog.iter().position(|m| canonical(&m.id, hosted) == key);
        let mut number = (0, 0);
        if let Some((group, v)) = version(key) {
            number = v;
            let siblings = catalog.iter().enumerate().filter_map(|(i, m)| {
                let (family, n) = version(canonical(&m.id, hosted))?;
                (family == group).then_some((i, m, n))
            });
            rank = siblings.clone().next().map(|(i, _, _)| i);
            if exact.is_none() {
                let lower = siblings.clone().filter(|(_, _, n)| *n <= v).max_by_key(|(_, _, n)| *n);
                if let Some((_, nearest, _)) = lower.or_else(|| siblings.min_by_key(|(_, _, n)| *n)) {
                    row.options.clone_from(&nearest.options);
                    row.reasoning_levels.clone_from(&nearest.reasoning_levels);
                }
                if key.starts_with("claude-") {
                    let suffix = if v.1 == 0 { v.0.to_string() } else { format!("{}.{}", v.0, v.1) };
                    row.label = format!("{} {suffix}", label(group));
                }
            }
        }
        let translated = harness == HarnessId::ClaudeCode && !key.starts_with("claude");
        if translated {
            row.provider = Some(provider(id, base(&name)));
        }
        // contextWindow rewrites --model to an ID ending in [1m].
        row.options.retain(|option| match harness {
            HarnessId::ClaudeCode => matches!(option.id.as_str(), "thinking" | "fastMode"),
            _ => option.id == "serviceTier",
        });
        let order = (translated, rank.unwrap_or(usize::MAX), std::cmp::Reverse(number),
            key.to_owned(), name != key, id);
        ranked.push((order, row));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    let preferred = catalog.iter().find(|m| m.default)
        .and_then(|m| version(canonical(&m.id, hosted))).map(|(group, _)| group);
    let default = ranked.iter().position(|(_, row)| row.default)
        .or_else(|| ranked.iter().position(|((_, _, _, key, ..), _)| {
            version(key).is_some_and(|(family, _)| Some(family) == preferred)
        })).unwrap_or(0);
    ranked.into_iter().enumerate().map(|(i, (_, mut row))| {
        row.default = i == default;
        row
    }).collect()
}
