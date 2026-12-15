//! Anonymous usage statistics (the High Turtle usage service, `POST https://feedback.turtlebox.studio/v1/usage`;
//! spec in the highturtle repo, feedback/USAGE.md).
//!
//! The app counts which features are opened, used and abandoned, keeps those counts in a small file on this
//! computer, and at most once a day sends one summary. The summary has no install id, license key, email, name,
//! file name or path: only the app version, OS, license state, feature ids from [`CATALOG`], whole numbers and a
//! few fixed setting values. It is always on (Howard, 2026-12-05: needed to run and improve Backer) and part of
//! the terms the user accepts at first run; nothing is sent before that. Settings describes it. Because there is no off switch, the summary must stay strictly anonymous.
//!
//! Everything here is pure (no network, no files) so it can be tested; the app shell does the I/O.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const USAGE_URL: &str = "https://feedback.turtlebox.studio/v1/usage";

/// Our own computers (the High Turtle team's) send no usage statistics, so they don't show up as installs on the
/// funnel dashboard. A computer is ours when the file `.turtlebox-internal` exists in the user's home folder
/// (macOS/Linux: `touch ~/.turtlebox-internal`; Windows PowerShell: `New-Item $HOME\.turtlebox-internal`).
/// The same marker works for Backer, CeeVee and Golden.
pub const INTERNAL_MARKER: &str = ".turtlebox-internal";

/// True on a computer marked as ours (see [`INTERNAL_MARKER`]).
pub fn our_machine() -> bool {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()));
    home.map(|h| our_machine_in(std::path::Path::new(&h))).unwrap_or(false)
}

/// [`our_machine`] for a given home folder.
pub fn our_machine_in(home: &std::path::Path) -> bool {
    home.join(INTERNAL_MARKER).exists()
}

/// Every feature id Backer reports. A pull request that adds a feature adds its id here in the same change.
/// Ids are never reused for something else.
pub const CATALOG: &[&str] = &[
    // Screens
    "backer.jobs.view",
    "backer.job.detail",
    "backer.run.detail",
    "backer.deleted.view",
    "backer.settings.view",
    // Jobs
    "backer.job.wizard",
    "backer.job.save",
    "backer.job.run_now",
    "backer.job.pause",
    "backer.job.resume",
    "backer.job.delete",
    "backer.job.test_connection",
    "backer.job.verify",
    "backer.backup.run",
    // Destination and NAS
    "backer.destination.check",
    "backer.destination.init",
    "backer.nas.discover",
    "backer.nas.test",
    "backer.nas.save_password",
    "backer.nas.trust_host",
    "backer.nas.create_folder",
    // Runs and logs
    "backer.run.summary",
    "backer.run.log",
    "backer.run.export_csv",
    // Restore and browse
    "backer.browse",
    "backer.restore.plan",
    "backer.restore.start",
    // Deleted files
    "backer.deleted.keep",
    "backer.deleted.remove",
    // Integrity
    "backer.integrity.verify",
    "backer.integrity.schedule",
    "backer.restore_test.run",
    "backer.restore_test.schedule",
    "backer.health_report.toggle",
    // License
    "backer.license.activate",
    "backer.license.deactivate",
    "backer.license.retry",
    "backer.license.buy",
    // AI assistants (MCP)
    "backer.mcp.view",
    "backer.mcp.config",
    "backer.mcp.approve",
    "backer.mcp.revoke",
    "backer.mcp.job_request",
    // App
    "backer.update.check",
    "backer.update.install",
    "backer.settings.login_item",
    "backer.feedback.send",
    "backer.about.data_folder",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Its screen or panel was shown.
    Opened,
    /// Its main action completed.
    Used,
    /// Started but cancelled or failed.
    Abandoned,
}

impl Signal {
    pub fn parse(s: &str) -> Option<Signal> {
        match s {
            "opened" => Some(Signal::Opened),
            "used" => Some(Signal::Used),
            "abandoned" => Some(Signal::Abandoned),
            _ => None,
        }
    }
}

/// The feature an agent call stands for, and whether success counts as opening or using it. Read-only calls that
/// the app makes on its own (job list refresh, license status, statuses polled while something runs) are not
/// counted, so the numbers reflect what people do.
pub fn agent_method(method: &str) -> Option<(&'static str, Signal)> {
    use Signal::*;
    Some(match method {
        "save_job" => ("backer.job.save", Used),
        "run_job" => ("backer.job.run_now", Used),
        "pause_job" => ("backer.job.pause", Used),
        "resume_job" => ("backer.job.resume", Used),
        "delete_job" => ("backer.job.delete", Used),
        "test_connection" => ("backer.job.test_connection", Used),
        "verify_job" => ("backer.job.verify", Used),
        "check_destination" => ("backer.destination.check", Used),
        "init_destination" => ("backer.destination.init", Used),
        "nas_probe" | "nas_list_shares" | "nas_browse" => ("backer.nas.discover", Opened),
        "nas_test" => ("backer.nas.test", Used),
        "nas_save_password" => ("backer.nas.save_password", Used),
        "nas_trust_host_key" => ("backer.nas.trust_host", Used),
        "nas_create_folder" => ("backer.nas.create_folder", Used),
        "get_run_summary" => ("backer.run.summary", Opened),
        "get_run_log" => ("backer.run.log", Opened),
        "browse_backup" => ("backer.browse", Used),
        "plan_restore" => ("backer.restore.plan", Used),
        "start_restore" => ("backer.restore.start", Used),
        "cancel_restore" => ("backer.restore.start", Abandoned),
        "keep_deleted" => ("backer.deleted.keep", Used),
        "remove_deleted" => ("backer.deleted.remove", Used),
        "start_verification" => ("backer.integrity.verify", Used),
        "cancel_verification" => ("backer.integrity.verify", Abandoned),
        "set_verify_schedule" => ("backer.integrity.schedule", Used),
        "start_restore_test" => ("backer.restore_test.run", Used),
        "cancel_restore_test" => ("backer.restore_test.run", Abandoned),
        "set_restore_test_schedule" => ("backer.restore_test.schedule", Used),
        "set_health_report" => ("backer.health_report.toggle", Used),
        "set_license_key" => ("backer.license.activate", Used),
        "deactivate_license" => ("backer.license.deactivate", Used),
        "retry_activation" => ("backer.license.retry", Used),
        "list_mcp_clients" => ("backer.mcp.view", Opened),
        "approve_mcp_client" => ("backer.mcp.approve", Used),
        "revoke_mcp_client" => ("backer.mcp.revoke", Used),
        "new_job_request" => ("backer.mcp.job_request", Opened),
        "dismiss_new_job_request" => ("backer.mcp.job_request", Abandoned),
        _ => return None,
    })
}

/// A feature id the app may report: in the catalog. (The service also checks the `backer.` id shape.)
pub fn known(id: &str) -> bool {
    CATALOG.contains(&id)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    #[serde(default)]
    pub opened: u32,
    #[serde(default)]
    pub used: u32,
    #[serde(default)]
    pub abandoned: u32,
}

/// What the app keeps on this computer between summaries (usage.json in Backer's data folder).
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct State {
    /// The user accepted the terms (first-run step). Nothing is sent before this.
    #[serde(default)]
    pub notice_seen: bool,
    /// Day of first run, "YYYY-MM-DD". Only its ISO week is ever sent.
    #[serde(default)]
    pub first_day: Option<String>,
    /// Day the last summary was sent, "YYYY-MM-DD" (UTC).
    #[serde(default)]
    pub last_sent: Option<String>,
    /// Start time (unix seconds) of the newest backup run already counted.
    #[serde(default)]
    pub runs_counted_to: Option<i64>,
    #[serde(default)]
    pub counts: BTreeMap<String, Counts>,
    /// Feature id -> last day it was used, for the 7- and 30-day lists.
    #[serde(default)]
    pub last_used: BTreeMap<String, String>,
    #[serde(default)]
    pub errors: BTreeMap<String, u32>,
}

impl State {
    /// Counts one event. Unknown ids are ignored.
    pub fn mark(&mut self, id: &str, signal: Signal, today: &str) {
        if !known(id) {
            return;
        }
        let c = self.counts.entry(id.to_string()).or_default();
        match signal {
            Signal::Opened => c.opened = c.opened.saturating_add(1),
            Signal::Used => {
                c.used = c.used.saturating_add(1);
                self.last_used.insert(id.to_string(), today.to_string());
            }
            Signal::Abandoned => c.abandoned = c.abandoned.saturating_add(1),
        }
    }

    /// True when no summary was sent today (UTC).
    pub fn due(&self, today: &str) -> bool {
        self.last_sent.as_deref() != Some(today)
    }

    /// After the service accepted a summary (or refused it as malformed, so it is never retried in a loop).
    pub fn sent(&mut self, today: &str) {
        self.last_sent = Some(today.to_string());
        self.counts.clear();
        self.errors.clear();
        let cutoff = days_before(today, 30);
        self.last_used.retain(|_, d| cutoff.as_deref().is_none_or(|c| d.as_str() > c));
    }
}

/// `today` minus `n` days, as "YYYY-MM-DD".
fn days_before(today: &str, n: i64) -> Option<String> {
    let d: jiff::civil::Date = today.parse().ok()?;
    d.checked_sub(jiff::Span::new().days(n)).ok().map(|d| d.to_string())
}

/// ISO week of a "YYYY-MM-DD" day, as "2026-W49".
pub fn iso_week(day: &str) -> Option<String> {
    let d: jiff::civil::Date = day.parse().ok()?;
    let w = d.iso_week_date();
    Some(format!("{}-W{:02}", w.year(), w.week()))
}

/// What the app knows about itself when it builds a summary.
pub struct Facts<'a> {
    pub version: &'a str,
    /// "windows" | "macos" | "linux"
    pub os: &'a str,
    /// Major or major.minor only, for example "11" or "14.5".
    pub os_version: Option<String>,
    /// "x64" | "arm64" | "x86"
    pub arch: Option<&'a str>,
    /// "trial" | "paid" | "expired" | "none"
    pub license: &'a str,
    pub trial_day: Option<i64>,
    /// Short setting ids with short fixed values (see [`job_settings`]).
    pub settings: BTreeMap<String, String>,
}

/// The JSON summary to send for `today` ("YYYY-MM-DD", UTC).
pub fn summary(state: &State, facts: &Facts, today: &str) -> Value {
    let mut features = serde_json::Map::new();
    for (id, c) in &state.counts {
        let mut f = serde_json::Map::new();
        for (k, v) in [("opened", c.opened), ("used", c.used), ("abandoned", c.abandoned)] {
            if v > 0 {
                f.insert(k.into(), json!(v));
            }
        }
        if !f.is_empty() {
            features.insert(id.clone(), Value::Object(f));
        }
    }
    let within = |n| {
        let cutoff = days_before(today, n);
        state.last_used.iter().filter(|(_, d)| cutoff.as_deref().is_none_or(|c| d.as_str() > c)).map(|(id, _)| id.clone()).collect::<Vec<_>>()
    };
    let mut v = json!({
        "app": "backer",
        "version": facts.version,
        "os": facts.os,
        "license": facts.license,
        "features": features,
        "used_7d": within(7),
        "used_30d": within(30),
        "settings": facts.settings,
    });
    if let Some(osv) = &facts.os_version {
        v["os_version"] = json!(osv);
    }
    if let Some(a) = facts.arch {
        v["arch"] = json!(a);
    }
    if facts.license == "trial" {
        if let Some(d) = facts.trial_day {
            v["trial_day"] = json!(d.clamp(0, 90));
        }
    }
    if let Some(w) = state.first_day.as_deref().and_then(iso_week) {
        v["install_week"] = json!(w);
    }
    if !state.errors.is_empty() {
        v["errors"] = json!(state.errors);
    }
    v
}

/// Today's date in UTC, "YYYY-MM-DD": the day a summary belongs to.
pub fn today_utc() -> String {
    jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).date().to_string()
}

/// "1", "2-5" or "6+": a count put in a bucket, so a summary never carries an exact number of jobs.
pub fn bucket(n: usize) -> &'static str {
    match n {
        0 => "0",
        1 => "1",
        2..=5 => "2-5",
        _ => "6+",
    }
}

/// Settings in use, from the agent's job list (`list_jobs`): how many jobs, which schedule kinds, and whether any
/// job is paused. Only fixed values.
pub fn job_settings(jobs: &Value) -> BTreeMap<String, String> {
    let list = jobs.as_array().cloned().unwrap_or_default();
    let mut s = BTreeMap::new();
    s.insert("jobs".into(), bucket(list.len()).into());
    let mut kinds: Vec<String> = list.iter().filter_map(|j| j["job"]["schedule"]["kind"].as_str()).filter(|k| k.chars().all(|c| c.is_ascii_lowercase() || c == '_') && k.len() <= 24).map(str::to_string).collect();
    kinds.sort();
    kinds.dedup();
    for k in kinds {
        s.insert(format!("schedule_{k}"), "on".into());
    }
    let paused = list.iter().filter(|j| j["job"]["paused"] == true).count();
    s.insert("paused_jobs".into(), bucket(paused).into());
    s
}

/// License state for the summary, from the agent's `license_status`: (license, trial day).
pub fn license_of(status: &Value, trial_days: i64) -> (&'static str, Option<i64>) {
    match status["state"].as_str() {
        Some("licensed") | Some("grace") => ("paid", None),
        Some("trial") => ("trial", status["days_left"].as_i64().map(|left| (trial_days - left).max(0))),
        Some("expired") => ("expired", None),
        _ => ("none", None),
    }
}

/// Counts finished backup runs that started after `state.runs_counted_to`: completed (ok or warnings) as used,
/// failed or cancelled as abandoned. `runs` is the agent's `list_runs` answer for each job, concatenated.
pub fn count_runs(state: &mut State, runs: &[Value], today: &str) {
    let from = state.runs_counted_to.unwrap_or(i64::MIN);
    let mut newest = state.runs_counted_to;
    for r in runs {
        let (Some(started), Some(status)) = (r["started"].as_i64(), r["status"].as_str()) else { continue };
        if started <= from || status == "running" {
            continue;
        }
        let signal = if status == "ok" || status == "warnings" { Signal::Used } else { Signal::Abandoned };
        state.mark("backer.backup.run", signal, today);
        newest = Some(newest.map_or(started, |n| n.max(started)));
    }
    state.runs_counted_to = newest;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts<'static> {
        Facts { version: "1.0.0", os: "windows", os_version: Some("11".into()), arch: Some("x64"), license: "trial", trial_day: Some(3), settings: BTreeMap::new() }
    }

    #[test]
    fn catalog_ids_have_the_service_shape_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for id in CATALOG {
            assert!(seen.insert(id), "{id} twice");
            let parts: Vec<&str> = id.split('.').collect();
            assert_eq!(parts[0], "backer");
            assert!((2..=6).contains(&parts.len()), "{id}");
            for p in &parts[1..] {
                assert!(!p.is_empty() && p.len() <= 24 && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{id}");
            }
        }
    }

    #[test]
    fn every_mapped_agent_call_is_in_the_catalog() {
        for m in ["save_job", "run_job", "cancel_restore", "nas_browse", "dismiss_new_job_request", "set_verify_schedule", "start_restore_test", "set_restore_test_schedule", "set_health_report"] {
            let (id, _) = agent_method(m).unwrap();
            assert!(known(id), "{id}");
        }
        assert!(agent_method("list_jobs").is_none());
        assert!(agent_method("license_status").is_none());
        assert!(agent_method("health_report").is_none(), "the Jobs page polls it");
    }

    #[test]
    fn summary_has_counts_reach_and_no_zeros() {
        let mut s = State { first_day: Some("2026-11-27".into()), ..State::default() };
        s.mark("backer.job.save", Signal::Opened, "2026-12-05");
        s.mark("backer.job.save", Signal::Used, "2026-12-05");
        s.mark("backer.restore.start", Signal::Abandoned, "2026-12-05");
        s.mark("not.in.catalog", Signal::Used, "2026-12-05");
        s.last_used.insert("backer.integrity.verify".into(), "2026-11-20".into());
        s.last_used.insert("backer.nas.test".into(), "2026-10-01".into());
        let v = summary(&s, &facts(), "2026-12-05");
        assert_eq!(v["features"], json!({"backer.job.save": {"opened": 1, "used": 1}, "backer.restore.start": {"abandoned": 1}}));
        assert_eq!(v["used_7d"], json!(["backer.job.save"]));
        assert_eq!(v["used_30d"], json!(["backer.integrity.verify", "backer.job.save"]));
        assert_eq!(v["install_week"], "2026-W48");
        assert_eq!(v["trial_day"], 3);
        assert!(v.get("errors").is_none());
        // Nothing that could identify the computer or the person.
        let text = v.to_string();
        for bad in ["install_id", "email", "key", "path", "name"] {
            assert!(!text.contains(bad), "{bad} in {text}");
        }
    }

    #[test]
    fn once_a_day_and_old_dates_pruned() {
        let mut s = State::default();
        assert!(s.due("2026-12-05"));
        s.mark("backer.job.save", Signal::Used, "2026-12-05");
        s.last_used.insert("backer.nas.test".into(), "2026-10-01".into());
        s.sent("2026-12-05");
        assert!(!s.due("2026-12-05"));
        assert!(s.due("2026-12-06"));
        assert!(s.counts.is_empty());
        assert_eq!(s.last_used.keys().collect::<Vec<_>>(), vec!["backer.job.save"]);
    }

    #[test]
    fn runs_are_counted_once() {
        let mut s = State::default();
        let runs = vec![json!({"started": 100, "status": "ok"}), json!({"started": 200, "status": "failed"}), json!({"started": 300, "status": "running"})];
        count_runs(&mut s, &runs, "2026-12-05");
        count_runs(&mut s, &runs, "2026-12-05");
        assert_eq!(s.counts["backer.backup.run"], Counts { opened: 0, used: 1, abandoned: 1 });
        assert_eq!(s.runs_counted_to, Some(200));
    }

    #[test]
    fn settings_and_license_are_fixed_values() {
        let jobs = json!([{"job": {"schedule": {"kind": "daily"}, "paused": false, "name": "Photos"}}, {"job": {"schedule": {"kind": "on_change"}, "paused": true}}]);
        let s = job_settings(&jobs);
        assert_eq!(s["jobs"], "2-5");
        assert_eq!(s["schedule_daily"], "on");
        assert_eq!(s["schedule_on_change"], "on");
        assert_eq!(s["paused_jobs"], "1");
        assert!(!format!("{s:?}").contains("Photos"));
        assert_eq!(license_of(&json!({"state": "trial", "days_left": 5}), 14), ("trial", Some(9)));
        assert_eq!(license_of(&json!({"state": "licensed", "email": "a@b.co"}), 14), ("paid", None));
    }

    #[test]
    fn state_file_from_an_earlier_build_still_loads() {
        let s: State = serde_json::from_str(r#"{"enabled": false, "notice_seen": true}"#).unwrap();
        assert!(s.notice_seen);
    }

    #[test]
    fn internal_marker_marks_our_machine() {
        let dir = std::env::temp_dir().join(format!("ht-internal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!our_machine_in(&dir));
        std::fs::write(dir.join(INTERNAL_MARKER), b"").unwrap();
        assert!(our_machine_in(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
