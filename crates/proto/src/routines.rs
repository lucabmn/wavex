//! Routines: what an agent does on a schedule, without anyone asking.
//!
//! A routine belongs to one agent and is kept on the device that agent's runs
//! happen on, which is the device that fires it: its prompt goes to the
//! agent's main chat, or to a task of its own. A device that is off when a
//! routine comes due fires it once when it is next on, however many times it
//! was missed.

use chrono::{DateTime, Datelike, Duration, LocalResult, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::agents::valid_agent_id;

/// Devices that keep and fire routines advertise it.
pub const ROUTINES_CAPABILITY: &str = "routines-v1";

pub const MAX_ROUTINE_TITLE_CHARS: usize = 80;
pub const MAX_ROUTINE_PROMPT_CHARS: usize = 8_000;
/// The most routines one device keeps.
pub const MAX_ROUTINES: usize = 200;
/// The most routines one agent has.
pub const MAX_ROUTINES_PER_AGENT: usize = 20;
/// The shortest interval: a routine is a model run, and one a minute is a
/// bill nobody meant.
pub const MIN_ROUTINE_EVERY_MINUTES: u32 = 5;
pub const MAX_ROUTINE_EVERY_MINUTES: u32 = 7 * 24 * 60;

/// When a routine fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Schedule {
    /// Every so many minutes, counted from when it last fired.
    #[serde(rename_all = "camelCase")]
    Every { minutes: u32 },
    /// At a time of day by the clock of the device that fires it, on the
    /// weekdays named (1 is Monday, 7 Sunday); none named is every day.
    #[serde(rename_all = "camelCase")]
    Daily {
        hour: u8,
        minute: u8,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        weekdays: Vec<u8>,
    },
    /// Once, at this moment.
    #[serde(rename_all = "camelCase")]
    At { at: DateTime<Utc> },
}

impl Schedule {
    /// The first moment after `after` this fires, by `after`'s own clock;
    /// `None` when it never fires again.
    pub fn next_after<Tz: TimeZone>(&self, after: &DateTime<Tz>) -> Option<DateTime<Utc>> {
        match self {
            Schedule::Every { minutes } => Some(after.with_timezone(&Utc) + Duration::minutes(i64::from(*minutes))),
            Schedule::At { at } => (*at > after.with_timezone(&Utc)).then_some(*at),
            Schedule::Daily { hour, minute, weekdays } => {
                let zone = after.timezone();
                // The only eligible weekday may be a week away and its
                // time lost to a clock change. Include the following week.
                (0..=14).find_map(|ahead| {
                    let day = after.date_naive() + Duration::days(ahead);
                    if !weekdays.is_empty() && !weekdays.contains(&(day.weekday().number_from_monday() as u8)) {
                        return None;
                    }
                    let at = day.and_hms_opt(u32::from(*hour), u32::from(*minute), 0)?;
                    // A time the clock skips that day doesn't come; one it
                    // repeats counts the first time round.
                    let at = match zone.from_local_datetime(&at) {
                        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => at,
                        LocalResult::None => return None,
                    };
                    (at > *after).then(|| at.with_timezone(&Utc))
                })
            }
        }
    }
}

/// Where a routine's prompt goes when it fires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoutineTarget {
    /// The agent's main chat, which remembers the runs before.
    #[default]
    Main,
    /// A task of its own each time, on the agent's board.
    Task,
}

pub const GITHUB_EVENTS: &[&str] = &[
    "prOpened", "prReady", "reviewRequested", "prMerged", "issueOpened",
    "issueLabeled", "comment", "checksFailed", "releasePublished",
];

fn collaborators() -> String {
    "collaborators".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubTrigger {
    pub kind: String,
    pub repo: String,
    pub events: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default = "collaborators")]
    pub from: String,
}

impl GithubTrigger {
    pub fn valid(&self) -> bool {
        self.kind == "github" && matches!(self.from.as_str(), "collaborators" | "anyone")
            && (1..=GITHUB_EVENTS.len()).contains(&self.events.len())
            && self.events.iter().all(|e| GITHUB_EVENTS.contains(&e.as_str()))
            && self.repo.len() <= 150 && self.repo.matches('/').count() == 1
            && self.repo.split('/').all(|s| !matches!(s, "" | "." | "..")
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
            && self.labels.len() <= 50 && self.labels.iter().all(|l| !l.is_empty() && l.len() <= 200)
            && self.branch.as_ref().is_none_or(|b| !b.is_empty() && b.len() <= 255)
    }
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub agent_id: String,
    pub title: String,
    pub prompt: String,
    pub schedule: Schedule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<GithubTrigger>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs_per_day: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap: Option<String>,
    #[serde(default)]
    pub target: RoutineTarget,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<DateTime<Utc>>,
    /// Why it couldn't fire the last time it came due, until it next does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Why a routine can't be saved as given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineError {
    Id,
    Agent,
    Title,
    Prompt,
    Schedule,
    /// The one moment it was to fire at has passed.
    Past,
}

impl RoutineError {
    pub fn message(self) -> &'static str {
        match self {
            RoutineError::Id => "A routine's id is 1 to 64 letters, digits, '-' or '_'",
            RoutineError::Agent => "A routine belongs to an agent",
            RoutineError::Title => "A routine needs a title of at most 80 characters on one line",
            RoutineError::Prompt => "A routine needs a prompt of at most 8,000 characters",
            RoutineError::Schedule => {
                "A routine runs every 5 minutes to 7 days, daily at a time of day on weekdays 1 (Monday) to 7, or once"
            }
            RoutineError::Past => "That moment has passed: pick a later one",
        }
    }
}

impl std::fmt::Display for RoutineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for RoutineError {}

impl Routine {
    /// The routine as it is kept: trimmed, its weekdays in order, and its
    /// next time worked out from `now` unless it is off.
    pub fn normalized<Tz: TimeZone>(mut self, now: &DateTime<Tz>) -> Result<Self, RoutineError> {
        if !valid_agent_id(&self.id) {
            return Err(RoutineError::Id);
        }
        if !valid_agent_id(&self.agent_id) {
            return Err(RoutineError::Agent);
        }
        self.title = self.title.trim().to_owned();
        if self.title.is_empty()
            || self.title.chars().count() > MAX_ROUTINE_TITLE_CHARS
            || self.title.chars().any(char::is_control)
        {
            return Err(RoutineError::Title);
        }
        self.prompt = self.prompt.trim().to_owned();
        if self.prompt.is_empty() || self.prompt.chars().count() > MAX_ROUTINE_PROMPT_CHARS {
            return Err(RoutineError::Prompt);
        }
        if self.trigger.as_ref().is_some_and(|t| !t.valid() || !matches!(self.schedule, Schedule::Every { .. }))
            || self.max_runs_per_day.is_some_and(|n| !(1..=200).contains(&n))
            || self.overlap.as_deref().is_some_and(|s| !matches!(s, "queue" | "skip"))
        {
            return Err(RoutineError::Schedule);
        }
        match &mut self.schedule {
            Schedule::Every { minutes } => {
                if !(MIN_ROUTINE_EVERY_MINUTES..=MAX_ROUTINE_EVERY_MINUTES).contains(minutes) {
                    return Err(RoutineError::Schedule);
                }
            }
            Schedule::Daily { hour, minute, weekdays } => {
                if *hour > 23 || *minute > 59 || weekdays.iter().any(|day| !(1..=7).contains(day)) {
                    return Err(RoutineError::Schedule);
                }
                weekdays.sort_unstable();
                weekdays.dedup();
                if weekdays.len() == 7 {
                    weekdays.clear();
                }
            }
            Schedule::At { .. } => {}
        }
        self.next_run_at = if self.enabled { self.schedule.next_after(now) } else { None };
        if self.enabled && self.next_run_at.is_none() {
            return Err(RoutineError::Past);
        }
        Ok(self)
    }

    /// Whether it has come due at `now`.
    pub fn due(&self, now: DateTime<Utc>) -> bool {
        self.enabled && self.next_run_at.is_some_and(|at| at <= now)
    }

    /// Marks it as having come due at `now`: it moves on to its next time,
    /// counted from now however long ago it was due, and one that fires
    /// once is switched off.
    pub fn fired<Tz: TimeZone>(&mut self, now: &DateTime<Tz>, outcome: Result<(), String>) {
        self.next_run_at = self.schedule.next_after(now);
        if self.next_run_at.is_none() {
            self.enabled = false;
        }
        match outcome {
            Ok(()) => {
                self.last_run_at = Some(now.with_timezone(&Utc));
                self.last_error = None;
            }
            Err(why) => self.last_error = Some(why),
        }
    }
}

/// What a routine's chat is sent when it fires: the prompt, under a line
/// that says a routine sent it and not the person.
pub fn routine_message(routine: &Routine) -> String {
    format!("Routine \u{201c}{}\u{201d}\n\n{}", routine.title, routine.prompt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn at(text: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn utc(text: &str) -> DateTime<Utc> {
        at(text).with_timezone(&Utc)
    }

    fn routine(schedule: Schedule) -> Routine {
        Routine {
            id: "r1".into(),
            agent_id: "ada".into(),
            title: " Morning brief ".into(),
            prompt: "Summarise what came in overnight.".into(),
            schedule,
            trigger: None,
            max_runs_per_day: None,
            overlap: None,
            target: RoutineTarget::Main,
            enabled: true,
            next_run_at: None,
            last_run_at: None,
            last_error: None,
            created_at: utc("2026-03-02T08:00:00Z"),
        }
    }

    #[test]
    fn a_weekly_routine_stays_on_when_the_clock_skips_its_next_sunday() {
        use chrono::{NaiveDate, NaiveDateTime, Timelike};

        // Model the spring gap without depending on the machine's time zone.
        #[derive(Clone)]
        struct Spring;
        impl TimeZone for Spring {
            type Offset = FixedOffset;

            fn from_offset(_: &Self::Offset) -> Self {
                Self
            }

            fn offset_from_local_date(&self, date: &NaiveDate) -> LocalResult<Self::Offset> {
                self.offset_from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
            }

            fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<Self::Offset> {
                if local.date() == NaiveDate::from_ymd_opt(2026, 3, 29).unwrap() && local.hour() == 2 {
                    return LocalResult::None;
                }
                LocalResult::Single(self.offset_from_utc_datetime(&(*local - Duration::hours(1))))
            }

            fn offset_from_utc_date(&self, date: &NaiveDate) -> Self::Offset {
                self.offset_from_utc_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
            }

            fn offset_from_utc_datetime(&self, utc_time: &NaiveDateTime) -> Self::Offset {
                let hours = if *utc_time < utc("2026-03-29T01:00:00Z").naive_utc() { 1 } else { 2 };
                FixedOffset::east_opt(hours * 3600).unwrap()
            }
        }

        let mut weekly = routine(Schedule::Daily { hour: 2, minute: 30, weekdays: vec![7] });
        let sunday = Spring.with_ymd_and_hms(2026, 3, 22, 2, 30, 0).unwrap();
        weekly.fired(&sunday, Ok(()));
        assert_eq!(weekly.next_run_at, Some(utc("2026-04-05T00:30:00Z")));
        assert!(weekly.enabled);
    }

    #[test]
    fn a_daily_routine_fires_at_its_time_by_the_devices_own_clock_on_the_days_named() {
        // Monday 2026-03-02, 08:00 in Berlin (UTC+1).
        let monday = at("2026-03-02T08:00:00+01:00");
        let daily = |hour, minute, weekdays: &[u8]| Schedule::Daily { hour, minute, weekdays: weekdays.to_vec() };
        assert_eq!(daily(9, 30, &[]).next_after(&monday), Some(utc("2026-03-02T08:30:00Z")));
        // Its time today has passed: tomorrow.
        assert_eq!(daily(7, 0, &[]).next_after(&monday), Some(utc("2026-03-03T06:00:00Z")));
        // At the very minute it fired, the next is a day on.
        assert_eq!(daily(8, 0, &[]).next_after(&monday), Some(utc("2026-03-03T07:00:00Z")));
        // Fridays only, and Mondays only once today's has passed.
        assert_eq!(daily(9, 0, &[5]).next_after(&monday), Some(utc("2026-03-06T08:00:00Z")));
        assert_eq!(daily(7, 0, &[1]).next_after(&monday), Some(utc("2026-03-09T06:00:00Z")));
        assert_eq!(daily(7, 0, &[6, 7]).next_after(&monday), Some(utc("2026-03-07T06:00:00Z")));
    }

    #[test]
    fn an_interval_counts_from_the_last_run_and_a_single_moment_comes_once() {
        let now = at("2026-03-02T08:00:00+01:00");
        assert_eq!(Schedule::Every { minutes: 90 }.next_after(&now), Some(utc("2026-03-02T08:30:00Z")));
        let once = Schedule::At { at: utc("2026-03-02T12:00:00Z") };
        assert_eq!(once.next_after(&now), Some(utc("2026-03-02T12:00:00Z")));
        assert_eq!(once.next_after(&at("2026-03-02T13:00:00+01:00")), None);
    }

    #[test]
    fn a_routine_is_kept_trimmed_with_its_next_time_and_refused_when_it_cant_run() {
        let now = at("2026-03-02T08:00:00+01:00");
        let kept = routine(Schedule::Daily { hour: 9, minute: 0, weekdays: vec![5, 1, 5] }).normalized(&now).unwrap();
        assert_eq!(kept.title, "Morning brief");
        assert_eq!(kept.schedule, Schedule::Daily { hour: 9, minute: 0, weekdays: vec![1, 5] });
        assert_eq!(kept.next_run_at, Some(utc("2026-03-02T08:00:00Z")));
        // Every day named is every day.
        let all = routine(Schedule::Daily { hour: 9, minute: 0, weekdays: vec![1, 2, 3, 4, 5, 6, 7] }).normalized(&now).unwrap();
        assert_eq!(all.schedule, Schedule::Daily { hour: 9, minute: 0, weekdays: vec![] });

        let refused = |change: fn(&mut Routine)| {
            let mut r = routine(Schedule::Every { minutes: 30 });
            change(&mut r);
            r.normalized(&at("2026-03-02T08:00:00+01:00")).unwrap_err()
        };
        assert_eq!(refused(|r| r.title = "  ".into()), RoutineError::Title);
        assert_eq!(refused(|r| r.prompt = String::new()), RoutineError::Prompt);
        assert_eq!(refused(|r| r.agent_id = "../x".into()), RoutineError::Agent);
        assert_eq!(refused(|r| r.schedule = Schedule::Every { minutes: 1 }), RoutineError::Schedule);
        assert_eq!(refused(|r| r.schedule = Schedule::Daily { hour: 24, minute: 0, weekdays: vec![] }), RoutineError::Schedule);
        assert_eq!(refused(|r| r.schedule = Schedule::Daily { hour: 9, minute: 0, weekdays: vec![0] }), RoutineError::Schedule);
        assert_eq!(refused(|r| r.schedule = Schedule::At { at: "2026-03-01T00:00:00Z".parse().unwrap() }), RoutineError::Past);

        // One that is off keeps no next time, and a moment gone by is no
        // trouble while it stays off.
        let mut off = routine(Schedule::At { at: utc("2026-03-01T00:00:00Z") });
        off.enabled = false;
        assert_eq!(off.normalized(&now).unwrap().next_run_at, None);
    }

    #[test]
    fn a_routine_missed_many_times_fires_once_and_moves_on_from_now() {
        let mut daily = routine(Schedule::Daily { hour: 9, minute: 0, weekdays: vec![] }).normalized(&at("2026-03-02T08:00:00+01:00")).unwrap();
        assert!(!daily.due(utc("2026-03-02T07:59:00Z")));
        // The device was off for three days.
        let back = at("2026-03-05T14:00:00+01:00");
        assert!(daily.due(back.with_timezone(&Utc)));
        daily.fired(&back, Ok(()));
        assert_eq!(daily.next_run_at, Some(utc("2026-03-06T08:00:00Z")));
        assert_eq!(daily.last_run_at, Some(utc("2026-03-05T13:00:00Z")));
        assert!(!daily.due(back.with_timezone(&Utc)));

        // One that couldn't fire says why, and still moves on.
        daily.fired(&at("2026-03-06T09:00:00+01:00"), Err("Its agent is archived".into()));
        assert_eq!(daily.last_error.as_deref(), Some("Its agent is archived"));
        assert_eq!(daily.last_run_at, Some(utc("2026-03-05T13:00:00Z")));
        assert_eq!(daily.next_run_at, Some(utc("2026-03-07T08:00:00Z")));

        // One that fires once is done when it has.
        let mut once = routine(Schedule::At { at: utc("2026-03-02T12:00:00Z") }).normalized(&at("2026-03-02T08:00:00+01:00")).unwrap();
        once.fired(&at("2026-03-02T13:00:00+01:00"), Ok(()));
        assert!(!once.enabled && once.next_run_at.is_none());
    }

    #[test]
    fn a_routine_reads_as_the_apps_write_it() {
        let json = serde_json::json!({
            "id": "r1", "agentId": "ada", "title": "Brief", "prompt": "Go.",
            "schedule": { "kind": "daily", "hour": 9, "minute": 0, "weekdays": [1, 5] },
            "createdAt": "2026-03-02T08:00:00Z"
        });
        let routine: Routine = serde_json::from_value(json).unwrap();
        assert!(routine.enabled && routine.target == RoutineTarget::Main);
        let wire = serde_json::to_value(&routine).unwrap();
        assert_eq!(wire["schedule"], serde_json::json!({ "kind": "daily", "hour": 9, "minute": 0, "weekdays": [1, 5] }));
        assert_eq!(wire["target"], "main");
        let every: Schedule = serde_json::from_value(serde_json::json!({ "kind": "every", "minutes": 30 })).unwrap();
        assert_eq!(every, Schedule::Every { minutes: 30 });
        assert_eq!(routine_message(&routine), "Routine \u{201c}Brief\u{201d}\n\nGo.");
    }
}
