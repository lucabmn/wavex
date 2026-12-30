//! Which models of a list a newer one of the same list has replaced.
//!
//! Told from the ids alone, so a model nobody has curated yet retires its
//! predecessor the day an agent first lists it.

/// What an id says of its model: its line (`claude-opus`, `gpt-astra`) and
/// its version, most significant number first.
struct Named {
    line: String,
    version: Vec<u32>,
}

fn numbers(word: &str) -> Option<Vec<u32>> {
    let word = word.strip_prefix('v').unwrap_or(word);
    word.split('.').map(|part| part.parse().ok()).collect()
}

/// `0309`, `2026`, `20251001`: part of a snapshot's date, not of a version.
fn dated(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit()) && (word.len() > 2 || (word.len() == 2 && word.starts_with('0')))
}

fn named(id: &str) -> Named {
    let id = id.strip_suffix("[1m]").unwrap_or(id).to_ascii_lowercase();
    // A provider's prefix stays with the line: one provider's newest says
    // nothing of what another one offers.
    let (provider, name) = id.rsplit_once('/').map_or(("", id.as_str()), |(p, n)| (p, n));
    let mut words = Vec::new();
    let mut version = Vec::new();
    let mut date = false;
    for word in name.split(['-', '_', ' ']).filter(|w| !w.is_empty()) {
        if dated(word) {
            date |= word.len() > 2;
        } else if let Some(found) = numbers(word) {
            // `2025-10-15`: what follows a year is the rest of the date.
            if !date {
                version.extend(found);
            }
        } else {
            words.push(word);
        }
    }
    Named { line: format!("{provider}/{}", words.join("-")), version }
}

/// For each id, whether the list holds a newer model of its line. A model
/// without a name of its own (`gpt-5.5`) is also older than a later
/// generation that only comes in named ones (`gpt-6-astra`). An id without a
/// version is never older: there is nothing to tell it by.
pub fn older(ids: &[&str]) -> Vec<bool> {
    let all: Vec<Named> = ids.iter().map(|id| named(id)).collect();
    all.iter()
        .map(|m| {
            !m.version.is_empty()
                && all.iter().any(|other| {
                    if other.line == m.line {
                        other.version > m.version
                    } else {
                        !m.line.contains('-')
                            && other.line.strip_prefix(m.line.as_str()).is_some_and(|rest| rest.starts_with('-'))
                            && other.version.first() > m.version.first()
                    }
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::older;

    fn current<'a>(ids: &[&'a str]) -> Vec<&'a str> {
        ids.iter().zip(older(ids)).filter(|(_, old)| !old).map(|(id, _)| *id).collect()
    }

    #[test]
    fn the_newest_of_each_line_stays() {
        assert_eq!(
            current(&[
                "claude-fable-5-2", "claude-fable-5-1", "claude-fable-5", "claude-opus-5-6", "claude-opus-5-5",
                "claude-opus-5", "claude-opus-4-8", "claude-opus-4-7", "claude-opus-4-6", "claude-sonnet-5-6",
                "claude-sonnet-5-5", "claude-sonnet-5", "claude-haiku-5-5", "claude-haiku-4-5",
            ]),
            ["claude-fable-5-2", "claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"]
        );
        assert_eq!(
            current(&[
                "gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-astra",
                "gpt-6-sol", "gpt-6-luna", "gpt-5.6-luna", "gpt-5.5",
            ]),
            ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"]
        );
    }

    #[test]
    fn a_model_nobody_curated_retires_its_predecessor() {
        assert_eq!(current(&["claude-opus-5-6", "claude-opus-6"]), ["claude-opus-6"]);
        assert_eq!(current(&["claude-opus-5-9", "claude-opus-5-10"]), ["claude-opus-5-10"]);
        assert_eq!(current(&["claude-3-5-sonnet-20241022", "claude-sonnet-5"]), ["claude-sonnet-5"]);
    }

    #[test]
    fn dates_and_long_contexts_are_no_versions() {
        let same = ["claude-haiku-4-5", "claude-haiku-4-5-20251001", "claude-opus-5-5[1m]", "claude-opus-5-5"];
        assert_eq!(current(&same), same);
        let dated = ["gpt-5-2025-08-07", "gpt-5-2025-10-15", "gpt-5"];
        assert_eq!(current(&dated), dated);
        assert_eq!(current(&["grok-4.20-0309-reasoning", "grok-4.20-reasoning"]).len(), 2);
    }

    #[test]
    fn what_cannot_be_compared_stays() {
        let apart = [
            "openai/gpt-5.5", "openrouter/gpt-6", "gemini-helium", "gemini-flash-latest", "big-pickle", "auto",
            "hermes-4-405b", "hermes-4-70b", "deepseek-v4.1-flash", "deepseek-v4-pro", "",
        ];
        assert_eq!(current(&apart), apart);
        assert_eq!(current(&["deepseek-v4-flash", "deepseek-v4.1-flash"]), ["deepseek-v4.1-flash"]);
        // A later minor of a named line doesn't retire the plain model of the same generation.
        assert_eq!(current(&["gpt-5.5", "gpt-5.6-terra"]).len(), 2);
    }
}
