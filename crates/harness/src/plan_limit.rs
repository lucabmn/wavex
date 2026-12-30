use serde_json::Value;

/// Reported on the turn control, never in the provider transcript.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanLimit {
    pub resets_at: Option<i64>,
}

impl PlanLimit {
    pub(crate) fn at(value: &Value) -> Self {
        let resets_at = value.as_i64().or_else(|| value.as_str()?.parse().ok())
            .filter(|t| *t > 0)
            .map(|t| if t < 100_000_000_000 { t * 1000 } else { t })
            .or_else(|| Some(chrono::DateTime::parse_from_rfc3339(value.as_str()?).ok()?.timestamp_millis()));
        Self { resets_at }
    }

    pub(crate) fn error(error: &Value, hub: bool) -> Option<Self> {
        if error["willRetry"] == true {
            return None;
        }
        let info = &error["codexErrorInfo"];
        let code = info.as_str().or_else(|| info.as_object()?.keys().next().map(String::as_str))
            .or_else(|| error["code"].as_str()).or_else(|| error["error"]["code"].as_str())
            .or_else(|| error["type"].as_str()).or_else(|| error["error"]["type"].as_str())
            .or_else(|| error.as_str()).unwrap_or_default();
        let data = &info[code];
        let status = data["httpStatusCode"].as_u64().or_else(|| error["status"].as_u64())
            .or_else(|| error["httpStatusCode"].as_u64());
        if matches!(status, Some(401 | 403 | 529)) || matches!(code, "unauthorized" | "overloaded") {
            return None;
        }
        let reset = [data, error, &error["error"]].into_iter().find_map(|v| {
            ["resetsAt", "resets_at", "reset_at", "resetAt"].iter()
                .find_map(|key| Self::at(&v[*key]).resets_at)
        });
        if matches!(code, "usageLimitExceeded" | "usage_limit_reached" | "usage_limit_exceeded")
            || hub && (status == Some(429) || code == "model_cooldown")
        {
            return Some(Self { resets_at: reset });
        }
        let mut hit = Self::text(error.as_str().or_else(|| error["message"].as_str())
            .or_else(|| error["error"]["message"].as_str()).unwrap_or_default(), hub)?;
        hit.resets_at = reset;
        Some(hit)
    }

    pub fn text(text: &str, hub: bool) -> Option<Self> {
        let s = text.to_ascii_lowercase();
        if ["overloaded", "529", "unauthorized", "not signed in", "token expired",
            "retrying", "will retry", "network error", "connection refused"]
            .iter().any(|needle| s.contains(needle))
        {
            return None;
        }
        let plan = ["usage limit reached", "usage_limit_reached", "hit your usage limit",
            "plan limit reached", "weekly limit reached", "session limit reached",
            "out of usage", "usage limit exceeded"].iter().any(|needle| s.contains(needle))
            || s.contains("hit your") && s.contains("limit") && s.contains("reset");
        let proxy = hub && (s.contains("all accounts") && (s.contains("cooling down") || s.contains("cooldown"))
            || s.contains("model_cooldown") || s.contains("rate limit reached")
            || s.starts_with("429 ") || s.contains("http 429") || s.contains("error: 429")
            || s.contains("status 429") || s.contains("429 too many requests"));
        (plan || proxy).then_some(Self::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_terminal_plan_or_proxy_limit_counts() {
        let hit = PlanLimit::error(&json!({"codexErrorInfo":{"usageLimitExceeded":{"resetsAt":2000000000}}}), false);
        assert_eq!(hit.unwrap().resets_at, Some(2_000_000_000_000));
        for text in ["HTTP 429", "all accounts cooling down", "API Error: 429"] {
            assert!(PlanLimit::text(text, true).is_some());
            assert!(PlanLimit::text(text, false).is_none());
        }
        for text in ["retrying HTTP 429", "529 overloaded", "token expired", "network error", "Too many requests"] {
            assert!(PlanLimit::text(text, true).is_none());
        }
        assert!(PlanLimit::error(&json!({"willRetry":true,"status":429}), true).is_none());
        let proxy = json!({"error":{"code":"model_cooldown","reset_at":"2033-05-18T03:33:20Z"}});
        assert_eq!(PlanLimit::error(&proxy, true).unwrap().resets_at, Some(2_000_000_000_000));
        for status in [401, 403, 529] {
            assert_eq!(PlanLimit::error(&json!({"status":status,"message":"usage limit reached"}), true), None);
        }
    }
}
