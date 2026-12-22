//! Display calendar is always the viewer's. The engine serves completed
//! intervals in epoch milliseconds, including overlaps with the separate map.
use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use serde_json::{Value as Json, json};
use zgx_script::{ScriptHost, Value};

use crate::{auth::text, chat::known_harness_name, engine, plugins::{json_value, off_thread}};

pub fn install(host: &ScriptHost) {
    host.async_action("usage.report", |args| {
        let arg = |key| args.field(key).map(text).filter(|v| !v.is_empty());
        let range = arg("range").unwrap_or_else(|| "week".into());
        let day = arg("day");
        let device = arg("device");
        async move {
            let period = Period::new(&range, day.as_deref(), Utc::now().timestamp_millis(), &Local)
                .ok_or("invalid")?;
            let mut params = json!({
                "progressive":true, "from":period.previous, "to":period.end,
                "mapFrom":period.map_start, "mapTo":period.map_end, "compact":true,
            });
            if let Some(id) = device { params["targetDeviceId"] = json!(id); }
            match engine::get().call("UsageReport", params).await {
                Ok(data) if data["rows"].is_array() => {
                    let result = off_thread(move || report(period, &data, |ms| {
                        DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&Local).naive_local()
                    })).await.ok_or("unavailable")?;
                    Ok(json_value(&result))
                }
                Ok(_) => Ok(unavailable("unsupported")),
                Err(error) => {
                    let error = error.to_ascii_lowercase();
                    let offline = engine::outcome(&error) == "offline" || ["offline", "timeout", "timed out", "disconnected", "not connected"]
                        .iter().any(|s| error.contains(s));
                    Ok(unavailable(if offline { "device_offline" } else { "unsupported" }))
                }
            }
        }
    });
}

fn unavailable(reason: &str) -> Value {
    Value::record([("available", Value::Bool(false)), ("reason", Value::from(reason))])
}

fn seconds(ms: i64) -> f64 { ms as f64 / 1000. }

struct Period {
    range: String,
    today: NaiveDate,
    day: NaiveDate,
    start: i64,
    end: i64,
    previous: i64,
    map_start: i64,
    map_end: i64,
    buckets: Vec<(i64, String)>,
}

// Both folds of a repeated hour share one label. A skipped clock hour
// has an empty bucket whose boundary is the next valid instant.
fn boundary(zone: &impl TimeZone, day: NaiveDate, hour: u32) -> Option<i64> {
    let wall = day.and_hms_opt(hour, 0, 0)?;
    (0..=1440).find_map(|minutes| {
        let t = wall.checked_add_signed(Duration::minutes(minutes))?;
        zone.from_local_datetime(&t).earliest().map(|t| t.timestamp_millis())
    })
}

impl Period {
    fn new(range: &str, day: Option<&str>, end: i64, zone: &impl TimeZone) -> Option<Self> {
        let today = zone.timestamp_millis_opt(end).single()?.date_naive();
        let day = match day {
            Some(s) if s.len() == 10 => NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?,
            None => today,
            _ => return None,
        };
        let days = match range { "day" => 1, "week" => 7, "month" => 30, _ => return None };
        let first = today - Duration::days(days - 1);
        let start = boundary(zone, first, 0)?;
        let mut buckets = Vec::new();
        if days == 1 {
            for hour in 0..24 {
                buckets.push((boundary(zone, today, hour)?, format!("{hour:02}")));
            }
        } else {
            for i in 0..days {
                let d = first + Duration::days(i);
                buckets.push((boundary(zone, d, 0)?, d.format("%a %-d").to_string()));
            }
        }
        Some(Self {
            range: range.into(), today, day, start, end, previous: start - (end - start),
            map_start: boundary(zone, day, 0)?, map_end: boundary(zone, day.succ_opt()?, 0)?,
            buckets,
        })
    }
}

#[derive(Default, Clone, Copy)]
struct Stats {
    turns: u64,
    input: u64,
    output: u64,
    active: i64,
    untracked: u64,
}

impl Stats {
    fn add(&mut self, s: Stats) {
        self.turns += s.turns;
        self.input = self.input.saturating_add(s.input);
        self.output = self.output.saturating_add(s.output);
        self.active += s.active;
        self.untracked += s.untracked;
    }

    fn tokens(self) -> u64 { self.input.saturating_add(self.output) }

    fn basic(self) -> Json {
        json!({"turns": self.turns, "tokens": self.tokens(), "active_ms": self.active})
    }
}

struct Lane<'a> {
    row: &'a Turn<'a>,
    cells: [i64; 48],
    turns: u64,
    active: i64,
}

// Split elapsed time in UTC, re-evaluating the local clock at every
// half-hour boundary. No elapsed time is created or lost on DST days.
fn slices(start: i64, end: i64, local: &impl Fn(i64) -> NaiveDateTime,
          mut visit: impl FnMut(NaiveDateTime, i64, i64)) {
    let mut at = start;
    while at < end {
        let t = local(at);
        let since_hour = i64::from(t.minute() * 60 + t.second()) * 1000
            + i64::from(t.nanosecond() / 1_000_000);
        let next = end.min(at + 1_800_000 - since_hour % 1_800_000);
        visit(t, at - since_hour, next - at);
        at = next;
    }
}

fn ranked(items: impl Iterator<Item = Json>) -> Vec<Json> {
    let mut items: Vec<_> = items.collect();
    items.sort_by_key(|v| std::cmp::Reverse((v["tokens"].as_u64(), v["active_ms"].as_i64())));
    items
}

// A turn as the engine sent it: an object a row, or (asked `compact`) an
// array a row over the reply's `columns`, each word its place in `words`.
// An engine that doesn't know `compact` (another device's, older) answers
// in objects.
struct Turn<'a> {
    chat: &'a str,
    agent: Option<&'a str>,
    harness: &'a str,
    model: Option<&'a str>,
    account: Option<&'a str>,
    label: Option<&'a str>,
    title: Option<&'a str>,
    agent_name: Option<&'a str>,
    start: Option<i64>,
    end: Option<i64>,
    input: Option<u64>,
    output: Option<u64>,
}

fn turns(data: &Json) -> Vec<Turn<'_>> {
    let rows = data["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let Some(words) = data["words"].as_array() else {
        return rows.iter().map(|row| Turn {
            chat: row["chat"].as_str().unwrap_or_default(), agent: row["agent"].as_str(),
            harness: row["harness"].as_str().unwrap_or_default(), model: row["model"].as_str(),
            account: row["account"].as_str(), label: row["label"].as_str(), title: row["title"].as_str(),
            agent_name: row["agent_name"].as_str(), start: row["start"].as_i64(), end: row["end"].as_i64(),
            input: row["input"].as_u64(), output: row["output"].as_u64(),
        }).collect();
    };
    let columns = data["columns"].as_array().map(Vec::as_slice).unwrap_or_default();
    let at = |name: &str| columns.iter().position(|c| c.as_str() == Some(name));
    let [chat, agent, harness, model, account, label, title, agent_name, start, end, input, output] =
        ["chat", "agent", "harness", "model", "account", "label", "title", "agent_name", "start", "end", "input", "output"]
            .map(at);
    let word = |row: &Json, i: Option<usize>| -> Option<&str> {
        words.get(row[i?].as_u64()? as usize)?.as_str()
    };
    rows.iter().map(|row| Turn {
        chat: word(row, chat).unwrap_or_default(), agent: word(row, agent),
        harness: word(row, harness).unwrap_or_default(), model: word(row, model),
        account: word(row, account), label: word(row, label), title: word(row, title),
        agent_name: word(row, agent_name), start: start.and_then(|i| row[i].as_i64()),
        end: end.and_then(|i| row[i].as_i64()), input: input.and_then(|i| row[i].as_u64()),
        output: output.and_then(|i| row[i].as_u64()),
    }).collect()
}

fn report(p: Period, data: &Json, local: impl Fn(i64) -> NaiveDateTime) -> Json {
    let hourly = p.range == "day";
    let mut buckets = vec![BTreeMap::<&str, Stats>::new(); p.buckets.len()];
    let mut hours = BTreeMap::<i64, Stats>::new();
    let mut rhythm = [[0i64; 24]; 7];
    let mut lanes = BTreeMap::<String, Lane>::new();
    let mut providers = BTreeMap::<&str, (Stats, Stats)>::new();
    let mut models = BTreeMap::<(&str, &str), (Stats, Stats)>::new();
    let mut accounts = BTreeMap::<(&str, Option<&str>), (Stats, Option<&str>)>::new();
    let mut chats = BTreeMap::<&str, (Stats, &Turn, i64)>::new();
    let mut total = Stats::default();
    let mut prev = Stats::default();
    let mut longest = Json::Null;
    let rows = turns(data);
    let bucket = |t: NaiveDateTime| {
        if hourly {
            t.hour() as usize
        } else {
            (p.buckets.len() as i64 - 1 + (t.date() - p.today).num_days()) as usize
        }
    };
    for row in &rows {
        let (Some(start), Some(end)) = (row.start, row.end) else { continue };
        let end = end.min(p.end);
        if end < start || start >= p.end { continue; }
        let h = row.harness;
        let model = row.model.unwrap_or_default();
        let chat = row.chat;
        let agent = row.agent;
        let in_map = (p.map_start..p.map_end).contains(&start);
        if in_map || (end > p.map_start && start < p.map_end) {
            let key = agent.map_or_else(|| format!("harness:{h}"), |id| format!("agent:{id}"));
            let lane = lanes.entry(key).or_insert(Lane { row, cells: [0; 48], turns: 0, active: 0 });
            lane.turns += u64::from(in_map);
            lane.row = row;
            slices(start.max(p.map_start), end.min(p.map_end), &local, |t, _, ms| {
                lane.cells[(t.hour()*2 + t.minute()/30) as usize] += ms;
                lane.active += ms;
            });
        }

        // Attribute a turn and its indivisible counters to its start.
        // Activity is clipped independently into every period it touches.
        let counts = Stats {
            turns: 1, input: row.input.unwrap_or(0),
            output: row.output.unwrap_or(0), active: 0,
            untracked: u64::from(row.input.is_none() && row.output.is_none()),
        };
        if start < p.start && end >= p.previous {
            let mut s = if start >= p.previous { counts } else { Stats::default() };
            s.active = end.min(p.start) - start.max(p.previous);
            prev.add(s);
            providers.entry(h).or_default().1.add(s);
            models.entry((h, model)).or_default().1.add(s);
        }
        if start < p.start && end <= p.start { continue; }
        let mut s = Stats::default();
        if start >= p.start {
            s = counts;
            let t = local(start);
            buckets[bucket(t)].entry(h).or_default().add(counts);
            let hour = start - i64::from(t.minute()*60 + t.second()) * 1000 - i64::from(t.nanosecond()/1_000_000);
            hours.entry(hour).or_default().add(counts);
            if longest["ms"].as_i64().is_none_or(|old| end - start > old) {
                longest = json!({"chat":chat,"title":row.title,"harness":h,"model":model,
                    "start":seconds(start),"ms":end-start});
            }
        }
        s.active = end - start.max(p.start);
        slices(start.max(p.start), end, &local, |t, hour, ms| {
            rhythm[t.weekday().num_days_from_monday() as usize][t.hour() as usize] += ms;
            buckets[bucket(t)].entry(h).or_default().active += ms;
            hours.entry(hour).or_default().active += ms;
        });
        total.add(s);
        providers.entry(h).or_default().0.add(s);
        models.entry((h, model)).or_default().0.add(s);
        let account = accounts.entry((h, row.account)).or_default();
        account.0.add(s);
        account.1 = row.label.or(account.1);
        let c = chats.entry(chat).or_insert((Stats::default(), row, end));
        c.0.add(s);
        if end >= c.2 { c.1 = row; c.2 = end; }
    }

    let buckets: Vec<_> = p.buckets.iter().zip(buckets).map(|((start,label), by)| {
        let by: Vec<_> = by.into_iter().map(|(h,s)| json!({
            "harness":h,"input":s.input,"output":s.output,"tokens":s.tokens(),
            "turns":s.turns,"active_ms":s.active
        })).collect();
        json!({"start":seconds(*start),"label":label,"by":by})
    }).collect();
    let providers = ranked(providers.into_iter().filter(|(_, (s,_))| s.turns+s.active as u64 > 0)
        .map(|(h,(s,old))| json!({
            "harness":h,"name":known_harness_name(h),"tokens":s.tokens(),"input":s.input,"output":s.output,
            "turns":s.turns,"active_ms":s.active,"prev_tokens":old.tokens(),"prev_turns":old.turns,
            "untracked_turns":s.untracked
        })));
    let models = ranked(models.into_iter().filter(|(_, (s,_))| s.turns+s.active as u64 > 0)
        .map(|((h,m),(s,old))| json!({
            "harness":h,"model":m,"name":m,"tokens":s.tokens(),"turns":s.turns,
            "active_ms":s.active,"prev_tokens":old.tokens()
        })));
    let accounts = ranked(accounts.into_iter().map(|((h,a),(s,label))| json!({
        "harness":h,"account":a,"label":label,"tokens":s.tokens(),"turns":s.turns,"active_ms":s.active
    })));
    let chat_count = chats.len();
    let mut chats = ranked(chats.into_iter().map(|(chat,(s,row,last))| json!({
        "chat":chat,"title":row.title,"harness":row.harness,"model":row.model,"agent":row.agent,
        "tokens":s.tokens(),"turns":s.turns,"active_ms":s.active,"last":seconds(last)
    })));
    chats.truncate(10);
    let lanes = ranked(lanes.into_iter().map(|(key,lane)| {
        let h = lane.row.harness;
        let agent = lane.row.agent;
        let name = agent.map_or_else(|| known_harness_name(h), |a| lane.row.agent_name.unwrap_or(a));
        let peak = lane.cells.iter().max().filter(|&&n| n > 0)
            .and_then(|max| lane.cells.iter().position(|v| v == max)).map(|i| i+1);
        json!({"key":key,"name":name,"kind":if agent.is_some() {"agent"} else {"harness"},
            "harness":h,"agent":agent,"cells":lane.cells.as_slice(),"turns":lane.turns,
            "active_ms":lane.active,"peak":peak})
    }));
    let busiest = hours.into_iter().max_by_key(|(_,s)| (s.turns,s.active))
        .map(|(start,s)| json!({"start":seconds(start),"turns":s.turns,"active_ms":s.active}));
    json!({
        "available":true, "importing":data["importing"].as_bool().unwrap_or(false), "range":p.range, "unit":if hourly {"hour"} else {"day"},
        "from":seconds(p.start),"to":seconds(p.end),"generated":seconds(p.end),
        "tracked_since":data["tracked_since"].as_i64().map(seconds),
        "totals":{"turns":total.turns,"input":total.input,"output":total.output,"tokens":total.tokens(),
            "active_ms":total.active,"chats":chat_count,"prev":prev.basic()},
        "busiest":busiest,"longest":longest,"waiting":null,
        "buckets":buckets,"providers":providers,"models":models,"accounts":accounts,
        "map":{"day":p.day.to_string(),"start":seconds(p.map_start),"now":(p.day==p.today).then(||seconds(p.end)),
            "lanes":lanes},
        "rhythm":rhythm,"chats":chats
    })
}

/// Rows as the engine writes them when asked `compact`, from rows as objects.
#[cfg(test)]
fn compact_of(rows: &[Json]) -> Json {
    const COLUMNS: [&str; 12] = ["chat", "agent", "harness", "model", "account", "label", "title", "agent_name",
        "start", "end", "input", "output"];
    let mut words = vec![Json::Null];
    let mut places = std::collections::HashMap::<String, usize>::new();
    let rows: Vec<Json> = rows.iter().map(|r| Json::Array(COLUMNS.iter().map(|c| match *c {
        "start" | "end" | "input" | "output" => r[*c].clone(),
        _ => json!(r[*c].as_str().map_or(0, |s| *places.entry(s.to_owned()).or_insert_with(|| {
            words.push(json!(s));
            words.len() - 1
        }))),
    }).collect())).collect();
    json!({"columns": COLUMNS, "words": words, "rows": rows})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::value_json;

    fn ms(s: &str) -> i64 { DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis() }

    fn utc(at: i64) -> NaiveDateTime {
        DateTime::from_timestamp_millis(at).unwrap().naive_utc()
    }

    fn row(start: i64, end: i64) -> Json {
        json!({"start":start,"end":end,"harness":"codex","model":"m","chat":"c",
            "title":"Test","input":12,"output":3,"agent":"a","agent_name":"Ada"})
    }

    #[test]
    fn usage_empty_shape_and_selected_map_day() {
        let now = ms("2026-12-14T12:00:00Z");
        for (range, n) in [("day",24), ("week",7), ("month",30)] {
            let period = Period::new(range, Some("2026-12-10"), now, &Utc).unwrap();
            let report = report(period, &json!({"rows":[]}), utc);
            let value = json_value(&report);
            assert_eq!(value.field("available"), Some(&Value::Bool(true)));
            assert_eq!(report["buckets"].as_array().unwrap().len(), n);
            assert_eq!(report["buckets"][0]["by"], json!([]));
            assert_eq!(report["map"]["lanes"], json!([]));
            assert!(report["map"]["now"].is_null());
            assert!(report["tracked_since"].is_null());
            assert!(report["busiest"].is_null());
            assert_eq!(report["totals"]["turns"], 0);
            assert_eq!(report["rhythm"].as_array().unwrap().len(), 7);
            assert_eq!(report["rhythm"][0].as_array().unwrap().len(), 24);
        }
    }

    #[test]
    fn usage_midnight_previous_and_unknown_tokens() {
        let midnight = ms("2026-12-14T00:00:00Z");
        let p = Period::new("day", None, midnight+3_600_000, &Utc).unwrap();
        let mut unknown = row(midnight+1000,midnight+2000);
        unknown["input"] = Json::Null;
        unknown["output"] = Json::Null;
        unknown["agent"] = Json::Null;
        let data = json!({"rows":[row(midnight-5000,midnight+10000),unknown,
            row(midnight+30000,midnight+33000)],"tracked_since":midnight-10000});
        let v = value_json(&json_value(&report(p, &data, utc)));
        assert_eq!(v["totals"]["turns"].as_f64(), Some(2.));
        assert_eq!(v["totals"]["tokens"].as_f64(), Some(15.));
        assert_eq!(v["totals"]["active_ms"].as_f64(), Some(14000.));
        assert_eq!(v["totals"]["prev"]["tokens"].as_f64(), Some(15.));
        assert_eq!(v["totals"]["prev"]["active_ms"].as_f64(), Some(5000.));
        assert_eq!(v["providers"][0]["untracked_turns"].as_f64(), Some(1.));
        assert_eq!(v["providers"][0]["prev_turns"].as_f64(), Some(1.));
        assert_eq!(v["map"]["lanes"][0]["cells"].as_array().unwrap().len(), 48);
        assert_eq!(v["map"]["lanes"][0]["name"], "Ada");
        assert_eq!(v["map"]["lanes"][0]["peak"].as_f64(), Some(1.));
        assert_eq!(v["map"]["lanes"][1]["kind"], "harness");
        assert_eq!(v["rhythm"][0][0].as_f64(), Some(14000.));
        assert_eq!(v["buckets"][0]["by"][0]["active_ms"].as_f64(), Some(14000.));
    }

    #[test]
    fn usage_compact_rows_make_the_same_report() {
        let now = ms("2026-12-14T12:00:00Z");
        let mut rows = vec![row(now - 3_600_000, now - 3_000_000), row(now - 90_000_000, now - 89_000_000),
            row(now - 8 * 86_400_000, now - 8 * 86_400_000 + 5_000)];
        for key in ["agent", "model", "input", "output", "title", "agent_name"] {
            rows[1][key] = Json::Null;
        }
        rows[2]["chat"] = json!("d");
        rows[2]["account"] = json!("acct");
        rows[2]["label"] = json!("Work");
        for range in ["day", "week", "month"] {
            let objects = report(Period::new(range, None, now, &Utc).unwrap(), &json!({"rows": rows}), utc);
            let arrays = report(Period::new(range, None, now, &Utc).unwrap(), &compact_of(&rows), utc);
            assert_eq!(objects, arrays, "{range}");
        }
        let month = report(Period::new("month", None, now, &Utc).unwrap(), &compact_of(&rows), utc);
        assert_eq!(month["totals"]["turns"], 3);
        assert_eq!(month["providers"][0]["untracked_turns"], 1);
        assert_eq!(month["accounts"].as_array().unwrap().iter().filter(|a| a["label"] == "Work").count(), 1);
        assert_eq!(month["map"]["lanes"][0]["name"], "Ada");
    }

    #[test]
    fn usage_dst_gap_and_fold_preserve_elapsed_time() {
        // European clock transitions, independent of the test machine's zone.
        for (instant, before, after, middle) in [
            ("2026-03-29T01:00:00Z", 1, 2, 0),
            ("2026-10-25T01:00:00Z", 2, 1, 7_200_000),
        ] {
            let change = ms(instant);
            let local = |at| utc(at) + Duration::hours(if at < change { before } else { after });
            let p = Period::new("day", None, change+7_200_000, &Utc).unwrap();
            let data = json!({"rows":[row(change-3_600_000,change+3_600_000)]});
            let v = report(p, &data, local);
            assert_eq!(v["rhythm"][6][2], middle);
            assert_eq!(v["map"]["lanes"][0]["active_ms"], 7_200_000);
            assert_eq!(v["map"]["lanes"][0]["cells"][4], middle/2);
            assert_eq!(v["buckets"].as_array().unwrap().len(), 24);
        }
    }
}

#[cfg(test)]
#[path = "usage_cost_tests.rs"]
mod cost_tests;
